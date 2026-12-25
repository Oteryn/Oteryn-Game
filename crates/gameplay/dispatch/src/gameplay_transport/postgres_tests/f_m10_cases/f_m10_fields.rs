//! M10 wall and safe-field refusals through USE and STEP on the same connection.
use super::creature_push_fixtures::{reference, spawn};
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::e2e_mkt_rows::record_activation;
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, test_command};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{AdmissionRetryBudget, tcp_tls::write_frame};
use crate::spell::cast::CharacterCastFacts;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::creature_push::{
    CAPABILITY_CREATURE_PUSH_V1, COMMAND_TYPE_CREATURE_PUSH_INTENT, CreaturePushDisposition,
    CreaturePushIntent, encode_creature_push_intent,
};
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
    StepDirection, StepDisposition, decode_step_result, encode_step_intent,
};
use oteryn_protocol_oteryn::{
    CommandStatus, decode_command_result, decode_liveness_probe, decode_snapshot_chunk,
    encode_liveness_ack,
};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[derive(Clone, Copy)]
enum Field {
    MagicWall,
    SafeFire,
    ChargedFire,
}

#[test]
fn m10_fields_blocked_magic_wall_keeps_position_hp_and_rune_quantity() -> TestResult {
    on_thread(
        Field::MagicWall,
        "m10_fields_blocked_magic_wall_keeps_position_hp_and_rune_quantity",
    )
}

#[test]
fn m10_fields_safe_fire_allows_entry_without_a_condition_or_extra_charge() -> TestResult {
    on_thread(
        Field::SafeFire,
        "m10_fields_safe_fire_allows_entry_without_a_condition_or_extra_charge",
    )
}

#[test]
fn m10_fields_entry_precedes_delayed_damage_and_repeated_tick_spends_no_charge() -> TestResult {
    on_thread(
        Field::ChargedFire,
        "m10_fields_entry_precedes_delayed_damage_and_repeated_tick_spends_no_charge",
    )
}

#[test]
fn m10_creature_push_refuses_magic_wall_and_allows_nonblocking_field_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| scenario(admin, Field::MagicWall, FieldAction::Push).await)
                .map_err(|error| error.to_string())?;
            run(async |admin| scenario(admin, Field::SafeFire, FieldAction::Push).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "M10 creature push field scenario panicked")??;
    Ok(())
}

#[test]
fn m10_creature_push_ground_read_leaves_spell_lane_available_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_thread_for_action(
        Field::SafeFire,
        "m10_push_detached",
        FieldAction::ContendedPush,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldAction {
    Step,
    Push,
    ContendedPush,
}

fn on_thread(field: Field, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_thread_for_action(field, name, FieldAction::Step)
}

fn on_thread_for_action(field: Field, name: &str, action: FieldAction) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, field, action).await)
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "M10 field PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, field: Field, action: FieldAction) -> TestResult {
    let push_creature = action != FieldAction::Step;
    // Crystal 201189f8 data/scripts/runes/magic_wall.lua:15-21,40-44 and
    // src/creatures/combat/combat.cpp:1199-1211,2638-2660 define the wall and safe fire.
    let (tag, rune, product, world_type, step_disposition) = match field {
        Field::MagicWall => (
            "m10_magic_wall",
            3180,
            "oteryn:item.tibia.i2128",
            2_i16,
            StepDisposition::Blocked,
        ),
        Field::SafeFire => (
            "m10_safe_fire",
            3188,
            "oteryn:item.tibia.i2118",
            1_i16,
            StepDisposition::Moved,
        ),
        Field::ChargedFire => (
            "m10_charged_fire",
            3188,
            "oteryn:item.tibia.i2118",
            3_i16,
            StepDisposition::Moved,
        ),
    };
    let push_tag = format!("{tag}_push");
    let tag = match action {
        FieldAction::Step => tag,
        FieldAction::Push => push_tag.as_str(),
        FieldAction::ContendedPush => "m10_push_detached",
    };
    let harness = Harness::create_with_admission_seed(admin, tag, true, false).await?;
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = Dependencies::new()?.admitted.world_id;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active field content")?;
    let native = active.native_gameplay().ok_or("native field content")?;
    let map = crate::map::spell_tiles::tests::movement_arena::world();
    let room = pin.qualified_room();
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let start = MovementLocalPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    record_activation(&harness, &channel_pin).await?;
    let mut deps =
        Dependencies::with_content(channel_pin, room.clone(), native.spell_book().clone())?;
    deps.combat_room = Some(
        room.bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("qualified field room")?,
    );
    let mut owner = deps.owner(&harness, &authority);
    owner.active_generation = Some(active);
    let _clock = (push_creature || matches!(field, Field::ChargedFire))
        .then(|| owner.freeze_owner_clock_for_test());
    owner.movement_cells = (&cells).into();
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[11, 30],
        crate::foundation::RuntimeScopeRefV1::channel(world, deps.admitted.channel_id),
        1,
        "policy-1",
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .map_err(debug)?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = item_fence_of(current);
    let push_support = [
        4,
        6,
        11,
        CAPABILITY_PACED_MOVEMENT_V1,
        15,
        18,
        22,
        30,
        CAPABILITY_CREATURE_PUSH_V1,
        91,
    ];
    let support: &[u32] = if push_creature {
        &push_support
    } else {
        &[4, 6, 11, 15, 18, 22, 30, 91]
    };
    admitted.continuity.selected_capabilities = owner
        .required_capabilities
        .authenticate_support(support)
        .map_err(debug)?
        .selected();
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    let initial_build = DurableBuildState::default();
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &initial_build, "druid").map_err(debug)?;
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    for (ordinal, cause, before, after) in [
        (90, BuildCause::VocationChoice, initial_build, druid.clone()),
        (91, BuildCause::Training, druid, trained.clone()),
    ] {
        harness
            .root
            .commit_character_build(
                &authority,
                &harness.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(ordinal)).map_err(debug)?,
                    cause,
                    before,
                    after,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
    }
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        level: 50,
                        magic_level: 10,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &trained));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
    }
    let rune_key = format!("oteryn:item.tibia.i{rune}");
    let inventory_index = native.item_index().ok_or("inventory index")?;
    let rune_ref = inventory_index
        .definition_ref("Item", &rune_key, "definition-r1")
        .ok_or("rune profile")?;
    seed_main_backpack(&harness, &[(&rune_key, 3)]).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id, revision) VALUES(encode($1,'hex')::uuid, 1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user, encode($1,'hex')::uuid, 'policy-1')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies          (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)          VALUES(encode($1,'hex')::uuid, 'policy-1', $2, 20, 60000,          '99902524e052f37574194466c2949c576e4ab269', session_user, 'm10-field-step')",
    ).bind(id(42).as_slice()).bind(world_type).execute(&harness.pool).await?;
    if matches!(field, Field::ChargedFire) {
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_item_instances(item_instance_id, world_id, definition_family, \
             definition_production_key, definition_revision_ref, quantity, lifecycle, minted_transaction_id) \
             VALUES(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 'Item', \
                    'oteryn:item.tibia.i3048', 'definition-r1', 1, 1, encode($3,'hex')::uuid)",
        ).bind(id(180).as_slice()).bind(id(42).as_slice()).bind(id(181).as_slice())
            .execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_character_equipment_slots(character_id, slot, item_instance_id, world_id, placed_transaction_id) \
             VALUES(encode($1,'hex')::uuid, 8, encode($2,'hex')::uuid, encode($3,'hex')::uuid, encode($4,'hex')::uuid)",
        ).bind(id(41).as_slice()).bind(id(180).as_slice()).bind(id(42).as_slice())
            .bind(id(182).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                let expired: bool = sqlx::query_scalar(
                    "SELECT extract(epoch FROM clock_timestamp()) >= r.authorization_decided_at + 10 \
                     FROM game_durability_reconnect_sessions s \
                     JOIN game_durability_fresh_admission_receipts r \
                       ON r.replay_key = COALESCE(s.fresh_replay_key, s.initial_fresh_replay_key) \
                     WHERE s.game_session_id = encode($1,'hex')::uuid",
                ).bind(session.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                if expired {
                    return Ok::<(), sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        }).await??;
    }
    let wire_floor = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .ok_or("field wire frame")?
            .project(start)
            .ok_or("wire position")?
            .floor
    };
    let rune_quantity = async || -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(sum(quantity), 0)::bigint FROM game_item_instances              WHERE definition_production_key=$1 AND lifecycle=1",
        ).bind(&rune_key).fetch_one(&harness.pool).await?)
    };
    let placed_fields = async || -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM game_item_ground_locations              JOIN game_item_instances USING(item_instance_id) WHERE definition_production_key=$1",
        ).bind(product).fetch_one(&harness.pool).await?)
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let connection_paused = AtomicBool::new(false);
    let serving = async {
        let end = {
            let mut connection =
                std::pin::pin!(serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS));
            std::future::poll_fn(|context| {
                if connection_paused.load(Relaxed) {
                    return std::task::Poll::Pending;
                }
                connection.as_mut().poll(context)
            })
            .await
        };
        drop(server);
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
    };
    let driving = async {
        let mut handle = None;
        loop {
            let frame = read_gameplay_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        handle = decode_character_inventory(domain.payload)
                            .map_err(debug)?
                            .entries
                            .iter()
                            .find(|row| row.item_definition_ref == rune_ref)
                            .map(|row| row.handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        assert_eq!(rune_quantity().await?, 3);
        let target = SpellTargetPosition {
            x: start.x + 1,
            y: start.y,
            floor: wire_floor,
        };
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle.ok_or("rune handle")?),
            use_with: None,
            use_with_map_item: None,
            use_with_position: Some(target),
        })
        .map_err(debug)?;
        let cast = command(&mut client, 1, COMMAND_TYPE_USE_INTENT, &payload).await?;
        assert_eq!(
            decode_use_result(&cast).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(rune_quantity().await?, 2);
        assert_eq!(placed_fields().await?, 1);
        if push_creature {
            let from = MovementLocalPosition {
                x: target.x,
                y: target.y + 1,
                ..start
            };
            native
                .install_companion_policies(&mut *owner.runtime.lock().await)
                .map_err(debug)?;
            let creature = spawn(&owner, "oteryn:creature.troll", from).await?;
            let target_ref = reference(&owner, creature).await?;
            let mut before = owner
                .runtime
                .lock()
                .await
                .read_actor_position(creature)
                .map_err(debug)?;
            assert_eq!(before.position(), from);
            let expected = if matches!(field, Field::MagicWall) {
                CreaturePushDisposition::NotEnoughRoom
            } else {
                CreaturePushDisposition::Moved
            };
            let onto_field = MovementLocalPosition {
                x: target.x,
                y: target.y,
                ..start
            };
            let mut landing = onto_field;
            let mut intent = CreaturePushIntent {
                target: target_ref,
                destination: ActorPosition {
                    x: target.x,
                    y: target.y,
                    floor: target.floor,
                },
            };
            if action == FieldAction::ContendedPush {
                // The connection's own cadence also takes the lane, then waits for the scope
                // locks of the blocked read. Hold it between two of its owner turns, so the
                // lane shows what the push itself keeps.
                loop {
                    // This task also polls the connection. While a cadence turn holds the lane
                    // over its own holder pass, the wait is refused instead of queued.
                    let ready = match owner.root.await_ready().await {
                        Ok(()) => true,
                        Err(crate::durability::DurabilityError::HolderBusy(_)) => false,
                        Err(error) => return Err(error.into()),
                    };
                    let between_turns = ready
                        && owner.spell_lane.try_acquire().is_some()
                        && owner.runtime.try_lock().is_ok()
                        && owner.states.spell_states.try_lock().is_ok();
                    if between_turns {
                        connection_paused.store(true, Relaxed);
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                let pushed =
                    push_with_blocked_ground_read(&harness, &owner, admitted, intent, product)
                        .await;
                connection_paused.store(false, Relaxed);
                // The gate keeps no waker: let the joined connection be polled again.
                tokio::task::yield_now().await;
                let (lane_available, disposition) = pushed?;
                assert!(
                    lane_available,
                    "another owner can enter the lane during the SQL tile read"
                );
                // The intervening lane turn invalidates the first tile read. The push repeats
                // every check on a fresh read (`PushTiming::Retry`) and commits exactly once.
                assert_eq!(disposition, CreaturePushDisposition::Moved);
                let moved = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(creature)
                    .map_err(debug)?;
                assert_eq!(moved.position(), onto_field);
                assert_eq!(moved.revision(), before.revision() + 1);
                // The wire push below takes the creature back off the field.
                before = moved;
                landing = from;
                intent.destination = ActorPosition {
                    x: from.x,
                    y: from.y,
                    floor: target.floor,
                };
            }
            let payload = encode_creature_push_intent(&intent).map_err(debug)?;
            let result =
                command_result(&mut client, 2, COMMAND_TYPE_CREATURE_PUSH_INTENT, &payload).await?;
            assert_eq!(
                result,
                (CommandStatus::Accepted, vec![8, expected as u8]),
                "PUSH onto {product}",
            );
            let after = owner
                .runtime
                .lock()
                .await
                .read_actor_position(creature)
                .map_err(debug)?;
            if matches!(field, Field::MagicWall) {
                assert_eq!(after, before);
            } else {
                assert_eq!(after.position(), landing);
                assert_eq!(after.revision(), before.revision() + 1);
            }
            assert_eq!(
                command_result(&mut client, 2, COMMAND_TYPE_CREATURE_PUSH_INTENT, &payload).await?,
                (CommandStatus::DuplicateReplay, result.1),
            );
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(creature)
                    .map_err(debug)?,
                after,
            );
            client.shutdown().await?;
            tokio::io::copy(&mut client, &mut tokio::io::sink()).await?;
            return Ok::<_, Box<dyn std::error::Error>>(None);
        }
        let before = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, actor, session)
                .ok_or("field caster")?
                .vitals()
        };
        let step = command(
            &mut client,
            2,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &encode_step_intent(StepDirection::East),
        )
        .await?;
        assert_eq!(decode_step_result(&step).map_err(debug)?, step_disposition);
        let started = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, actor, session)
                .ok_or("post-step caster")?;
            let expected = if matches!(field, Field::MagicWall) {
                start
            } else {
                MovementLocalPosition {
                    x: start.x + 1,
                    ..start
                }
            };
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                expected
            );
            assert_eq!(state.vitals().mana, before.mana);
            let field_condition = state
                .owned_conditions()
                .instances()
                .iter()
                .find(|condition| condition.provenance().lineage.is_some());
            if matches!(field, Field::ChargedFire) {
                // Global Fire Field player damage is 10 on contact and 5 per
                // residual pulse. TibiaWiki Fire Field and the Might Ring
                // document the delayed fire and the ring's 20% resistance.
                assert_eq!(state.vitals().health, before.health - 8);
                Some(
                    field_condition
                        .ok_or("delayed fire condition")?
                        .started_at(),
                )
            } else {
                assert_eq!(state.vitals().health, before.health);
                assert!(field_condition.is_none());
                None
            }
        };
        // Let the server finish STEP publication before ending the wire phase.
        client.shutdown().await?;
        tokio::io::copy(&mut client, &mut tokio::io::sink()).await?;
        Ok::<_, Box<dyn std::error::Error>>(started.map(|at| (at, before.health)))
    };
    let ((), driven) = tokio::time::timeout(Duration::from_secs(25), async {
        tokio::join!(serving, driving)
    })
    .await?;
    if let Some((started, health_before)) = driven? {
        let charges = async || -> TestResult<(i32, i64)> {
            Ok(sqlx::query_as(
                "SELECT t.charges, (SELECT count(*) FROM game_item_timed_state_writes w \
                                    WHERE w.item_instance_id = t.item_instance_id) \
                 FROM game_item_timed_states t WHERE t.item_instance_id = encode($1,'hex')::uuid",
            )
            .bind(id(180).as_slice())
            .fetch_one(&harness.pool)
            .await?)
        };
        // Drive the exact semantic deadlines after the connection's SQL reads have ended.
        let tick = async |at| {
            AdmissionRetryBudget::for_root(&session, owner.root)
                .retry_command_guard(async || {
                    owner.root.await_ready().await?;
                    let (result, busy) =
                        crate::durability::observe_checkout_refusal(owner.tick_spell_periodic_at(
                            actor,
                            session,
                            SemanticTimeMicros::from_micros(at),
                        ))
                        .await;
                    match (result, busy) {
                        (None, Some(busy)) => {
                            Err(crate::durability::DurabilityError::HolderBusy(busy))
                        }
                        (result, _) => Ok(result),
                    }
                })
                .await
        };
        assert_eq!(charges().await?, (19, 1));
        let due = started.div_ceil(1_000) * 1_000 + 9_000_000;
        tick(due - 1_000).await?;
        assert_eq!(charges().await?, (19, 1), "a premature tick spends nothing");
        let (_, hit) = tick(due).await?.ok_or("first residual fire hit")?;
        assert_eq!(hit.health, health_before - 8 - 4);
        assert_eq!(charges().await?, (18, 2));
        assert_eq!(tick(due).await?, None);
        assert_eq!(
            charges().await?,
            (18, 2),
            "repeated tick spends no second charge"
        );
    }
    assert_eq!(rune_quantity().await?, 2);
    assert_eq!(placed_fields().await?, 1);
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn push_with_blocked_ground_read(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    intent: CreaturePushIntent,
    product: &str,
) -> TestResult<(bool, CreaturePushDisposition)> {
    let mut lock = harness.pool.begin().await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    // Lock only the field item: the push's tile read takes it FOR UPDATE, while
    // the item loop's plain ground read (which holds the spell lane) is not blocked.
    sqlx::query("SELECT 1 FROM game_item_instances WHERE definition_production_key=$1 FOR UPDATE")
        .bind(product)
        .fetch_all(&mut *lock)
        .await?;
    let actor = admitted.runtime_actor.ok_or("pusher")?;
    let push = owner.push_creature(actor, admitted.game_session_id, intent);
    let inspect = async {
        let lane_available = tokio::time::timeout(Duration::from_secs(5), async {
            let mut saw_tile_read = false;
            loop {
                // Match the scoped read's position check near the start of
                // the SQL, before PostgreSQL truncates the activity text.
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                     WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))
                       AND query LIKE '%g.stack_ordinal::text,%ARRAY[octet_length(g.spatial_position)%')",
                )
                .bind(blocker)
                .fetch_one(&harness.pool)
                .await?;
                if waiting {
                    saw_tile_read = true;
                    if owner.spell_lane.try_acquire().is_some() {
                        break Ok::<bool, sqlx::Error>(true);
                    }
                } else if saw_tile_read {
                    break Ok(false);
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        lock.rollback().await?;
        Ok::<_, Box<dyn std::error::Error>>(lane_available)
    };
    let (disposition, lane_available) = tokio::join!(push, inspect);
    Ok((lane_available?, disposition))
}

async fn command(
    client: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    Ok(command_result(client, id, kind, payload).await?.1)
}

async fn command_result(
    client: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let frame = test_command(id, kind, payload);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = read_gameplay_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn read_gameplay_frame(client: &mut DuplexStream) -> TestResult<Vec<u8>> {
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() != MessageType::LivenessProbe {
            return Ok(bytes);
        }
        let probe = decode_liveness_probe(frame.payload()).map_err(debug)?;
        let ack = encode_liveness_ack(frame.connection_generation(), probe, 0).map_err(debug)?;
        write_frame(client, &ack).await?;
    }
}
