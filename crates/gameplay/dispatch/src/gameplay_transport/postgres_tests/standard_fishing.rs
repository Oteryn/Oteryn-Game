//! M09: ordinary rod and bait reach the production wire and durable consume/mint owner.
use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_gameplay_world_change::contribution::{CORPSE_POLLUTION, LakeState};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[path = "standard_fishing/sewer_shock_replay.rs"]
mod sewer_shock_replay;

#[test]
fn m09_standard_fishing_wire_consumes_bait_and_replays_without_duplicate_fish() -> TestResult {
    run_fishing_case(false, false, None)
}

#[test]
fn m09_fishing_checkout_busy_queues_and_credits_once() -> TestResult {
    run_fishing_case(true, false, None)
}

#[test]
fn recovered_fishing_catch_credits_one_try_postgres() -> TestResult {
    run_fishing_case(false, false, Some(FishingRecovery::Resume))
}

#[test]
fn fishing_use_route_missing_bait_never_trains() -> TestResult {
    run_fishing_case(false, true, None)
}

#[test]
fn fishing_catch_credits_one_try_after_grace_expiry_postgres() -> TestResult {
    run_fishing_case(false, false, Some(FishingRecovery::GraceExpiry))
}

#[test]
fn fishing_committed_catch_credits_once_on_grace_expiry() -> TestResult {
    run_fishing_case(false, false, Some(FishingRecovery::RecordedGraceExpiry))
}

#[derive(Clone, Copy)]
enum FishingRecovery {
    Resume,
    GraceExpiry,
    RecordedGraceExpiry,
}

fn run_fishing_case(
    contend: bool,
    missing_bait: bool,
    recover: Option<FishingRecovery>,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(if missing_bait { 64 << 20 } else { 256 << 20 })
        .spawn(move || scenario(contend, missing_bait, recover).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "fishing e2e panic")??;
    eprintln!(
        "M09_PG_CASE_EXECUTED standard_fishing elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

async fn recover_catch(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    payload: &[u8],
    rod: std::num::NonZeroU32,
    recovery: FishingRecovery,
) -> TestResult {
    use super::item_craft_fixtures::{ExchangeOperands, exchange_for_receipt};
    use crate::gameplay_transport::connection::{ControlLossResult, GraceExpiryResult};
    use crate::gameplay_transport::item_craft::{
        FISHING_CREDIT_ATTEMPTS, STALL_EVENT_CRAFT_COMMIT,
    };
    use oteryn_gameplay_progression::hit_training::{FISHING_TRIES_PER_USE, SkillFamily};
    use oteryn_protocol_oteryn::world_object as wire;
    use std::{cell::Cell, time::Duration};

    let expire = matches!(
        recovery,
        FishingRecovery::GraceExpiry | FishingRecovery::RecordedGraceExpiry
    );
    let record_loss = matches!(recovery, FishingRecovery::RecordedGraceExpiry);
    let actor = admitted.runtime_actor.ok_or("fishing actor")?;
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("fishing fence")?;
    let formula = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("fishing training formula")?;
    let build = owner
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let facts = states
            .get(&runtime, actor, session)
            .ok_or("fishing spell state")?
            .character_facts();
        let facts = crate::spell::cast::CharacterCastFacts {
            vocation: crate::spell::Vocation::from_key(build.vocation())
                .ok_or("fishing vocation")?,
            magic_level: u32::from(build.magic().0),
            ..facts
        };
        let mut state =
            crate::spell::cast::PlayerSpellState::new(facts, 0, 0).ok_or("fishing caster")?;
        state.make_playable(owner.owner_now()).map_err(debug)?;
        state.load_owned_build(&build).map_err(debug)?;
        state
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
        assert!(states.replace_owned_player_state_test_fixture(&runtime, actor, session, state));
    }
    let fishing = SkillFamily::Fishing.index();
    if record_loss {
        assert!(
            owner.track_restored(
                session,
                actor,
                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                owner
                    .current_quest_fence_durable(session)
                    .await?
                    .ok_or("fishing fence")?,
            )
        );
    }
    let progress = async || {
        let occurrence = crate::durability::character_build::BuildOccurrence::from_bytes(id(93))
            .map_err(debug)?;
        let pending = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, actor, session)
                .ok_or("fishing spell state")?
                .prepare_training_checkpoint(owner.owner_now().get(), formula, occurrence, true)
                .map_err(debug)?
        };
        let state = if let Some(pending) = pending {
            pending.request.after
        } else {
            owner
                .root
                .read_character_build_state(owner.character, fence.character_id)
                .await
                .map_err(debug)?
        };
        Ok::<_, Box<dyn std::error::Error>>(state.skills()[fishing])
    };

    owner.states.command_ingress.admit(session);
    for ordinal in 1..=128 {
        let exchange = STALL_EVENT_CRAFT_COMMIT.scope(Cell::new(false), async {
            let result = exchange_for_receipt(
                owner,
                admitted,
                ordinal,
                payload,
                ExchangeOperands {
                    current_source: Some(rod),
                    ..Default::default()
                },
            )
            .await?;
            assert_eq!(
                STALL_EVENT_CRAFT_COMMIT.with(Cell::get),
                result.1.is_none(),
                "catch must reach the real COMMIT"
            );
            if record_loss && result.1.is_none() {
                assert_eq!(FISHING_CREDIT_ATTEMPTS.with(Cell::get), 0);
            }
            Ok::<_, Box<dyn std::error::Error>>(result)
        });
        let (next, reply, wire_payload) = FISHING_CREDIT_ATTEMPTS
            .scope(Cell::new(0), exchange)
            .await?;
        if let Some(reply) = reply {
            assert_eq!(reply, UseDisposition::NothingToUse);
            admitted = next;
            continue;
        }
        super::maintain_ready(owner.root).await?;
        if matches!(recovery, FishingRecovery::GraceExpiry) {
            super::seed_control_loss(&h.pool, &owner.runtime, actor, session, -1).await?;
        } else {
            let lose_control = owner.lose_control_for_cause(next, Duration::ZERO, None);
            let loss = if record_loss {
                // Exercise the real durable loss and expiry within the test's deadline.
                crate::gameplay_transport::control_loss::CONTROL_LOSS_TEST_GRACE_SECONDS
                    .scope(1, lose_control)
                    .await
            } else {
                lose_control.await
            };
            assert_eq!(loss, ControlLossResult::Recorded);
        }
        let ingress = &owner.states.command_ingress;
        let (original, retained, _) = ingress
            .pending_use_receipt(next.game_session_id, next.item_fence)
            .flatten()
            .ok_or("fishing receipt owner")?;
        assert_eq!(retained, wire_payload);
        if record_loss {
            assert_eq!(original.command_id().get(), ordinal);
            assert!(ingress.pending_reconciliation(original));
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&h.pool)
                    .await?,
                1
            );
        }
        let before = progress().await?;
        sqlx::query("ALTER TABLE game_item_craft_records RENAME TO unreadable_fishing_receipts")
            .execute(&h.pool)
            .await?;
        assert_eq!(owner.recover_pending_use_receipt(&next).await, None);
        sqlx::query("ALTER TABLE unreadable_fishing_receipts RENAME TO game_item_craft_records")
            .execute(&h.pool)
            .await?;
        let expected = oteryn_gameplay_progression::mana_training::advance(
            formula,
            build.vocation(),
            fishing + 1,
            before,
            FISHING_TRIES_PER_USE,
        );
        if expire {
            FISHING_CREDIT_ATTEMPTS
                .scope(Cell::new(0), async {
                    assert_eq!(
                        tokio::time::timeout(Duration::from_secs(30), async {
                            if record_loss {
                                Box::pin(owner.expire_session_control_loss(next)).await
                            } else {
                                owner.expire_control_loss(next).await
                            }
                        })
                        .await?,
                        GraceExpiryResult::Released,
                    );
                    let saved = owner
                        .root
                        .read_character_build_state(owner.character, fence.character_id)
                        .await
                        .map_err(debug)?;
                    assert_eq!(
                        saved.skills()[fishing],
                        expected,
                        "grace expiry must save the committed catch's Fishing try"
                    );
                    assert_eq!(FISHING_CREDIT_ATTEMPTS.with(Cell::get), 1);
                    if record_loss {
                        let expected_total = oteryn_gameplay_progression::mana_training::advance(
                            formula,
                            build.vocation(),
                            fishing + 1,
                            build.skills()[fishing],
                            ordinal * FISHING_TRIES_PER_USE,
                        );
                        assert_eq!(saved.skills()[fishing], expected_total);
                        assert!(!ingress.pending_reconciliation(original));
                        eprintln!("PG_MARKER grace expiry credited committed fishing catch once");
                    }
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .await?;
        } else {
            FISHING_CREDIT_ATTEMPTS
                .scope(Cell::new(0), async {
                    let (_, replay) = super::item_mutation_receipt::resume_replay_command(
                        owner,
                        next,
                        original,
                        wire::COMMAND_TYPE_USE_INTENT,
                        &retained,
                        next.continuity.server_sequence,
                    )
                    .await?;
                    assert_eq!(
                        wire::decode_use_result(&replay).map_err(debug)?,
                        UseDisposition::Committed
                    );
                    assert_eq!(
                        FISHING_CREDIT_ATTEMPTS.with(Cell::get),
                        1,
                        "the recovered catch must credit its Fishing try once"
                    );
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .await?;
            assert_eq!(
                progress().await?,
                expected,
                "the resumed live skill includes the Fishing try"
            );
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                .fetch_one(&h.pool)
                .await?,
            1
        );
        return Ok(());
    }
    Err("no catch in the bounded deterministic command sequence".into())
}

fn scenario(contend: bool, missing_bait: bool, recover: Option<FishingRecovery>) -> TestResult {
    run(async |admin| {
        use crate::gameplay_transport::item_craft::{
            FISHING_CHECKOUT_BARRIER, FISHING_CREDIT_ATTEMPTS,
        };
        let harness =
            Harness::create_with_admission_seed(admin, "standard_fishing", true, false).await?;
        super::reset();
        let recovery = if recover.is_some() {
            eprintln!("fishing recovery fixture database created");
            let source = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
            super::house_transfer_fixtures::prepare_owned_session(&harness).await?;
            Some(source)
        } else {
            prepare_current_session(&harness).await?;
            None
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) = if recover.is_some() {
            super::death_ml_loss_composed::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        } else {
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            )
        };
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let water = "oteryn:item.tibia.i4597";
        let bag = "oteryn:item.tibia.i2854";
        let rod = "oteryn:item.tibia.i3483";
        for key in [
            rod,
            water,
            "oteryn:item.tibia.i3492",
            "oteryn:item.tibia.i3578",
        ] {
            assert!(
                native.item_policy(key, "definition-r1").is_some(),
                "native fishing profile {key}"
            );
        }
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (water, reference(water).ok_or("water")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
        };
        // The production boot policy: an unknown fact blocks and is not pickupable.
        let definitions = |key: &str| {
            let policy = native.item_policy(key, "definition-r1").map(|p| p.record());
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.and_then(|p| p.attributes.blocks_movement),
                blocks_projectile: policy.and_then(|p| p.attributes.blocks_projectile).unwrap_or(true),
                pickupable: policy.is_some_and(|p| matches!(&p.semantics.physical, crate::content::ReferenceItemField::Known(physical) if physical.pickupable == crate::content::ReferenceItemField::Known(true))),
                door: false,
            })
        };
        let map = crate::map::boot::boot(
            &bytes,
            &boot_pins,
            deps.admitted.world_id,
            deps.admitted.channel_id,
            definitions,
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let (frame, revision) = if recover.is_some() {
            deps.combat_room = Some(super::rust_lottery_fixtures::bundle_action_room(
                &deps.room,
                &map,
                deps.admitted.world_id,
                &cells,
            )?);
            (
                map.frame_binding_digest(deps.admitted.world_id),
                map.map_revision_digest(),
            )
        } else {
            (
                pin.frame_binding().digest(),
                pin.qualified_room().map_revision_digest(),
            )
        };
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame,
            revision,
            (6, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
            super::initialize_positioned_actor_with_lease(&owner, &deps).await?;
        } else {
            deps.initialize(&owner).await;
        }
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&harness.pool).await?;
        let inventory = if missing_bait {
            &[(rod, 1), (bag, 1)][..]
        } else {
            &[(rod, 1), ("oteryn:item.tibia.i3492", 3)][..]
        };
        super::item_look_fixtures::seed_main_backpack(&harness, inventory).await?;
        super::achievement_granters::seed_gathering(&harness).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft offer selectable")?;
        let mut placement = map.base().digest().to_vec();
        let target_pos = crate::map::overlay::TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(target_pos, 1)
                .ok_or("target placement")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        // The wire helper resolves the current rod handle from the inventory snapshot.
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(3).ok_or("source")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(target.clone())),
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        if missing_bait {
            use crate::foundation::CommandStatus;
            use oteryn_protocol_oteryn::refusal_detail::{
                RefusalDetail, split_command_refusal_detail,
            };
            let rod = reference(rod).ok_or("rod definition")?;
            let outcome = UseDisposition::NothingToUse;
            let expected =
                oteryn_protocol_oteryn::world_object::encode_use_result(outcome).map_err(debug)?;
            let (status, legacy, _) =
                fishing_wire_reply(&owner, &mut admitted, &intent, rod).await?;
            assert_eq!(
                (status, legacy.as_slice()),
                (CommandStatus::Accepted, expected.as_slice())
            );
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18, 66, 744],
            )
            .ok_or("fishing refusal selection")?;
            for _ in 0..4 {
                let command_id = admitted.continuity.next_command_id;
                let (status, reply, actual) = FISHING_CREDIT_ATTEMPTS
                    .scope(std::cell::Cell::new(0), async {
                        let reply = fishing_wire_reply(&owner, &mut admitted, &intent, rod).await?;
                        assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 0);
                        Ok::<_, Box<dyn std::error::Error>>(reply)
                    })
                    .await?;
                assert_eq!(status, CommandStatus::Accepted);
                let (body, detail) = split_command_refusal_detail(&reply).map_err(debug)?;
                assert_eq!(body, expected);
                assert_eq!(detail, Some(RefusalDetail::FishingMissingBait));
                let (_, replay) = super::daily_reward_fixtures::serve_from(
                    &owner,
                    &mut admitted,
                    command_id,
                    &[(2, &actual)],
                )
                .await?;
                let replay = super::daily_reward_fixtures::results(&replay)?;
                assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
                assert_eq!(replay[0].2, reply);
            }
            let (_, wrong_rod, _) = fishing_wire_reply(
                &owner,
                &mut admitted,
                &intent,
                reference(bag).ok_or("bag definition")?,
            )
            .await?;
            assert_eq!(
                split_command_refusal_detail(&wrong_rod).map_err(debug)?.1,
                None
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?,
                0
            );
            eprintln!("FISHING-REFUSALS POSTGRES_CASE_COMPLETED");
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let Some(recovery) = recover {
            recover_catch(
                &harness,
                &owner,
                admitted,
                &payload,
                reference(rod).ok_or("fishing rod")?,
                recovery,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let mut caught = None;
        for command_id in 1..=128 {
            let operation = exchange(&owner, admitted, command_id, &payload, reference(rod));
            let (next, result, actual) = if contend {
                FISHING_CREDIT_ATTEMPTS.scope(std::cell::Cell::new(0), async {
                    let barrier = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
                    let operation = FISHING_CHECKOUT_BARRIER.scope(std::sync::Arc::clone(&barrier), operation);
                    let mut operation = std::pin::pin!(operation);
                    let result = tokio::select! {
                        result = &mut operation => {
                            let result = result?;
                            assert_eq!(result.1, UseDisposition::NothingToUse);
                            result
                        }
                        () = barrier.0.notified() => {
                            barrier.0.notify_one();
                            super::vertical_move_fixtures::queue_behind_busy_holder_then(&owner, &barrier, async { Some(operation.await) }, 0, async || {
                                assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 0);
                                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records").fetch_one(&harness.pool).await?;
                                assert_eq!(count, 0);
                                Ok(())
                            }).await?.ok_or("fishing did not answer after checkout")??
                        }
                    };
                    assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 1);
                    Ok::<_, Box<dyn std::error::Error>>(result)
                }).await?
            } else {
                operation.await?
            };
            admitted = next;
            match result {
                UseDisposition::Committed => {
                    caught = Some((command_id, actual));
                    break;
                }
                UseDisposition::NothingToUse => {
                    assert_eq!(
                        sqlx::query_scalar::<_, i64>(
                            "SELECT count(*) FROM game_item_craft_records"
                        )
                        .fetch_one(&harness.pool)
                        .await?,
                        0
                    );
                    let bait: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3492'").fetch_one(&harness.pool).await?;
                    assert_eq!(bait, 3);
                    super::achievement_granters::assert_gathering(&harness, None).await?;
                }
                other => return Err(format!("unexpected fishing refusal {other:?}").into()),
            }
        }
        let (command_id, actual) =
            caught.ok_or("no catch in the bounded deterministic command sequence")?;
        for (key, quantity) in [
            (rod, 1_i64),
            ("oteryn:item.tibia.i3492", 2),
            ("oteryn:item.tibia.i3578", 1),
        ] {
            let actual: i64 = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1").bind(key).fetch_one(&harness.pool).await?;
            assert_eq!(actual, quantity, "{key}");
        }
        let achievement = super::achievement_granters::assert_gathering(
            &harness,
            Some("oteryn:achievement/here_fishy_fishy"),
        )
        .await?;
        let (_, replay, _) = exchange(&owner, admitted, command_id, &actual, None).await?;
        assert_eq!(replay, UseDisposition::Committed);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                .fetch_one(&harness.pool)
                .await?,
            1
        );
        let fish: i64 = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3578' AND lifecycle=1").fetch_one(&harness.pool).await?;
        assert_eq!(fish, 1);
        assert_eq!(
            achievement,
            super::achievement_granters::assert_gathering(
                &harness,
                Some("oteryn:achievement/here_fishy_fishy"),
            )
            .await?
        );
        eprintln!("POSTGRES_CASE_COMPLETED P11 standard fishing grant and replay");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

// Use the handle published by this connection's own inventory snapshot. A handle
// captured before reconnect may name no item even though the rod is still carried.
async fn fishing_wire_reply(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    intent: &UseIntent,
    rod: std::num::NonZeroU32,
) -> TestResult<(crate::foundation::CommandStatus, Vec<u8>, Vec<u8>)> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::item_view::{
        STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, decode_command_result, decode_snapshot_chunk, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let before = *admitted;
    let id = before.continuity.next_command_id;
    let serving = async {
        let end = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async move {
        let handle = loop {
            let bytes = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() != MessageType::SnapshotChunk {
                continue;
            }
            let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
            if let Some(domain) = domains
                .iter()
                .find(|domain| domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY)
            {
                let inventory = decode_character_inventory(domain.payload).map_err(debug)?;
                break inventory
                    .entries
                    .iter()
                    .find(|entry| entry.item_definition_ref == rod)
                    .map(|entry| entry.handle)
                    .ok_or("current fishing tool handle")?;
            }
        };
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle),
            ..intent.clone()
        })
        .map_err(debug)?;
        let bytes = encode_client_command(
            before.continuity.connection_generation,
            &ClientCommandValue {
                command_id: id,
                command_type: 2,
                payload: &payload,
            },
        )?;
        client.write_u32(u32::try_from(bytes.len())?).await?;
        client.write_all(&bytes).await?;
        loop {
            let bytes = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                if reply.command_id == id {
                    client.shutdown().await?;
                    return Ok::<_, Box<dyn std::error::Error>>((
                        reply.status,
                        reply.payload.to_vec(),
                        payload,
                    ));
                }
            }
        }
    };
    tokio::select! {
        pair = tokio::time::timeout(std::time::Duration::from_secs(30), async { tokio::join!(serving, driving) }) => {
            let (end, reply) = pair?;
            let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
                return Err(format!("fishing dispatch ended: {end:?}").into());
            };
            *admitted = current;
            reply
        }
        result = super::item_craft_fixtures::maintain_ready(owner) => {
            result?;
            Err("fishing readiness driver ended".into())
        }
    }
}

include!("standard_fishing/gathering_cases.rs");
include!("standard_fishing/gathering_scenario.rs");
#[path = "standard_fishing/water_variants.rs"]
mod water_variants;
use water_variants::{assert_catch, assert_deposit, assert_next_save, fish_corpse, river_reset, seed_day};
