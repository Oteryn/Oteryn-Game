use super::{
    AdmittedSession, EntityRef, FirstEntryOutcome, GameSessionId, Harness, SessionContinuity,
    TestResult, debug, id,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FreshAdmissionAuthority, melee_tick_test::CombatConnection,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, analyser, attack, decode_command_result, decode_state_delta,
    decode_wire_envelope, item_view, world_spatial, world_spatial_entities as entities,
};
use std::sync::atomic::Ordering;
use std::time::Duration;

pub(super) async fn qualify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    mut admitted: AdmittedSession,
    target: EntityRef,
    lethal: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let (target_actor, before) = {
        let runtime = owner.runtime.lock().await;
        let target_actor = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| {
                row.actor.placement_identity() == target.identity
                    && row.generation == target.generation
            })
            .ok_or("exact target")?
            .actor;
        let from = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let to = runtime
            .read_actor_position(target_actor)
            .map_err(debug)?
            .position();
        assert_eq!(from.floor, to.floor);
        assert_eq!(from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)), 1);
        (
            target_actor,
            runtime
                .live_creature_health(target_actor)
                .ok_or("initial HP")?,
        )
    };
    let start = owner.owner_now().get();
    let set_time = |micros| {
        owner
            .states
            .test_owner_time
            .store(micros + 1, Ordering::Relaxed)
    };
    set_time(start);
    let (current, _) = FreshAdmissionStore::from_root(owner.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            analyser::CAPABILITY_ANALYSER_V1,
            attack::CAPABILITY_ATTACK_V1,
            entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        ],
    )
    .ok_or("melee wire capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(item_view::CAPABILITY_ITEM_VIEW_MOVE_V1),
        "the attacker negotiated the corpse projection capability",
    );
    let mut connection = CombatConnection::join(owner, admitted).await?;
    let spectator_session = GameSessionId::decode(&id(92)).map_err(debug)?;
    let spectator_actor = {
        let mut runtime = owner.runtime.lock().await;
        let from = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let reservation = runtime
            .reserve_fresh_session(spectator_session)
            .map_err(debug)?;
        let spectator = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                spectator,
                crate::foundation::MovementLocalPosition {
                    x: from.x + 1,
                    ..from
                },
            )
            .map_err(debug)?;
        spectator
    };
    let mut spectator = CombatConnection::join(
        owner,
        AdmittedSession {
            game_session_id: spectator_session,
            runtime_actor: Some(spectator_actor),
            item_fence: None,
            controller: None,
            continuity: SessionContinuity {
                selected_capabilities: SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[entities::CAPABILITY_WORLD_SPATIAL_ENTITIES],
                )
                .ok_or("spectator capabilities")?,
                ..SessionContinuity::FRESH
            },
            ..admitted
        },
    )
    .await?;
    let frames = connection
        .command(
            attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
            &attack::encode_attack_target_intent(Some(&target)).map_err(debug)?,
        )
        .await?;
    let mut accepted = false;
    let mut engaged = false;
    for bytes in &frames {
        let frame = decode_wire_envelope(bytes)?;
        match frame.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(frame.payload())?;
                assert_eq!(
                    (result.command_id, result.status),
                    (1, CommandStatus::Accepted)
                );
                assert_eq!(
                    attack::decode_attack_intent_result(result.payload).map_err(debug)?,
                    attack::AttackIntentDisposition::Ok
                );
                accepted = true;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(frame.payload())?;
                if delta.domain_id == attack::STATE_DOMAIN_ACTOR_COMBAT_STATE {
                    assert!(accepted, "engagement follows accepted command");
                    engaged |= attack::decode_actor_combat_state(delta.payload)
                        .map_err(debug)?
                        .target
                        == Some(target);
                }
            }
            _ => {}
        }
    }
    assert!(
        accepted && engaged,
        "accepted command published exact in-range engagement"
    );

    // Contend only the optional bounty read. Equipment and exact-actor authority remain live.
    let mut blocker = harness.pool.begin().await?;
    sqlx::query("LOCK TABLE game_character_task_boards IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;
    let frames = owner
        .root
        .with_periodic_lock_budget(connection.tick())
        .await?;
    blocker.rollback().await?;
    let after = owner
        .runtime
        .lock()
        .await
        .live_creature_health(target_actor);
    let first = Published::decode(&frames, target)?;
    eprintln!(
        "melee accepted={accepted} engaged={engaged} hp={before}->{after:?} damage={} health={:?} kills={} corpses={} loot={}",
        first.damage,
        first.health,
        first.kills,
        first.corpses,
        first.loot.len()
    );
    let first_seen = Published::decode(&spectator.visibility().await?, target)?;
    if lethal {
        assert_eq!(
            after, None,
            "due melee swing killed the exact target during the bounty lock"
        );
        // Death is physical. Its durable settlement can retry once the overlapping bounty
        // transaction clears, without rolling another swing or losing the original damage.
        // The queued settlement publishes on a later owner pass; tick until it has.
        let mut second = Published::default();
        let mut second_seen = Published::default();
        let settle_deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while first.corpses + second.corpses == 0 || first.loot.len() + second.loot.len() == 0 {
            if tokio::time::Instant::now() >= settle_deadline {
                break;
            }
            second.absorb(Published::decode(&connection.tick().await?, target)?);
            second_seen.absorb(Published::decode(&spectator.visibility().await?, target)?);
        }
        assert!(
            first_seen.left || second_seen.left,
            "spectator saw the death removal"
        );
        assert_eq!(first.damage + second.damage, before);
        assert_eq!(
            first.kills + second.kills,
            1,
            "death announced exactly once"
        );
        assert_eq!(
            first.corpses + second.corpses,
            1,
            "the corpse entered the world view"
        );
        assert!(
            first.left || second.left,
            "the dead target left the world view"
        );
        let leg = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.item_index())
            .and_then(|index| {
                index.definition_ref("Item", "oteryn:item.tibia.i7882", "definition-r1")
            })
            .ok_or("cockroach leg definition")?;
        let loot: Vec<_> = first.loot.into_iter().chain(second.loot).collect();
        assert!(
            matches!(loot.as_slice(), [item] if item.item_type == leg && item.count.get() == 1),
            "one authored cockroach leg published"
        );
    } else {
        assert!(
            first.damage > 0,
            "due melee swing published positive damage during the bounty lock"
        );
        let remaining = after.ok_or("target survived first swing")?;
        assert_eq!(remaining, before - first.damage);
        assert_eq!(first.health, Some(health_percent(remaining, before)?));
        assert_eq!(first_seen.health, first.health);

        let interval = crate::combat_attack::AttackConstants::checked_in()
            .ok_or("attack constants")?
            .attack_interval_micros();
        assert_eq!(interval, 2_000_000);
        advance_owner(&set_time, start, interval - 1).await;
        let early = Published::decode(&connection.tick().await?, target)?;
        assert_eq!((early.damage, early.health), (0, None));
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(target_actor),
            after
        );

        advance_owner(&set_time, start + interval - 1, 1).await;
        let due = Published::decode(&connection.tick().await?, target)?;
        let remaining_again = owner
            .runtime
            .lock()
            .await
            .live_creature_health(target_actor)
            .ok_or("target survived second swing")?;
        assert!(
            due.damage > 0,
            "next swing published at the donor's interval"
        );
        assert_eq!(remaining_again, remaining - due.damage);
        assert_eq!(due.health, Some(health_percent(remaining_again, before)?));
    }
    Ok(())
}

async fn advance_owner(set_time: &impl Fn(u64), from: u64, micros: u64) {
    tokio::time::pause();
    tokio::time::advance(Duration::from_micros(micros)).await;
    set_time(from + micros);
    tokio::time::resume();
}

fn health_percent(current: u64, maximum: u64) -> TestResult<u8> {
    Ok(u8::try_from((current * 100).div_ceil(maximum))?)
}

#[derive(Default)]
struct Published {
    damage: u64,
    health: Option<u8>,
    kills: usize,
    corpses: usize,
    loot: Vec<analyser::AnalyserItemCount>,
    left: bool,
}

impl Published {
    fn absorb(&mut self, later: Self) {
        self.damage += later.damage;
        self.health = later.health.or(self.health);
        self.kills += later.kills;
        self.corpses += later.corpses;
        self.loot.extend(later.loot);
        self.left |= later.left;
    }

    fn decode(frames: &[Vec<u8>], target: EntityRef) -> TestResult<Self> {
        let mut result = Self::default();
        for bytes in frames {
            let frame = decode_wire_envelope(bytes)?;
            if frame.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(frame.payload())?;
            match delta.domain_id {
                analyser::STATE_DOMAIN_ACTOR_ANALYSER => {
                    for fact in analyser::decode_analyser_facts(delta.payload).map_err(debug)? {
                        match fact {
                            analyser::AnalyserFact::Impact(analyser::AnalyserImpact::Damage {
                                value,
                                ..
                            }) => result.damage += u64::from(value.get()),
                            analyser::AnalyserFact::Kill { .. } => result.kills += 1,
                            analyser::AnalyserFact::KillLoot { corpse_items, .. } => {
                                result.loot.extend(corpse_items)
                            }
                            _ => {}
                        }
                    }
                }
                world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                    let view = entities::decode_world_spatial_entities_delta_with_item_handles(
                        delta.payload,
                    )
                    .map_err(debug)?;
                    result.left |= view.leave.contains(&target);
                    result.corpses += view
                        .enter
                        .iter()
                        .filter(|row| row.kind == entities::EntityKind::Corpse)
                        .count();
                    for row in view.update {
                        if row.entity == target
                            && let entities::EntityDetail::Actor { health_percent, .. } = row.detail
                        {
                            result.health = Some(health_percent);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(result)
    }
}
