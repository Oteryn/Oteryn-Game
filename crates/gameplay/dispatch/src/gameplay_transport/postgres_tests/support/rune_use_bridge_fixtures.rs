use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};

use super::fixture::{Harness, debug, id, join_two};

use super::item_look_fixtures::{read_frame, seed_main_backpack};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    convert_vocation,
};

use crate::durability::fresh_admission::FreshAdmissionStore;

use crate::foundation::{
    ChannelContentPin, CharacterLease, MessageType, MovementLocalPosition, decode_wire_envelope,
};

use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, RUNE_USE_OFFERED, SelectedCapabilities, test_command,
};

use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};

use crate::gameplay_transport::rune_use_bridge::test_faults::{self, Point};

use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, SeamRooms, item_fence_of,
};

use crate::spell::cast::CharacterCastFacts;

use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;

use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};

use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, split_refusal_detail,
};

use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_snapshot_chunk};

use tokio::io::{AsyncWriteExt, DuplexStream};

const CASTER: MovementLocalPosition = MovementLocalPosition {
    x: 2,
    y: 11,
    floor: -7,
};

pub(super) const VICTIM: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 11,
    floor: -7,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Case {
    ClosedSuddenDeath,
    CrossFloor { detail: bool },
    EngencTraining,
    /// A healing rune (source item key) used on the caster's own summon.
    HealingOwnSummon(&'static str),
    MagnoliaDeathHealing,
    ParalyzeMonster,
    ParalyzePlayer,
    ParalyzeEquippedPlayer { open_pvp: bool },
    OffensiveRune(u32, OffensiveTarget),
    Replay,
    Protection,
    RuntimeCondition,
    TooFar,
    NoCapability,
    UnqualifiedSource,
    StaleSession,
    LostContent,
    BeforeCommit,
    AfterCommit,
    StaleRevision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OffensiveTarget {
    Near,
    Horizontal,
    Vertical,
    VerticalEmpty,
    Stack,
    HiddenStack,
    NativeHiddenStack,
    Bare,
}

impl Case {
    fn player_target(self) -> bool {
        matches!(
            self,
            Self::ParalyzePlayer | Self::ParalyzeEquippedPlayer { .. } | Self::OffensiveRune(..)
        )
    }

    fn uses_closed_sudden_death(self) -> bool {
        matches!(self, Self::ClosedSuddenDeath | Self::MagnoliaDeathHealing)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Expected {
    Result(UseDisposition),
    FloorRefusal(Option<RefusalDetail>),
    Replay,
    Disconnect,
}

async fn send_use(
    client: &mut DuplexStream,
    id: u64,
    intent: &UseIntent,
    expected: Expected,
) -> TestResult {
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    let frame = test_command(id, COMMAND_TYPE_USE_INTENT, &payload);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = match read_frame(client).await {
            Ok(frame) => frame,
            Err(error) if expected == Expected::Disconnect => {
                assert_eq!(
                    error
                        .downcast_ref::<std::io::Error>()
                        .map(std::io::Error::kind),
                    Some(std::io::ErrorKind::UnexpectedEof)
                );
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() != MessageType::CommandResult {
            continue;
        }
        let result = decode_command_result(envelope.payload()).map_err(debug)?;
        assert_eq!(result.command_id, id);
        match expected {
            Expected::Result(expected) => {
                let status = if expected == UseDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                };
                assert_eq!(
                    result.status, status,
                    "command {id}: expected {expected:?}, payload {:?}",
                    result.payload
                );
                assert_eq!(decode_use_result(result.payload).map_err(debug)?, expected);
            }
            Expected::FloorRefusal(detail) => {
                assert_eq!(result.status, CommandStatus::Accepted);
                let (payload, actual) = if detail.is_some() {
                    split_refusal_detail(result.payload).map_err(debug)?
                } else {
                    (result.payload, None)
                };
                assert_eq!(
                    decode_use_result(payload).map_err(debug)?,
                    UseDisposition::TargetIllegal
                );
                assert_eq!(actual, detail);
            }
            Expected::Replay => {
                assert_eq!(result.status, CommandStatus::DuplicateReplay);
                assert_eq!(
                    decode_use_result(result.payload).map_err(debug)?,
                    UseDisposition::Committed
                );
            }
            Expected::Disconnect => return Err("an unresolved cast sent a terminal result".into()),
        }
        return Ok(());
    }
}

fn hide_native_creature(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> TestResult {
    use crate::foundation::{
        ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
        ConditionSourceKind, ConditionValues,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let definition = ConditionDefinition::new(
        "fixture.rune_target_invisible",
        1,
        ConditionValues::Invisible {
            duration_ms: 120_000,
        },
    )
    .ok_or("native invisibility definition")?;
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let plan = runtime
        .prepare_actor_condition(
            actor,
            None,
            ActorConditionTransition::Apply {
                definition: &definition,
                source: ConditionSource {
                    actor,
                    session: None,
                    kind: ConditionSourceKind::SelfUse,
                },
                immunities: &[],
                facts: ApplicationFacts {
                    now: now.get(),
                    base_speed: 100,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: false,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes(actor.placement_identity()),
                },
            },
            now,
        )
        .map_err(debug)?;
    assert!(runtime.commit_actor_condition(&plan, now).map_err(debug)?);
    assert!(
        runtime
            .actor_conditions(actor, None)
            .map_err(debug)?
            .invisible_at(now.get())
    );
    Ok(())
}

async fn move_rune_actor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    destination: MovementLocalPosition,
) -> TestResult<SpellTargetPosition> {
    let mut runtime = owner.runtime.lock().await;
    let mut at = runtime.read_actor_position(actor).map_err(debug)?;
    assert_eq!(at.position().floor, destination.floor);
    while at.position() != destination {
        let mut next = at.position();
        if next.x != destination.x {
            next.x += (destination.x - next.x).signum();
        } else {
            next.y += (destination.y - next.y).signum();
        }
        at = runtime
            .borrow_movement_position()
            .commit_cardinal(at, next)
            .map_err(debug)?;
    }
    let wire = owner
        .wire_position_frame(&runtime)
        .and_then(|frame| frame.project(at.position()))
        .ok_or("player position in wire frame")?;
    Ok(SpellTargetPosition {
        x: wire.x,
        y: wire.y,
        floor: wire.floor,
    })
}

async fn client_cast(
    client: &mut DuplexStream,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    victim: EntityRef,
    case: Case,
    original: Option<UseIntent>,
    first_id: u64,
) -> TestResult<UseIntent> {
    let mut source = None;
    let mut own_summon_visible = false;
    let mut own_position = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
            for domain in domains {
                if matches!(case, Case::HealingOwnSummon(_))
                    && domain.domain_id == oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                {
                    use oteryn_protocol_oteryn::world_spatial_entities as wire;
                    assert_eq!(domain.snapshot_type, wire::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2);
                    let spatial = wire::decode_world_spatial_entities_snapshot(domain.payload)
                        .map_err(debug)?;
                    own_summon_visible = spatial.entities.iter().any(|entry| {
                        entry.entity == victim && entry.kind == wire::EntityKind::Creature
                    });
                }
                if matches!(case, Case::CrossFloor { .. })
                    && domain.domain_id == oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                {
                    use oteryn_protocol_oteryn::world_spatial_entities as wire;
                    assert_eq!(domain.snapshot_type, wire::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2);
                    let spatial = wire::decode_world_spatial_entities_snapshot_with_item_handles(domain.payload)
                        .map_err(debug)?;
                    own_position = Some(spatial.actor_position);
                }
                if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    source = decode_character_inventory(domain.payload)
                        .map_err(debug)?
                        .entries
                        .first()
                        .map(|e| e.handle);
                }
            }
        }
        if envelope.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }
    let retry = original.is_some();
    let intent = match original {
        Some(original) => original,
        None => UseIntent {
            target: if case.uses_closed_sudden_death() {
                let index = owner
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .and_then(|n| n.item_index())
                    .ok_or("active item index")?;
                UseTarget::ItemByDefinition(
                    index
                        .definition_ref("Item", "oteryn:item.tibia.i3155", "definition-r1")
                        .ok_or("Sudden Death rune")?,
                )
            } else {
                UseTarget::Item(source.ok_or("snapshot exposes the direct entry handle")?)
            },
            use_with: Some(victim),
            use_with_map_item: None,
            use_with_position: None,
        },
    };
    if retry {
        // FND-02 §13.3: unknown pending work cannot reopen the logical session. The
        // duplicate is already queued by serve_cast; it must never reach the family.
        let error = read_frame(client)
            .await
            .err()
            .ok_or("an unresolved session reopened instead of disconnecting")?;
        assert_eq!(
            error
                .downcast_ref::<std::io::Error>()
                .map(std::io::Error::kind),
            Some(std::io::ErrorKind::UnexpectedEof)
        );
        return Ok(intent);
    }
    let actor = owner.runtime.lock().await.visible_entities().players[0].actor;
    let session = crate::foundation::GameSessionId::decode(&id(50)).map_err(debug)?;
    let victim_actor = owner
        .runtime
        .lock()
        .await
        .positioned_actor_census()
        .map_err(debug)?
        .into_iter()
        .find(|(actor, _, _)| actor.placement_identity() == victim.identity)
        .map(|(actor, _, _)| actor);
    let before = match victim_actor {
        Some(actor) => owner
            .runtime
            .lock()
            .await
            .live_creature_health(actor)
            .unwrap_or(0),
        None => 0,
    };
    match case {
        Case::CrossFloor { detail } => {
            let position = own_position.ok_or("snapshot exposes the caster's wire position")?;
            for (id, offset, direction) in [
                (first_id, -1, RefusalDetail::FirstGoUpstairs),
                (first_id + 1, 1, RefusalDetail::FirstGoDownstairs),
            ] {
                let aimed = UseIntent {
                    use_with: None,
                    use_with_position: Some(SpellTargetPosition {
                        x: position.x,
                        y: position.y,
                        floor: position.floor + offset,
                    }),
                    ..intent.clone()
                };
                send_use(
                    client,
                    id,
                    &aimed,
                    Expected::FloorRefusal(detail.then_some(direction)),
                )
                .await?;
            }
        }
        Case::HealingOwnSummon(_) => {
            assert!(
                own_summon_visible,
                "the admitted client must see the exact summon"
            );
            assert_eq!(before, 1, "the owned summon must be healable");
            send_use(
                client,
                first_id,
                &intent,
                Expected::Result(UseDisposition::TargetIllegal),
            )
            .await?;
        }
        Case::EngencTraining | Case::ClosedSuddenDeath | Case::MagnoliaDeathHealing => {
            send_use(
                client,
                first_id,
                &intent,
                Expected::Result(UseDisposition::Committed),
            )
            .await?;
            send_use(client, first_id, &intent, Expected::Replay).await?;
        }
        Case::ParalyzeMonster
        | Case::ParalyzePlayer
        | Case::ParalyzeEquippedPlayer { .. }
        | Case::OffensiveRune(..) => {
            let mut command_id = first_id;
            if matches!(case, Case::OffensiveRune(_, OffensiveTarget::Horizontal)) {
                send_use(
                    client,
                    command_id,
                    &intent,
                    Expected::Result(UseDisposition::TargetIllegal),
                )
                .await?;
                command_id += 1;
            }
            if case.player_target() {
                let mut modes = oteryn_protocol_oteryn::pvp_expert::ExpertFightModes::default();
                modes.modes.secure = false;
                modes.expert = oteryn_protocol_oteryn::pvp_expert::ExpertMode::RedFist;
                assert_eq!(
                    owner
                        .set_expert_fight_modes(actor, session, command_id, modes)
                        .await
                        .map_err(debug)?,
                    oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
                );
            }
            let mut hit = intent.clone();
            if let Case::OffensiveRune(item, target) = case {
                let opponent = victim_actor.ok_or("live player target")?;
                match target {
                    OffensiveTarget::Near => (),
                    OffensiveTarget::Horizontal
                    | OffensiveTarget::Vertical
                    | OffensiveTarget::VerticalEmpty => {
                        let (source, distant) = if target == OffensiveTarget::Horizontal {
                            let range = owner
                                .spells
                                .rune(item)
                                .and_then(|spell| spell.authored.as_ref())
                                .and_then(|profile| profile.header.targeting.range_tiles)
                                .ok_or("authored rune range")?;
                            // This row is clear from x = -3 through x = 5.
                            let x = -3;
                            (
                                MovementLocalPosition {
                                    x: x + i32::try_from(range)? + 1,
                                    ..CASTER
                                },
                                MovementLocalPosition { x, ..VICTIM },
                            )
                        } else {
                            // This column is clear from y = 9 through y = 15.
                            (
                                MovementLocalPosition {
                                    x: 4,
                                    y: 15,
                                    ..CASTER
                                },
                                MovementLocalPosition {
                                    x: 4,
                                    y: 9,
                                    ..VICTIM
                                },
                            )
                        };
                        move_rune_actor(owner, actor, source).await?;
                        let far = move_rune_actor(owner, opponent, distant).await?;
                        let tile_intent = UseIntent {
                            use_with: None,
                            use_with_position: Some(far),
                            ..intent.clone()
                        };
                        if target == OffensiveTarget::VerticalEmpty {
                            move_rune_actor(owner, opponent, VICTIM).await?;
                        }
                        let requests: &[&UseIntent] = if target == OffensiveTarget::VerticalEmpty {
                            &[&tile_intent]
                        } else {
                            &[&intent, &tile_intent]
                        };
                        for request in requests {
                            send_use(
                                client,
                                command_id,
                                request,
                                Expected::Result(UseDisposition::TooFar),
                            )
                            .await?;
                            command_id += 1;
                        }
                        move_rune_actor(owner, opponent, VICTIM).await?;
                        move_rune_actor(owner, actor, CASTER).await?;
                    }
                    OffensiveTarget::Stack | OffensiveTarget::HiddenStack => {
                        if target == OffensiveTarget::HiddenStack {
                            let adjacent = MovementLocalPosition {
                                x: VICTIM.x - 1,
                                ..VICTIM
                            };
                            move_rune_actor(owner, opponent, adjacent).await?;
                        }
                        hit.use_with = None;
                        hit.use_with_position =
                            Some(move_rune_actor(owner, opponent, VICTIM).await?);
                    }
                    OffensiveTarget::NativeHiddenStack => {
                        let adjacent = MovementLocalPosition {
                            x: VICTIM.x - 1,
                            ..VICTIM
                        };
                        let tile = move_rune_actor(owner, opponent, VICTIM).await?;
                        move_rune_actor(owner, opponent, adjacent).await?;
                        hit.use_with = None;
                        hit.use_with_position = Some(tile);
                        send_use(
                            client,
                            command_id,
                            &hit,
                            Expected::Result(UseDisposition::NoTarget),
                        )
                        .await?;
                        command_id += 1;
                        move_rune_actor(owner, opponent, VICTIM).await?;
                    }
                    OffensiveTarget::Bare => {
                        let bare = UseIntent {
                            use_with: None,
                            ..intent.clone()
                        };
                        send_use(
                            client,
                            command_id,
                            &bare,
                            Expected::Result(UseDisposition::TargetIllegal),
                        )
                        .await?;
                        command_id += 1;
                    }
                }
            }
            let refused = matches!(case, Case::ParalyzeEquippedPlayer { open_pvp: false });
            let disposition = if refused {
                UseDisposition::TargetIllegal
            } else {
                UseDisposition::Committed
            };
            send_use(client, command_id, &hit, Expected::Result(disposition)).await?;
            if !refused
                && matches!(
                    case,
                    Case::ParalyzeMonster
                        | Case::ParalyzePlayer
                        | Case::ParalyzeEquippedPlayer { .. }
                )
            {
                super::paralyze_rune_fixtures::assert_paralyzed(owner, victim, case).await?;
            }
        }
        Case::Replay => {
            let bad = UseIntent {
                use_with: Some(EntityRef {
                    generation: victim.generation + 1,
                    ..victim
                }),
                ..intent.clone()
            };
            send_use(
                client,
                first_id,
                &bad,
                Expected::Result(UseDisposition::TargetIllegal),
            )
            .await?;
            let invalid_handle = UseIntent {
                target: UseTarget::Item(
                    std::num::NonZeroU64::new(u64::MAX).ok_or("nonzero handle")?,
                ),
                ..intent.clone()
            };
            send_use(
                client,
                first_id + 1,
                &invalid_handle,
                Expected::Result(UseDisposition::StaleState),
            )
            .await?;
            let wrong_floor = UseIntent {
                use_with: None,
                use_with_position: Some(SpellTargetPosition {
                    x: VICTIM.x,
                    y: VICTIM.y,
                    floor: 1 - VICTIM.floor,
                }),
                ..intent.clone()
            };
            send_use(
                client,
                first_id + 2,
                &wrong_floor,
                Expected::Result(UseDisposition::TargetIllegal),
            )
            .await?;
            let position = UseIntent {
                use_with: None,
                use_with_position: Some(SpellTargetPosition {
                    x: VICTIM.x,
                    y: VICTIM.y,
                    floor: -VICTIM.floor,
                }),
                ..intent.clone()
            };
            send_use(
                client,
                first_id + 3,
                &position,
                Expected::Result(UseDisposition::Committed),
            )
            .await?;
            let victim_actor = victim_actor.ok_or("the original target exists")?;
            let after = owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim_actor)
                .unwrap_or(0);
            assert!(after < before, "the real native cast damages its target");
            send_use(client, first_id + 3, &position, Expected::Replay).await?;
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .live_creature_health(victim_actor)
                    .unwrap_or(0),
                after
            );
        }
        Case::Protection => {
            // Reuse the existing condition owner fixture; both gates precede an invalid target.
            for (offset, gate) in ["pacified", "powerless"].into_iter().enumerate() {
                crate::gameplay_transport::actor_spell::tests::gate_player(
                    &mut *owner.states.spell_states.lock().await,
                    actor,
                    session,
                    gate,
                );
                let bad = UseIntent {
                    use_with: Some(EntityRef {
                        generation: victim.generation + 1,
                        ..victim
                    }),
                    ..intent.clone()
                };
                send_use(
                    client,
                    first_id + u64::try_from(offset)?,
                    &bad,
                    Expected::Result(UseDisposition::RequirementNotMet),
                )
                .await?;
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states
                    .get_mut(&runtime, actor, session)
                    .ok_or("current player")?;
                let before = state.owned_conditions().clone();
                state
                    .apply_batch_conditions(&before, &Default::default())
                    .map_err(debug)?;
            }
            send_use(
                client,
                first_id + 2,
                &intent,
                Expected::Result(UseDisposition::ProtectionZone),
            )
            .await?;
        }
        Case::RuntimeCondition => {
            use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
            use oteryn_simulation_determinism::SemanticTimeMicros;
            use std::sync::atomic::Ordering;

            owner.states.test_owner_time.store(1, Ordering::Relaxed);
            {
                let mut runtime = owner.runtime.lock().await;
                crate::gameplay_transport::attack::gate_tests::gate(
                    &mut runtime,
                    actor,
                    session,
                    "pacified",
                );
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get_mut(&runtime, actor, session)
                    .ok_or("current player")?
                    .cooldowns
                    .groups
                    .insert(
                        STAIRHOP_COOLDOWN_KEY.into(),
                        SemanticTimeMicros::from_micros(STAIRHOP_MICROS),
                    );
            }
            let bad = UseIntent {
                use_with: Some(EntityRef {
                    generation: victim.generation + 1,
                    ..victim
                }),
                ..intent.clone()
            };
            send_use(
                client,
                first_id,
                &bad,
                Expected::Result(UseDisposition::RequirementNotMet),
            )
            .await?;
            owner
                .states
                .test_owner_time
                .store(STAIRHOP_MICROS + 1, Ordering::Relaxed);
            send_use(
                client,
                first_id + 1,
                &bad,
                Expected::Result(UseDisposition::RequirementNotMet),
            )
            .await?;
        }
        Case::TooFar => {
            send_use(
                client,
                first_id,
                &intent,
                Expected::Result(UseDisposition::TooFar),
            )
            .await?;
        }
        Case::NoCapability => {
            send_use(
                client,
                first_id,
                &intent,
                Expected::Result(UseDisposition::Rejected),
            )
            .await?
        }
        Case::UnqualifiedSource => {
            send_use(
                client,
                first_id,
                &intent,
                Expected::Result(UseDisposition::NothingToUse),
            )
            .await?
        }
        Case::StaleSession => {
            let changed = sqlx::query("UPDATE game_durability_reconnect_sessions SET current_transport_ref=$1,current_generation=current_generation+1 WHERE game_session_id=encode($2,'hex')::uuid")
                .bind([11_u8;16].as_slice()).bind(id(50).as_slice()).execute(&harness.pool).await?;
            assert_eq!(changed.rows_affected(), 1);
            // Capability 6's existing visibility timer wakes the idle serve loop.
            // Its security refresh retires this transport without any USE input.
            loop {
                match read_frame(client).await {
                    Ok(frame) => {
                        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                        assert_ne!(envelope.message_type(), MessageType::CommandResult);
                        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
                        if envelope.message_type() == MessageType::LivenessProbe {
                            // Do not let missed-probe retirement substitute for the
                            // stale transport proof. This peer applies no state deltas.
                            let probe =
                                oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload())
                                    .map_err(debug)?;
                            let ack = oteryn_protocol_oteryn::encode_liveness_ack(
                                envelope.connection_generation(),
                                probe,
                                0,
                            )
                            .map_err(debug)?;
                            let length = u32::try_from(ack.len())?;
                            let written = async {
                                client.write_u32(length).await?;
                                client.write_all(&ack).await
                            }
                            .await;
                            if let Err(error) = written {
                                // A concurrent security retirement may close the peer
                                // before its ACK. Still require the actual EOF below.
                                assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
                            }
                        }
                    }
                    Err(error) => {
                        assert_eq!(
                            error
                                .downcast_ref::<std::io::Error>()
                                .map(std::io::Error::kind),
                            Some(std::io::ErrorKind::UnexpectedEof)
                        );
                        break;
                    }
                }
            }
        }
        Case::LostContent => {
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,1,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).bind([9_u8;32].as_slice()).bind([8_u8;32].as_slice()).bind([7_u8;32].as_slice()).execute(&harness.pool).await?;
            send_use(client, first_id, &intent, Expected::Disconnect).await?;
        }
        Case::BeforeCommit | Case::AfterCommit | Case::StaleRevision => {
            test_faults::arm(if case == Case::AfterCommit {
                Point::AfterCommit
            } else {
                Point::BeforeCommit
            });
            send_use(client, first_id, &intent, Expected::Disconnect).await?;
        }
    }
    if RUNE_SERVING_TIMEOUT
        .try_with(|(_, reached)| reached.set(true))
        .is_ok()
    {
        // Hold the real peer open after validating its USE reply. The shared
        // serving deadline must cancel this exchange and clean up its database.
        std::future::pending::<()>().await;
    }
    client.shutdown().await?;
    Ok(intent)
}

async fn serve_cast(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: AdmittedSession,
    victim: EntityRef,
    case: Case,
    original: Option<UseIntent>,
) -> TestResult<(AdmittedSession, UseIntent)> {
    // The direct fixture has no node maintenance loop. A cancelled/expired pass
    // may have retired the sole holder before this connection's snapshot reads.
    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    let first_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    if let Some(intent) = &original {
        let payload = encode_item_use_intent(intent).map_err(debug)?;
        let frame = test_command(first_id - 1, COMMAND_TYPE_USE_INTENT, &payload);
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
    }
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        match end {
            ConnectionEnd::AdmittedThenDisconnected(session) => {
                Ok::<_, Box<dyn std::error::Error>>(session)
            }
            other => Err(format!("unexpected connection end: {other:?}").into()),
        }
    };
    let (admitted, cast) = join_two(
        serving,
        client_cast(
            &mut client,
            owner,
            harness,
            victim,
            case,
            original,
            first_id,
        ),
    )
    .await;
    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    Ok((admitted?, cast?))
}

pub(super) fn install_source_rune_rooms<'a>(
    owner: &mut ComposedFreshAdmission<'a, '_, '_>,
    room: &'a crate::content::QualifiedNativeEntryRoom,
) {
    owner.rooms = SeamRooms::new(Some(room), Some(room));
}

tokio::task_local! {
    pub(super) static RUNE_SERVING_TIMEOUT:
        (std::cell::RefCell<Option<String>>, std::cell::Cell<bool>);
}

pub(super) async fn run_case(admin: String, case: Case) -> TestResult {
    run_case_with_reward_holder(admin, case, false).await
}

pub(super) async fn run_case_with_reward_holder(
    admin: String,
    case: Case,
    hold_reward_checkout: bool,
) -> TestResult {
    let trained_caster = matches!(
        case,
        Case::ParalyzeMonster
            | Case::ParalyzePlayer
            | Case::ParalyzeEquippedPlayer { .. }
            | Case::HealingOwnSummon(_)
            | Case::OffensiveRune(..)
            | Case::ClosedSuddenDeath
            | Case::MagnoliaDeathHealing
    );
    let harness =
        Harness::create_with_admission_seed(admin, "rune_bridge", !trained_caster, false).await?;
    super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(harness, async |harness| {
        if RUNE_SERVING_TIMEOUT.try_with(|_| ()).is_ok() {
            let name = sqlx::query_scalar::<_, String>("SELECT current_database()")
                .fetch_one(&harness.pool)
                .await?;
            RUNE_SERVING_TIMEOUT.with(|(database, _)| {
                assert!(database.replace(Some(name)).is_none());
            });
        }
        run_fixture(harness, case, trained_caster, hold_reward_checkout).await
    })
    .await
}

async fn run_fixture(
    harness: &Harness,
    case: Case,
    trained_caster: bool,
    hold_reward_checkout: bool,
) -> TestResult {
    prepare_current_session(harness).await?;
    if case.player_target() {
        harness.seed_pvp_target().await?;
        super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(harness)
            .await?;
    }
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room().clone();
    let start = if case == Case::Protection {
        MovementLocalPosition {
            x: 2,
            y: 0,
            floor: -7,
        }
    } else {
        CASTER
    };
    let target_position = if case == Case::Protection {
        MovementLocalPosition {
            x: 1,
            y: 0,
            floor: -7,
        }
    } else if case == Case::TooFar {
        MovementLocalPosition {
            x: 10,
            y: 10,
            floor: CASTER.floor,
        }
    } else {
        VICTIM
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let stack_at = match case {
        Case::OffensiveRune(
            _,
            OffensiveTarget::Stack
            | OffensiveTarget::HiddenStack
            | OffensiveTarget::NativeHiddenStack,
        ) => Some(VICTIM),
        Case::OffensiveRune(_, OffensiveTarget::Bare) => Some(CASTER),
        _ => None,
    };
    let dependencies = Dependencies::with_content_and_capacity(
        channel_pin.clone(),
        room.clone(),
        native.spell_book().clone(),
        2 + usize::from(stack_at.is_some()),
    )?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let target_key = match case {
        Case::EngencTraining => "oteryn:creature.party_skeleton",
        Case::MagnoliaDeathHealing => "oteryn:creature.the_moonsnow_magnolia",
        _ => "oteryn:creature.rat",
    };
    let mut victim = None;
    {
        let mut runtime = dependencies.runtime.lock().await;
        // Keep damage/replay observations deterministic across the Forge population tick.
        let mut policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == target_key)
            .ok_or("target creature policy")?
            .as_ref()
            .clone();
        policy.forge_difficulty = None;
        let policies =
            crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                native.source_digest(),
                vec![policy],
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(policies)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        if !case.player_target() {
            runtime
                .realize_native_qualification_spawn(
                    channel_pin.clone(),
                    target_key,
                    target_position,
                )
                .map_err(debug)?;
            let creature = runtime.visible_entities().creatures[0];
            if case == Case::MagnoliaDeathHealing {
                let maximum = runtime
                    .companion_policy(target_key)
                    .map_err(debug)?
                    .maximum_health;
                runtime
                    .set_test_creature_health(creature.actor, maximum / 2)
                    .map_err(debug)?;
            }
            if matches!(case, Case::HealingOwnSummon(_)) {
                runtime
                    .set_test_creature_health(creature.actor, 1)
                    .map_err(debug)?;
                let snapshot = runtime.companion_snapshot(creature.actor).map_err(debug)?;
                let assigned = runtime
                    .compare_assign_companion(actor, session, &snapshot)
                    .map_err(debug)?;
                let master = assigned.state.master.ok_or("summon master")?;
                assert_eq!((master.actor, master.session), (actor, session));
            }
            victim = Some(EntityRef {
                identity: creature.actor.placement_identity(),
                generation: creature.generation,
            });
        }
    }
    let mut owner = dependencies.owner(harness, &authority);
    owner.active_generation = Some(active);
    install_source_rune_rooms(&mut owner, &room);
    if case.player_target() {
        victim =
            Some(super::paralyze_rune_fixtures::initialize_player(&dependencies, &owner).await?);
    }
    let victim = victim.ok_or("rune target")?;
    let native_hidden_stack = matches!(
        case,
        Case::OffensiveRune(_, OffensiveTarget::NativeHiddenStack)
    );
    let _owner_clock = native_hidden_stack.then(|| owner.freeze_owner_clock_for_test());
    let hidden_at = native_hidden_stack.then(|| owner.owner_now());
    let stacked_rat = if let Some(at) = stack_at {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .realize_native_qualification_spawn(
                channel_pin,
                target_key,
                MovementLocalPosition { y: at.y + 1, ..at },
            )
            .map_err(debug)?;
        let rat = runtime.visible_entities().creatures[0].actor;
        if let Some(now) = hidden_at {
            hide_native_creature(&mut runtime, rat, now)?;
        }
        let before = runtime.read_actor_position(rat).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, at)
            .map_err(debug)?;
        let initial = runtime
            .live_creature_health(rat)
            .ok_or("live stacked rat")?;
        assert_eq!(
            runtime.current_top_actor_on_cell(at).map_err(debug)?,
            Some(rat)
        );
        Some((rat, initial))
    } else {
        None
    };
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    if trained_caster {
        owner.admit_progression_session(&mut admitted).await;
        let progression = owner
            .progression_binding(session)
            .ok_or("caster progression")?;
        harness.root.commit_character_experience(
            &authority, &harness.node, current_fence(&owner, session).await?,
            crate::durability::character_progression::ExperienceAwardRequest {
                occurrence: crate::durability::character_progression::ExperienceRewardOccurrence::from_bytes(id(92)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(2_347_900),
                context: progression.context.clone(), policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(), policy: progression.policy.clone(),
            },
        ).await.map_err(debug)?;
    }
    let formula = native.training_formula().ok_or("training formula")?;
    let vocation = if matches!(case, Case::OffensiveRune(3182, _)) {
        "paladin"
    } else {
        "druid"
    };
    let build =
        convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
    assert!(matches!(
        harness
            .root
            .commit_character_build(
                &authority,
                &harness.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: DurableBuildState::default(),
                    after: build.clone(),
                    pruned_stance: None,
                },
                formula
            )
            .await
            .map_err(debug)?,
        BuildCommitOutcome::Committed(_)
    ));
    let build = if trained_caster {
        let trained =
            DurableBuildState::new(build.vocation(), (18, 0), build.skills()).map_err(debug)?;
        harness
            .root
            .commit_character_build(
                &authority,
                &harness.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                    cause: BuildCause::Training,
                    before: build,
                    after: trained.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        trained
    } else {
        build
    };
    {
        let runtime = dependencies.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        vocation: crate::spell::Vocation::from_key(build.vocation())
                            .ok_or("caster vocation")?,
                        level: if trained_caster { 54 } else { 50 },
                        magic_level: if trained_caster { 18 } else { 0 },
                        max_mana: if trained_caster { 2000 } else { 90 },
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("present caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    assert!(owner.offered_capabilities().iter().all(|c| c.id != 22));
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        if matches!(case, Case::CrossFloor { .. }) {
            BUNDLE_WORLD_OFFERED_CAPABILITIES
        } else {
            RUNE_USE_OFFERED
        },
        match case {
            Case::NoCapability => &[4, 6, 15],
            Case::CrossFloor { detail: true } => &[4, 6, 15, 22, CAPABILITY_REFUSAL_DETAIL_V1],
            _ => &[4, 6, 15, 22],
        },
    )
    .ok_or("injected selection")?;
    // Fixture data only. Admission, source policy, caster facts and payment below
    // are read by the real current owners, with all normal runtime fences.
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let offensive_key;
    let source_key = if case == Case::UnqualifiedSource {
        "oteryn:item.tibia.i3607"
    } else if let Case::HealingOwnSummon(source_key) = case {
        source_key
    } else if case == Case::EngencTraining {
        "oteryn:item.tibia.i17512"
    } else if matches!(
        case,
        Case::ParalyzeMonster | Case::ParalyzePlayer | Case::ParalyzeEquippedPlayer { .. }
    ) {
        "oteryn:item.tibia.i3165"
    } else if let Case::OffensiveRune(item, _) = case {
        offensive_key = format!("oteryn:item.tibia.i{item}");
        &offensive_key
    } else {
        "oteryn:item.tibia.i3174"
    };
    if case.uses_closed_sudden_death() {
        seed_main_backpack(
            harness,
            &[
                ("oteryn:item.tibia.i3155", 3),
                ("oteryn:item.tibia.i2854", 1),
            ],
        )
        .await?;
    } else {
        seed_main_backpack(harness, &[(source_key, 3)]).await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    if case.uses_closed_sudden_death() {
        super::qengine_rewards_fixtures::into_bag(&owner, &admitted, id(71), id(72), 8000).await?;
    }
    if case.uses_closed_sudden_death()
        || matches!(
            case,
            Case::Replay
                | Case::ParalyzeMonster
                | Case::ParalyzePlayer
                | Case::ParalyzeEquippedPlayer { .. }
        )
    {
        // This direct fixture has no Channel maintenance loop. Finish the real
        // map owner setup before either the vitals timer or the first rune USE.
        assert!(
            AdmissionRetryBudget::for_root(&session, &harness.root)
                .retry_until(async || owner.ensure_source_map_initialized().await)
                .await,
            "source map is ready before serving rune commands"
        );
    }
    if case == Case::EngencTraining {
        super::engenc_ordinary_hits_fixtures::prepare_rune(&mut owner, session).await?;
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            serve_cast(&owner, harness, admitted, victim, case, None),
        )
        .await??;
        super::engenc_ordinary_hits_fixtures::assert_rune(&harness.pool).await?;
        return Ok(());
    }
    if matches!(
        case,
        Case::ParalyzeMonster
            | Case::ParalyzePlayer
            | Case::ParalyzeEquippedPlayer { .. }
            | Case::OffensiveRune(..)
    ) {
        // Reuse the already admitted opponent and Open PvP policy of the paralysis case.
        let fixture = if matches!(case, Case::OffensiveRune(..)) {
            Case::ParalyzePlayer
        } else {
            case
        };
        super::paralyze_rune_fixtures::prepare_target_state(&owner, harness, victim, fixture)
            .await?;
        // These scenarios cast at the end of the committed login protection window.
        let _login_window = if case.player_target() {
            let decided_at =
                super::paralyze_rune_fixtures::login_protection_decided_at(harness, session)
                    .await?;
            let expires_at = decided_at
                .checked_add(10)
                .ok_or("login protection expiry")?;
            Some(crate::durability::pvp_live::login_protection_clock::at(
                expires_at,
            ))
        } else {
            None
        };
        if matches!(case, Case::OffensiveRune(_, OffensiveTarget::HiddenStack)) {
            super::paralyze_rune_fixtures::hide_player(&owner, victim).await?;
        }
        if let Some(now) = hidden_at {
            assert_eq!(
                owner.owner_now(),
                now,
                "native invisibility uses frozen owner time"
            );
        }
        let cast = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            serve_cast(&owner, harness, admitted, victim, case, None),
        );
        if hold_reward_checkout {
            owner
                .with_cast_reward_holder_busy_for_test(cast)
                .await???;
        } else {
            cast.await??;
        }
        let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        let refused = matches!(case, Case::ParalyzeEquippedPlayer { open_pvp: false });
        assert_eq!(
            quantity,
            if refused { 3 } else { 2 },
            "rune charge consumption"
        );
        if matches!(
            case,
            Case::ParalyzePlayer | Case::ParalyzeEquippedPlayer { .. }
        ) {
            let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm WHERE game_session_id=encode($1,'hex')::uuid AND damage=0")
                .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(
                harm,
                i64::from(!refused),
                "paralysis records condition-only PvP aggression on commit"
            );
        }
        if matches!(case, Case::OffensiveRune(..)) {
            let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm WHERE game_session_id=encode($1,'hex')::uuid AND damage>0")
                .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
            let hit_rat = matches!(case, Case::OffensiveRune(_, OffensiveTarget::HiddenStack));
            assert_eq!(
                harm,
                i64::from(!hit_rat),
                "only the bottom visible actor takes damage"
            );
            if let Some((rat, initial)) = stacked_rat {
                let remaining = owner
                    .runtime
                    .lock()
                    .await
                    .live_creature_health(rat)
                    .unwrap_or(0);
                assert_eq!(
                    remaining < initial,
                    hit_rat,
                    "damage to the stacked rat follows tile visibility and order"
                );
            }
        }
        return Ok(());
    }
    let victim_actor = owner.runtime.lock().await.visible_entities().creatures[0].actor;
    let initial_health = owner
        .runtime
        .lock()
        .await
        .live_creature_health(victim_actor)
        .ok_or("live target")?;
    let (resumed, original) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        serve_cast(&owner, harness, admitted, victim, case, None),
    )
    .await??;
    if case.uses_closed_sudden_death() {
        let (remaining, receipts): (i64, i64) = sqlx::query_as(
            "SELECT i.quantity,(SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($2,'hex')::uuid)
             FROM game_item_instances i JOIN game_item_nested_entries n USING(item_instance_id)
             WHERE i.item_instance_id=encode($1,'hex')::uuid AND n.parent_item_instance_id=encode($3,'hex')::uuid"
        ).bind(id(71).as_slice()).bind(session.as_bytes().as_slice()).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!((remaining, receipts), (2, 1));
        let health = owner
            .runtime
            .lock()
            .await
            .live_creature_health(victim_actor)
            .unwrap_or(0);
        if case == Case::MagnoliaDeathHealing {
            assert!(
                health > initial_health,
                "the Moonsnow Magnolia gains health from a committed Sudden Death rune"
            );
            eprintln!("POSTGRES_CASE_COMPLETED moonsnow_magnolia_sudden_death_healing");
        } else {
            assert!(health < initial_health);
        }
        return Ok(());
    }
    if case == Case::StaleSession {
        assert_eq!(
            resumed.continuity.next_command_id,
            admitted.continuity.next_command_id
        );
        assert_eq!(
            resumed.continuity.server_sequence,
            admitted.continuity.server_sequence
        );
        let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?;
        assert_eq!(
            current.session_state(),
            crate::foundation::GameSessionState::Active
        );
        let current = item_fence_of(current).ok_or("current stale-session item fence")?;
        let old = admitted.item_fence.ok_or("original admitted item fence")?;
        assert_eq!(
            current.connection_generation.get(),
            old.connection_generation.get() + 1
        );
        assert_ne!(current, old);
        // Independently exercise the real rune owner with the stale admitted fence.
        // A valid persisted source key prevents a malformed-key refusal standing in
        // for use_legacy_rune's first, current-session fence check.
        let command = crate::gameplay_transport::connection::UseCommand {
            game_session_id: session,
            command_id: admitted.continuity.next_command_id,
            item_fence: admitted.item_fence,
        };
        let refused = owner
            .use_rune(
                actor,
                command,
                original.clone(),
                Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                    71,
                ))),
                true,
                false,
            )
            .await
            .ok_or("stale rune owner returns a deterministic refusal")?;
        assert_eq!(refused.disposition, UseDisposition::Rejected);
    }
    if case == Case::LostContent {
        assert_eq!(
            resumed.continuity.next_command_id,
            admitted.continuity.next_command_id + 1
        );
    }
    if matches!(
        case,
        Case::BeforeCommit | Case::AfterCommit | Case::StaleRevision
    ) {
        assert_eq!(
            resumed.continuity.next_command_id,
            admitted.continuity.next_command_id + 1
        );
        assert!(!owner.states.command_ingress.resumable(&resumed));
        let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(quantity, if case == Case::AfterCommit { 2 } else { 3 });
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim_actor),
            Some(initial_health),
            "no owner effect is installed before reconciliation"
        );
        if case == Case::StaleRevision {
            // Adversarial persisted-state substitution, using the fixture's seed role.
            // The normal Item guard deliberately rejects this direct write.
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_item_instances SET state_revision=state_revision+1 WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        // A cancelled/expired pass can retire the sole holder before the next
        // connection's inventory snapshot. Exercise that state deterministically.
        if case == Case::BeforeCommit {
            owner.root.request_ready();
            assert!(owner.root.maintain_ready_once().await.map_err(debug)?);
            let holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready())
                .map_err(debug)?;
            holder.close().await?;
            owner.root.request_ready();
            assert!(!owner.root.is_ready());
        }
        let (refused, _) = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            serve_cast(
                &owner,
                harness,
                resumed,
                victim,
                case,
                Some(original.clone()),
            ),
        )
        .await??;
        assert_eq!(
            refused.continuity.next_command_id,
            resumed.continuity.next_command_id
        );
        let after_refusal: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(after_refusal, quantity);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim_actor),
            Some(initial_health)
        );
        // Retain the family's original cancellation/reconciliation qualification. This
        // is owner reconciliation of its retained batch, not another client execution
        // or permission to resume the unresolved common ingress.
        let command = crate::gameplay_transport::connection::UseCommand {
            game_session_id: session,
            command_id: admitted.continuity.next_command_id,
            item_fence: admitted.item_fence,
        };
        let expected = if case == Case::StaleRevision {
            UseDisposition::Rejected
        } else {
            UseDisposition::Committed
        };
        let result = owner
            .use_rune(actor, command, original.clone(), None, true, false)
            .await
            .ok_or("owner reconciles its retained original")?;
        assert_eq!(result.disposition, expected);
        if case != Case::StaleRevision {
            let health = owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim_actor);
            let replay = owner
                .use_rune(actor, command, original, None, true, false)
                .await
                .ok_or("owner retains its reconciled original")?;
            assert_eq!(replay.disposition, UseDisposition::Committed);
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .live_creature_health(victim_actor),
                health
            );
        }
        assert!(!owner.states.command_ingress.resumable(&resumed));
    }
    let (quantity, revision): (i64, String) = sqlx::query_as("SELECT quantity,state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
    let committed = matches!(case, Case::Replay | Case::BeforeCommit | Case::AfterCommit);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(receipts, i64::from(committed));
    assert_eq!(quantity, if committed { 2 } else { 3 });
    assert_eq!(
        revision,
        if committed || case == Case::StaleRevision {
            "2"
        } else {
            "1"
        }
    );
    let health = owner
        .runtime
        .lock()
        .await
        .live_creature_health(victim_actor)
        .unwrap_or(0);
    if committed {
        assert!(health < initial_health);
    } else {
        assert_eq!(health, initial_health);
    }
    Ok(())
}
