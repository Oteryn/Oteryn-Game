use super::party_xp_fixtures::Case;
use crate::bestiary_postgres_harness::{Harness, TestResult, debug, id};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::FreshAdmissionAuthority};
use oteryn_gameplay_combat_rules::resolution::{
    equipped_offence::{EquippedOffence, FATAL_ROLL_MAX},
    swing_draw,
};
use oteryn_protocol_oteryn::{
    chat::ChatLine,
    presentation::{PresentationEventKind, PresentationSource},
    world_spatial::ActorPosition,
    world_spatial_entities::EntityRef,
};
use oteryn_simulation_determinism::GameplayDecisionRoot;

pub(super) async fn qualify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    (actor, session): (ExactActorRef, GameSessionId),
    target: ExactActorRef,
    target_ref: EntityRef,
    case: Case,
) -> TestResult {
    let (character, position, root) = {
        let runtime = owner.runtime.lock().await;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        let at = runtime
            .read_actor_position(target)
            .map_err(debug)?
            .position();
        (
            lease.character_id(),
            ActorPosition {
                x: at.x,
                y: at.y,
                floor: at.floor.abs(),
            },
            GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
        )
    };
    let perfect = matches!(case, Case::PerfectShot);
    if perfect {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3277','definition-r1',100,1,encode($1,'hex')::uuid)")
            .bind(id(112).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
            .bind(character.as_bytes().as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        owner
            .states
            .chat
            .admit(session, "Archer", owner.owner_now());
    }
    let fatal = matches!(case, Case::FatalHit);
    let mut offence = EquippedOffence {
        critical_chance: if perfect { 0 } else { 10_000 },
        weapon_tier: if fatal { 10 } else { 0 },
        boots_tier: if fatal { 10 } else { 0 },
        ..EquippedOffence::default()
    };
    if perfect {
        offence.perfect_shot.insert(1, 42);
    }
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .try_lock()?
            .get_mut(&runtime, actor, session)
            .ok_or("attacker spell state")?
            .install_equipped_offence(offence.clone());
    }

    super::equipment_mods_fixtures::framed_target(owner, actor, session, target_ref).await?;
    let mut cursor = 0;
    let start = owner.owner_now().get();
    for ordinal in 0..64 {
        let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
            start + u64::from(ordinal) * 3_000_000,
        );
        owner
            .runtime
            .lock()
            .await
            .set_test_creature_health(target, 10_000)
            .map_err(debug)?;
        owner.refresh_attack_weapon_at(actor, session, now).await;
        owner.drain_auto_attacks_at(now).await;
        let health = owner
            .runtime
            .lock()
            .await
            .live_creature_health(target)
            .ok_or("live target")?;
        let (revision, events) = owner
            .observe_sounds(actor, session, cursor)
            .await
            .ok_or("cue observer")?;
        cursor = revision;
        if health == 10_000 {
            continue;
        }
        if fatal {
            let roll = swing_draw(
                &root,
                actor.placement_identity(),
                (*session.as_bytes(), 30),
                ordinal,
                b"fatal-hit",
                "attack.fatal-hit",
                0,
                FATAL_ROLL_MAX,
            )
            .ok_or("fatal roll")?;
            if offence.fatal(100, u64::try_from(roll)?) == 100 {
                continue;
            }
        }

        if perfect {
            assert!(10_000 - health >= 42, "exact-range bonus reached the hit");
            assert_eq!(
                owner.states.chat.next_line(session, true, None),
                Some(ChatLine::System {
                    text: "perfect shot".into()
                }),
            );
        } else {
            let effects: Vec<_> = events
                .iter()
                .filter_map(|event| match event.kind {
                    PresentationEventKind::MagicEffect {
                        effect_id,
                        position,
                        source,
                    } => Some((effect_id, position, source)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                effects,
                [(
                    if fatal { 230 } else { 173 },
                    position,
                    PresentationSource::Own
                )]
            );
        }
        return Ok(());
    }
    Err("no qualifying committed swing".into())
}
