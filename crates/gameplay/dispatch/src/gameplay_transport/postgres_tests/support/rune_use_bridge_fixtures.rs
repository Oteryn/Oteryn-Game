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
    IntenseHealingSelfTile,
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
            use_with: (case != Case::IntenseHealingSelfTile).then_some(victim),
            use_with_map_item: None,
            use_with_position: (case == Case::IntenseHealingSelfTile).then_some(
                SpellTargetPosition {
                    x: CASTER.x,
                    y: CASTER.y,
                    floor: -CASTER.floor,
                },
            ),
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
        Case::IntenseHealingSelfTile => {
            send_use(client, first_id, &intent, Expected::Result(UseDisposition::Committed))
                .await?;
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
                    set_expert_modes_when_ready(owner, actor, session, command_id, modes).await?,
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
    let (admitted, cast) = join_two(serving, async {
        let cast = client_cast(
            &mut client,
            owner,
            harness,
            victim,
            case,
            original,
            first_id,
        )
        .await;
        if let Err(error) = &cast {
            // Show the error and end the connection: a later timeout can hide it.
            eprintln!("rune client stopped: {error}");
            let _ = client.shutdown().await;
        }
        cast
    })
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
            | Case::IntenseHealingSelfTile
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

#[path = "rune_use_bridge_fixtures/fixture_run.rs"]
mod fixture_run;
use fixture_run::run_fixture;

/// Sets the caster's modes beside its serving connection, whose cadence shares the one
/// durability holder. This direct call has no command retry, so a refused checkout is repeated
/// here at the holder's return; every other failure ends the case.
pub(super) async fn set_expert_modes_when_ready(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    command_id: u64,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
) -> TestResult<oteryn_protocol_oteryn::attack::AttackIntentDisposition> {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match owner
                .set_expert_fight_modes(actor, session, command_id, modes)
                .await
            {
                Err(error) if error.is_holder_unavailable() => {}
                result => return result.map_err(debug).map_err(Into::into),
            }
            let now = tokio::time::Instant::now();
            owner
                .root
                .wait_holder_retry(now, now + std::time::Duration::from_millis(25))
                .await;
        }
    })
    .await?
}

/// Sets the caster's modes beside its serving connection, whose cadence shares the one
/// durability holder. This direct call has no command retry, so a refused checkout is repeated
/// here at the holder's return; every other failure ends the case.
pub(super) async fn set_expert_modes_when_ready(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    command_id: u64,
    modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
) -> TestResult<oteryn_protocol_oteryn::attack::AttackIntentDisposition> {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match owner
                .set_expert_fight_modes(actor, session, command_id, modes)
                .await
            {
                Err(error) if error.is_holder_unavailable() => {}
                result => return result.map_err(debug),
            }
            let now = tokio::time::Instant::now();
            owner
                .root
                .wait_holder_retry(now, now + std::time::Duration::from_millis(25))
                .await;
        }
    })
    .await?
}
