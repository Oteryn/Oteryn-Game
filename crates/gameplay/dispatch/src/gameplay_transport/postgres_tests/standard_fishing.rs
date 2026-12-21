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

#[test]
fn m09_gathering_wire_mutates_corpse_and_grants_inventory_once() -> TestResult {
    run_gathering(5908, 5969, Some(4012), Some(5878), true)
}
#[test]
fn m09_gathering_wire_failed_skinning_marks_corpse() -> TestResult {
    run_gathering(5908, 5969, Some(4012), None, true)
}
#[test]
fn m09_gathering_wire_marble_tier_removes_rock_and_grants_figurine() -> TestResult {
    run_gathering(5908, 10426, None, Some(10428), true)
}
#[test]
fn cach1_final_marble_sculpture_grants_marblelous_and_marble_madness() -> TestResult {
    run_gathering(5908, 10426, None, Some(10429), true)
}
#[test]
fn cach1_final_ice_sculpture_grants_ice_sculptor_and_cold_as_ice() -> TestResult {
    run_gathering(5908, 7445, Some(7446), None, true)
}
#[test]
fn cach1_blessed_stake_finishes_ice_and_grants_both_achievements() -> TestResult {
    run_gathering(5942, 7445, Some(7446), None, true)
}
#[test]
fn cach1_blessed_stake_finishes_marble_and_grants_both_achievements() -> TestResult {
    run_gathering(5942, 10426, None, Some(10429), true)
}
#[test]
fn cach1_ice_sculpture_admits_the_third_stage_without_an_award() -> TestResult {
    run_gathering(5908, 7442, Some(7444), None, true)
}
#[test]
fn cach1_ice_sculpture_admits_the_fourth_stage_without_an_award() -> TestResult {
    run_gathering(5908, 7444, Some(7445), None, true)
}
#[test]
fn m09_gathering_wire_dusting_grants_demon_dust() -> TestResult {
    run_gathering(5942, 5995, Some(4098), Some(5906), true)
}
#[test]
fn m09_gathering_wire_ice_sculpture_stays_on_map() -> TestResult {
    run_gathering(5908, 7441, Some(7442), None, true)
}
#[test]
fn m09_gathering_wire_failed_ice_removes_block() -> TestResult {
    run_gathering(5942, 7441, None, None, true)
}
#[test]
fn m09_gathering_wire_ice_hole_catches_rare_fish() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(7158), true)
}

#[test]
fn m09_gathering_wire_mechanical_sewer_water_reaches_complete_classifier() -> TestResult {
    run_gathering(9306, 4597, Some(4609), Some(9307), true)
}
#[test]
fn mechanical_sewer_shock_costs_health_and_applies_temporary_outfit() -> TestResult {
    run_gathering_at(
        9306,
        4597,
        Some(4597),
        None,
        false,
        true,
        SculptureSetup::SewerShock,
    )
}
#[test]
fn fishing_use_route_missing_mechanical_nail_never_trains() -> TestResult {
    run_gathering_at(
        9306,
        4597,
        Some(4597),
        None,
        false,
        true,
        SculptureSetup::MissingBait,
    )
}

#[test]
fn offered_fishing_bait_refuses_before_training_or_debit() -> TestResult {
    run_gathering_at(3483, 7236, None, None, false, false, SculptureSetup::OfferedBait)
}

#[test]
fn m09_gathering_wire_mechanical_water_outside_sewers_returns_nothing_to_use() -> TestResult {
    run_gathering_at(
        9306,
        4597,
        Some(4597),
        None,
        false,
        false,
        SculptureSetup::Base,
    )
}
#[test]
fn mechanical_water_outside_sewers_catches_fish_with_worm() -> TestResult {
    run_gathering_at(9306, 4597, Some(4609), Some(3578), true, false, SculptureSetup::Base)
}

#[test]
fn m09_gathering_wire_failed_catch_keeps_hole_and_bait() -> TestResult {
    run_gathering(3483, 7236, Some(7236), None, false)
}

#[test]
fn p11_ice_fishing_second_rare_species_grants_exquisite_taste() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(3580), true)
}
#[test]
fn p11_ice_fishing_third_rare_species_grants_exquisite_taste() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(7159), true)
}
#[test]
fn p11_ice_fishing_common_fish_counts_here_fishy_fishy() -> TestResult {
    run_gathering(3483, 7236, Some(7237), Some(3578), true)
}
#[test]
fn p11_mechanical_ice_fishing_grants_exquisite_taste() -> TestResult {
    run_gathering(9306, 7236, Some(7237), Some(7158), true)
}
#[test]
fn p11_failed_dusting_marks_corpse_without_advancing_ashes_to_dust() -> TestResult {
    run_gathering(5942, 5995, Some(4098), None, true)
}

#[test]
fn review_carried_ice_consumes_the_material_without_minting() -> TestResult {
    for tool in [5942, 5908] {
        for (before, after) in [(7441, 7442), (7442, 7444), (7444, 7445), (7445, 7446)] {
            run_gathering_at(
                tool,
                before,
                Some(after),
                None,
                true,
                false,
                SculptureSetup::Carried,
            )?;
        }
        run_gathering_at(
            tool,
            10426,
            None,
            Some(10429),
            true,
            false,
            SculptureSetup::Carried,
        )?;
    }
    Ok(())
}

#[test]
fn review_all_marble_tiers_keep_the_sculptor_inscription() -> TestResult {
    for tool in [5908, 5942] {
        for figurine in [10427, 10428, 10429] {
            run_gathering(tool, 10426, None, Some(figurine), true)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SculptureSetup {
    AuthoredDesert,
    RiverTerrain,
    RiverRetired,
    SewerShock,
    ShimmerCoolingDown,
    ShimmerCooldownExpired,
    Base,
    MissingBait,
    OfferedBait,
    Carried,
    NestedMaterial,
    FullBackpackNestedMaterial,
    FullBackpackNestedDropped,
    FullBackpackNestedTerrain,
    ObtainBag,
    ConfiguredObtain,
    FullBackpackQuiver,
    FullBackpackConfiguredQuiver,
    FullBackpackDirectMaterial,
    NestedTool,
    Dropped,
    DroppedIceLostAck,
    FullBackpack,
    Overweight,
    Offered,
}

#[test]
fn review_nested_sculpture_material_commits() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::NestedMaterial,
    )
}

#[test]
fn review_sculpture_prefers_configured_obtain_container() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::ConfiguredObtain,
    )
}

#[test]
fn review_sculpture_skips_configured_quiver_before_dropping() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::FullBackpackConfiguredQuiver,
    )
}

#[test]
fn review_full_backpack_nested_marble_uses_nested_space() -> TestResult {
    for tool in [5908, 5942] {
        for setup in [
            SculptureSetup::FullBackpackNestedMaterial,
            SculptureSetup::FullBackpackNestedDropped,
            SculptureSetup::FullBackpackNestedTerrain,
        ] {
            run_gathering_at(tool, 10426, None, Some(10429), true, false, setup)?;
        }
    }
    Ok(())
}

#[test]
fn review_marble_prefers_assigned_obtain_bag() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::ObtainBag,
    )
}

#[test]
fn review_marble_skips_ammunition_only_quiver() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::FullBackpackQuiver,
    )
}

#[test]
fn review_full_backpack_direct_marble_drops_figurine() -> TestResult {
    for tool in [5908, 5942] {
        run_gathering_at(
            tool,
            10426,
            None,
            Some(10429),
            true,
            false,
            SculptureSetup::FullBackpackDirectMaterial,
        )?;
    }
    Ok(())
}

#[test]
fn review_nested_sculpture_tool_commits() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::NestedTool,
    )
}

#[test]
fn review_dropped_sculpture_material_commits() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::Dropped,
    )
}

#[test]
fn dropped_ice_browse_reconciles_lost_sculpture_ack() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_gathering_at(
        5908,
        7441,
        Some(7442),
        None,
        true,
        false,
        SculptureSetup::DroppedIceLostAck,
    )
}

#[test]
fn review_full_backpack_sculpture_drops_figurine() -> TestResult {
    run_gathering_at(
        5908,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::FullBackpack,
    )
}

#[test]
fn review_overweight_sculpture_drops_figurine() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::Overweight,
    )
}

#[test]
fn review_offered_sculpture_material_is_refused() -> TestResult {
    run_gathering_at(
        5942,
        10426,
        None,
        Some(10429),
        true,
        false,
        SculptureSetup::Offered,
    )
}

fn run_gathering(
    tool: u16,
    target: u16,
    after: Option<u16>,
    yield_item: Option<u16>,
    committed: bool,
) -> TestResult {
    run_gathering_at(
        tool,
        target,
        after,
        yield_item,
        committed,
        true,
        SculptureSetup::Base,
    )
}

fn run_gathering_at(
    tool: u16,
    target: u16,
    after: Option<u16>,
    yield_item: Option<u16>,
    committed: bool,
    in_sewers: bool,
    setup: SculptureSetup,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(if matches!(setup, SculptureSetup::MissingBait) {
            64 << 20
        } else {
            256 << 20
        })
        .spawn(move || {
            gathering_scenario(tool, target, after, yield_item, committed, in_sewers, setup)
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "gathering e2e panic")??;
    eprintln!(
        "M09_PG_CASE_EXECUTED tool={tool} target={target} yield={yield_item:?} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

fn gathering_scenario(
    tool: u16,
    target_id: u16,
    after: Option<u16>,
    yield_item: Option<u16>,
    committed: bool,
    in_sewers: bool,
    setup: SculptureSetup,
) -> TestResult {
    let full_nested = matches!(
        setup,
        SculptureSetup::FullBackpackNestedMaterial
            | SculptureSetup::FullBackpackNestedDropped
            | SculptureSetup::FullBackpackNestedTerrain
    );
    let nested = matches!(
        setup,
        SculptureSetup::FullBackpackNestedMaterial
            | SculptureSetup::NestedMaterial
            | SculptureSetup::ConfiguredObtain
            | SculptureSetup::NestedTool
    );
    let dropped = matches!(
        setup,
        SculptureSetup::Dropped
            | SculptureSetup::FullBackpackNestedDropped
            | SculptureSetup::DroppedIceLostAck
    );
    let carried = nested
        || matches!(
            setup,
            SculptureSetup::Carried
                | SculptureSetup::Offered
                | SculptureSetup::FullBackpackDirectMaterial
        );
    let item_target = carried || dropped;
    let fallback = matches!(
        setup,
        SculptureSetup::FullBackpack
            | SculptureSetup::FullBackpackDirectMaterial
            | SculptureSetup::Overweight
            | SculptureSetup::FullBackpackQuiver
            | SculptureSetup::FullBackpackConfiguredQuiver
    );
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "m09_gathering", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let water_key = format!("oteryn:item.tibia.i{target_id}");
        let water = water_key.as_str();
        let bag = "oteryn:item.tibia.i2854";
        let tool_key = format!("oteryn:item.tibia.i{tool}");
        let rod = tool_key.as_str();
        let desert = matches!(target_id, 13989 | 13988) && setup != SculptureSetup::AuthoredDesert;
        let desert_terrain = setup == SculptureSetup::RiverTerrain;
        let epoch = if desert {
            river_reset(&harness, deps.admitted.world_id, 1).await?
        } else {
            0
        };
        let lake = matches!(target_id, 4610 | 12558..=12563);
        let deposit = tool == 4178;
        for key in [rod, "oteryn:item.tibia.i3492", "oteryn:item.tibia.i3578"] {
            assert!(
                native.item_policy(key, "definition-r1").is_some(),
                "native fishing profile {key}"
            );
        }
        if !deposit {
            assert!(native.item_policy(water, "definition-r1").is_some());
        }
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let sewer = in_sewers
            && tool == 9306
            && oteryn_gameplay_items::fishing::MECHANICAL_FISHING_WATER.contains(&target_id);
        let baitless_dirty_loot = oteryn_gameplay_items::fishing::WaterFishing::classify(
            tool, target_id, desert, sewer,
        ) == Some(oteryn_gameplay_items::fishing::WaterFishing::DirtyLoot);
        let bait_key = if sewer {
            oteryn_gameplay_items::fishing::NAIL
        } else {
            oteryn_gameplay_items::fishing::WORM
        };
        let (offset_x, offset_y) = if desert {
            (33425, 31523)
        } else if sewer {
            (32736, 31168)
        } else if lake {
            (32608, 32640)
        } else {
            (0, 0)
        };
        let start = crate::map::overlay::TilePos {
            x: offset_x + 6,
            y: offset_y + if lake { 2 } else { 0 },
            floor: if desert {
                -11
            } else if sewer {
                -8
            } else {
                -7
            },
        };
        let alternate = if target_id == oteryn_gameplay_items::fishing::DESERT_FISHING_WATER {
            "oteryn:item.tibia.i13988"
        } else {
            "oteryn:item.tibia.i13989"
        };
        let extra = if (desert || setup == SculptureSetup::AuthoredDesert) && !desert_terrain {
            vec![(
                alternate,
                reference(alternate)
                    .ok_or("other desert water state")?
                    .get()
                    - 1,
            )]
        } else {
            Vec::new()
        };
        let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_states(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (water, reference(water).ok_or("water")?.get() - 1),
            &extra,
        );
        if lake || sewer || desert {
            // Re-anchor the verified fixture at the exact gathering source.
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            let dx = start.x - 6;
            let dy = start.y;
            data.manifest.world.min_x += dx;
            data.manifest.world.max_x += dx;
            data.manifest.world.min_y += dy;
            data.manifest.world.max_y += dy;
            data.manifest.world.floors = vec![start.floor];
            for sector in &mut data.sectors {
                sector.floor = start.floor;
                sector.sx = (sector.sx * 32 + dx) / 32;
                sector.sy = (sector.sy * 32 + dy) / 32;
                for tile in &mut sector.tiles {
                    tile.x += dx;
                    tile.y += dy;
                }
            }
            if desert_terrain {
                use oteryn_world_bundle::bundle::{Family, PaletteEntry, Terrain, TerrainKind};
                let projected_water = data
                    .manifest
                    .palette
                    .iter_mut()
                    .find(|entry| entry.key == water)
                    .ok_or("desert fixture water")?;
                projected_water.key = "oteryn:terrain.tibia.i13989".into();
                projected_water.family = Family::Terrain;
                let terrain = Terrain {
                    kind: TerrainKind::Ground,
                    walkable: Some(true),
                    ground_speed: Some(200),
                    blocks_projectile: None,
                };
                projected_water.terrain = Some(terrain);
                let tile = data
                    .sectors
                    .iter_mut()
                    .flat_map(|sector| &mut sector.tiles)
                    .find(|tile| (tile.x, tile.y) == (start.x + 1, start.y))
                    .ok_or("projected river tile")?;
                tile.items.remove(0);

                data.manifest.palette.push(PaletteEntry {
                    key: "oteryn:terrain.tibia.i13988".into(),
                    family: Family::Terrain,
                    id: reference("oteryn:item.tibia.i13988")
                        .ok_or("spent desert water")?
                        .get()
                        - 1,
                    terrain: Some(terrain),
                });
            }
            bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
                &data.manifest,
                &data.sectors,
                &data.spawns,
                &data.npcs,
            )?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        }
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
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
        let map_revision = boot_pins.map_revision.clone();
        let checked = crate::map::boot::check(bytes, boot_pins).map_err(debug)?;
        let checked = if desert {
            checked
                .compose_epoch_admitted_layers(epoch, &[], &[])
                .map_err(debug)?
        } else {
            checked
        };
        let map = checked
            .boot(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                definitions,
            )
            .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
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
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.reset_epoch = epoch;
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        if lake {
            seed_day(&harness, deps.admitted.world_id, target_id, &map_revision).await?;
        }
        if target_id == 9582 {
            super::item_look_fixtures::seed_main_backpack(&harness, &[(rod, 1)]).await?;
            super::achievement_granters::seed_gathering(&harness).await?;
            return fish_corpse(
                &owner,
                &harness,
                deps.actor,
                fence,
                yield_item.ok_or("corpse payout")?,
            )
            .await;
        }
        let supplies = if item_target {
            (water, 1)
        } else {
            (bait_key, 3)
        };
        let mut entries = vec![(rod, 1), supplies];
        if setup == SculptureSetup::MissingBait {
            assert!(sewer);
            entries = vec![(rod, 1), (oteryn_gameplay_items::fishing::WORM, 3)];
        }
        match setup {
            SculptureSetup::FullBackpackNestedMaterial
            | SculptureSetup::FullBackpackNestedDropped
            | SculptureSetup::FullBackpackNestedTerrain => {
                entries.push((bag, 1));
                // Moving an instance target out of the main backpack frees a slot.
                entries.resize(
                    20 + usize::from(item_target),
                    ("oteryn:item.tibia.i3031", 1),
                );
            }
            SculptureSetup::ObtainBag => entries.extend([(bag, 1), (bag, 1)]),
            SculptureSetup::FullBackpackQuiver | SculptureSetup::FullBackpackConfiguredQuiver => {
                entries.push(("oteryn:item.tibia.i35562", 1));
                entries.resize(20, ("oteryn:item.tibia.i3031", 1));
            }
            SculptureSetup::FullBackpack | SculptureSetup::FullBackpackDirectMaterial => {
                entries.resize(20, ("oteryn:item.tibia.i3031", 1))
            }
            SculptureSetup::Overweight => entries.resize(10, ("oteryn:item.tibia.i3578", 100)),
            SculptureSetup::ConfiguredObtain => entries.extend([(bag, 1), (bag, 1)]),
            SculptureSetup::NestedMaterial | SculptureSetup::NestedTool => entries.push((bag, 1)),
            _ => {}
        }
        let source_handle = if (fallback && !carried)
            || matches!(
                setup,
                SculptureSetup::FullBackpackNestedTerrain
                    | SculptureSetup::FullBackpackDirectMaterial
                    | SculptureSetup::ObtainBag
            ) {
            u64::try_from(entries.len())? + 1
        } else {
            3
        };
        let target_handle = if setup == SculptureSetup::FullBackpackDirectMaterial {
            source_handle - 1
        } else {
            2
        };
        super::item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
        if nested {
            let item = if setup == SculptureSetup::NestedTool {
                71
            } else {
                72
            };
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1,placed_transaction_id FROM moved")
                .bind(id(item).as_slice()).bind(id(73).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        if full_nested && !dropped {
            let occupied: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(occupied, 20);
        }
        super::achievement_granters::seed_gathering(&harness).await?;
        let sculpture = match target_id {
            10426 => Some(("marblelous", "marble_madness", 5, yield_item == Some(10429))),
            7441 | 7442 | 7444 | 7445 => {
                Some(("ice_sculptor", "cold_as_ice", 10, after == Some(7446)))
            }
            _ => None,
        };
        if let Some((_, counted, total, _)) = sculpture {
            super::achievement_granters::seed_progress(
                &harness,
                &format!("oteryn:achievement/{counted}"),
                total - 1,
            )
            .await?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft offer selectable")?;
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation.clone()),
                Some(harness.root.clone()),
            );
        if matches!(
            setup,
            SculptureSetup::ObtainBag
                | SculptureSetup::ConfiguredObtain
                | SculptureSetup::FullBackpackConfiguredQuiver
        ) {
            use oteryn_protocol_oteryn::quick_loot::{
                QuickLootAction, QuickLootCategory, QuickLootRecipient, QuickLootRequest,
                encode_quick_loot_request,
            };
            harness
                .root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18, 98, 607],
            )
            .ok_or("craft and Obtain offers selectable")?;
            let request = |action, recipient, category| QuickLootRequest {
                action,
                corpse: None,
                category,
                recipient: Some(QuickLootRecipient::Container),
                recipient_id: Some(id(recipient)),
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            };
            let mut requests = vec![request(
                QuickLootAction::AssignObtain,
                73,
                (setup == SculptureSetup::ConfiguredObtain)
                    .then_some(QuickLootCategory::Decoration),
            )];
            if setup != SculptureSetup::FullBackpackConfiguredQuiver {
                requests.push(request(QuickLootAction::AssignLoot, 74, None));
            }
            let commands = requests
                .iter()
                .map(|request| {
                    Ok((
                        request.action.command_type(),
                        encode_quick_loot_request(request).map_err(debug)?,
                    ))
                })
                .collect::<TestResult<Vec<_>>>()?;
            let (replies, _) = super::parameter_spell_fixtures::exchange(
                &owner,
                &mut admitted,
                &commands,
                false,
                false,
            )
            .await?;
            assert_eq!(replies.len(), commands.len());
            for ((kind, _), (status, _)) in commands.iter().zip(&replies) {
                assert_eq!(
                    *status,
                    crate::foundation::CommandStatus::Accepted,
                    "quick-loot command {kind}"
                );
            }
        }
        let mut placement = map.base().digest().to_vec();
        let target_pos = crate::map::overlay::TilePos {
            x: start.x + 1,
            y: start.y,
            floor: start.floor,
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(target_pos, u8::from(!desert_terrain))
                .ok_or("target placement")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        // The wire helper resolves the current rod handle from the inventory snapshot.
        if dropped {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            let ground = crate::durability::map_item_mint_audit::map_item_spatial_position(
                target_pos.x,
                target_pos.y,
                target_pos.floor,
            );
            sqlx::query("WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,$3::text::numeric,$4,convert_to('OTERYN_ITEM_LOOP_DROP/v1:fixture','UTF8'),$5,$6,$7,1 FROM moved")
                .bind(id(72).as_slice()).bind(id(43).as_slice()).bind(fence.scope_ownership_generation.get().to_string())
                .bind(ground).bind(crate::map::overlay::map_revision(map.base()))
                .bind(format!("sha256:{}", native.source_digest().iter().map(|b| format!("{b:02x}")).collect::<String>()))
                .bind(pin.frame_binding().digest().as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            let ground =
                crate::gameplay_transport::loop_move::loop_ground(&owner, map.base(), Some(index))
                    .await
                    .ok_or("ground projection")?;
            assert!(ground.ground_entry(&id(72)).is_some());
            if full_nested {
                let occupied: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(occupied, 20);
            }
        }
        let observer = if setup == SculptureSetup::DroppedIceLostAck {
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
            let session = super::boss_rewards_fixtures::privacy::admit_gameplay_peer(
                &harness,
                &evidence.evidence,
                1,
            )
            .await?;
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            )
            .current_session_at(session)
            .await?
            .0;
            let peer_fence =
                crate::gameplay_transport::item_fence_of(current).ok_or("observer fence")?;
            let mut runtime = owner.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let peer = runtime.commit_fresh_session(reservation).map_err(debug)?;
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            runtime
                .initialize_pinned_test_position(peer, at)
                .map_err(debug)?;
            Some((peer, peer_fence))
        } else {
            None
        };
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(3).ok_or("source")?),
            use_with: None,
            use_with_map_item: Some(if item_target {
                MapUseTarget::Item(std::num::NonZeroU64::new(2).ok_or("target handle")?)
            } else {
                MapUseTarget::Object(target.clone())
            }),
            use_with_position: None,
        };
        if setup == SculptureSetup::MissingBait {
            use crate::foundation::CommandStatus;
            use crate::gameplay_transport::item_craft::FISHING_CREDIT_ATTEMPTS;
            use oteryn_protocol_oteryn::refusal_detail::{
                RefusalDetail, split_command_refusal_detail,
            };
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18, 66, 744],
            )
            .ok_or("fishing refusal selection")?;
            let (status, bytes, _) = FISHING_CREDIT_ATTEMPTS
                .scope(std::cell::Cell::new(0), async {
                    let reply = fishing_wire_reply(
                        &owner,
                        &mut admitted,
                        &intent,
                        reference(rod).ok_or("rod")?,
                    )
                    .await?;
                    assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 0);
                    Ok::<_, Box<dyn std::error::Error>>(reply)
                })
                .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                split_command_refusal_detail(&bytes).map_err(debug)?.1,
                Some(RefusalDetail::FishingMissingBait)
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?,
                0
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if setup == SculptureSetup::OfferedBait {
            use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
            use crate::gameplay_transport::item_craft::FISHING_CREDIT_ATTEMPTS;

            let binding = owner.runtime.lock().await.binding();
            owner.states.player_trades.seed_offered_for_test(
                binding, admitted.game_session_id,
                crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?, id(72),
            ).ok_or("offered bait fixture")?;
            let command = UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: admitted.continuity.next_command_id,
                item_fence: Some(fence),
            };
            let result = FISHING_CREDIT_ATTEMPTS.scope(std::cell::Cell::new(0), async {
                let result = owner.use_craft(
                    deps.actor, command, intent, Some(ItemKey::Instance(id(71))), None,
                ).await;
                assert_eq!(FISHING_CREDIT_ATTEMPTS.with(std::cell::Cell::get), 0);
                result
            }).await.ok_or("offered bait disposition")?;
            assert_eq!(result.disposition, UseDisposition::Rejected);
            let bait: i64 = sqlx::query_scalar(
                "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
            ).bind(bait_key).fetch_one(&harness.pool).await?;
            assert_eq!(bait, 3);
            let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records")
                .fetch_one(&harness.pool).await?;
            assert_eq!(receipts, 0);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        // A pickup may already be prepared when the tool changes/removes the map item.
        let mut stale_pickup = if target_id == 7441 && !item_target {
            let definition = crate::gameplay_transport::item_look::typed_definition(
                index,
                reference(water).ok_or("ice")?,
            )
            .ok_or("ice definition")?;
            let request = crate::durability::map_item_mint::MapItemMintRequest {
                flat_crate: None,
                key_number: None,
                command: crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(999).map_err(debug)?,
                ),
                base_bundle_digest: map.base().digest(),
                placement_key: crate::map::view::placement_key(
                    target_pos,
                    u8::from(!desert_terrain),
                )
                .ok_or("placement")?,
                reset_epoch: 0,
                item: crate::gameplay_transport::item_ref_admission::generation_item_facts(
                    native,
                    &definition,
                )
                .map_err(debug)?,
                quantity: 1,
                content_revision: format!(
                    "sha256:{}",
                    native
                        .source_digest()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                ),
                ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION
                    .into(),
                sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            };
            Some(
                owner
                    .root
                    .freeze_map_item_mint(owner.character, owner.holder, fence, request)
                    .await
                    .map_err(debug)?,
            )
        } else {
            None
        };
        eprintln!(
            "FIXM09_PG_START tool={tool} target={target_id} after={after:?} yield={yield_item:?}"
        );
        let started = std::time::Instant::now();
        let session = admitted.game_session_id;
        let command_id = admitted.continuity.next_command_id;
        // Resume after a valid prior handle history. The next inventory snapshot issues the
        // carried tool at the third handle, as in the existing fishing fixture. The carried
        // sculpture material is issued the second handle, ahead of the tool.
        let counter = (admitted.continuity.item_view.handle_counter..)
            .take(100_000)
            .find(|counter| {
                if deposit {
                    return true;
                }
                let mut candidate = intent.clone();
                candidate.target = UseTarget::Item(
                    std::num::NonZeroU64::new(counter + source_handle)
                        .unwrap_or(std::num::NonZeroU64::MAX),
                );
                if item_target {
                    candidate.use_with_map_item =
                        std::num::NonZeroU64::new(counter + target_handle).map(MapUseTarget::Item);
                }
                let Ok(actual) = encode_item_use_intent(&candidate) else {
                    return false;
                };
                use sha2::{Digest, Sha256};
                let digest = Sha256::new()
                    .chain_update(b"oteryn.fishing.catch.v1")
                    .chain_update(session.as_bytes())
                    .chain_update(command_id.to_be_bytes())
                    .chain_update(&actual)
                    .finalize();
                let mut occurrence = [0; 16];
                occurrence.copy_from_slice(&digest[..16]);
                let draw = oteryn_simulation_determinism::deterministic_decision_u64(
                    &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                        native.source_digest(),
                    ),
                    oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(occurrence),
                    "fishing.catch",
                    0,
                )
                .ok();
                let catch_roll = draw
                    .map(|draw| {
                        u32::try_from(crate::spell::uniform_draw(draw, 1, 100_000)).unwrap_or(0)
                    })
                    .unwrap_or(0);
                let roll = crate::gameplay_transport::item_craft::gathering_roll(
                    native.source_digest(),
                    session,
                    command_id,
                    &actual,
                )
                .unwrap_or(0);
                if setup == SculptureSetup::SewerShock {
                    return catch_roll > 50_000 && (1..=10_000).contains(&roll);
                }
                // Exercise the wire at a donor-qualified roll outside the old Crystal tiers.
                match (target_id, after, yield_item) {
                    (7442 | 7444 | 7445, Some(_), None) => {
                        return (10_000..=20_000).contains(&roll);
                    }
                    (10426, None, Some(10429)) => return (1_000..=10_000).contains(&roll),
                    (10426, None, Some(10428)) => return (10_001..=26_764).contains(&roll),
                    _ => {}
                }
                if setup == SculptureSetup::AuthoredDesert {
                    let attempt = oteryn_gameplay_items::fishing::authored_desert_catch(
                        tool, target_id, 10, catch_roll, roll,
                    );
                    if !committed {
                        return oteryn_gameplay_items::fishing::catches(10, catch_roll)
                            && roll > 96_000
                            && attempt.is_none();
                    }
                    return attempt.is_some_and(|p| p.after == after && p.yield_item == yield_item);
                }
                use oteryn_gameplay_items::fishing::{self, WaterFishing};
                if baitless_dirty_loot {
                    return crate::gameplay_transport::item_craft::dirty_loot_roll(
                        native.source_digest(),
                        session,
                        command_id,
                        &actual,
                    )
                    .and_then(|roll| WaterFishing::DirtyLoot.catch(target_id, roll))
                    .is_some_and(|attempt| {
                        attempt.after == after
                            && attempt.yield_item == yield_item
                            && !attempt.consumes_bait
                    });
                }
                let attempt = if !sewer
                    && WaterFishing::classify(tool, target_id, false, false)
                        == Some(WaterFishing::MechanicalWater)
                {
                    fishing::catches(10, catch_roll)
                        .then(|| WaterFishing::MechanicalWater.catch(target_id, roll))
                        .flatten()
                } else {
                    fishing::gathering_attempt(tool, target_id, 10, catch_roll, roll)
                };
                if !committed {
                    attempt.is_none()
                } else {
                    attempt.is_some_and(|p| p.after == after && p.yield_item == yield_item)
                }
            })
            .ok_or("deterministic handle history exists")?;
        let mut intent = intent;
        if item_target {
            intent.use_with_map_item =
                std::num::NonZeroU64::new(counter + target_handle).map(MapUseTarget::Item);
        }
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        admitted.continuity.item_view.handle_counter = counter;
        if setup == SculptureSetup::RiverRetired {
            river_reset(&harness, deps.admitted.world_id, epoch + 1).await?;
            assert!(
                owner
                    .root
                    .world_changes(deps.admitted.world_id, epoch)
                    .await?
                    .is_none()
            );
        }
        let before_shock = if setup == SculptureSetup::SewerShock {
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            Some(
                states
                    .get(&runtime, deps.actor, session)
                    .ok_or("before shock")?
                    .vitals()
                    .health,
            )
        } else {
            None
        };
        let (next, result, actual) = if nested || dropped || setup == SculptureSetup::Offered {
            use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
            if setup == SculptureSetup::Offered {
                let binding = owner.runtime.lock().await.binding();
                owner
                    .states
                    .player_trades
                    .seed_offered_for_test(
                        binding,
                        session,
                        crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?,
                        id(72),
                    )
                    .ok_or("offered trade fixture")?;
            }
            intent.target = UseTarget::Item(
                std::num::NonZeroU64::new(counter + source_handle).ok_or("source handle")?,
            );
            let actual = encode_item_use_intent(&intent).map_err(debug)?;
            let craft = owner.use_craft(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                },
                intent.clone(),
                Some(ItemKey::Instance(id(71))),
                Some(ItemKey::Instance(id(72))),
            );
            let result = if let Some((peer, peer_fence)) = observer {
                use crate::gameplay_transport::container_view::ContainerObservation;
                let field = ItemKey::BrowseField {
                    x: i32::from(target_pos.x),
                    y: i32::from(target_pos.y),
                    floor: -i16::from(target_pos.floor),
                };
                let first = owner.observe_container(peer, Some(peer_fence), field).await;
                let Some(ContainerObservation::BrowseField { entries, .. }) = first else {
                    return Err("second session could not browse dropped ice".into());
                };
                assert!(
                    entries
                        .iter()
                        .any(|entry| entry.key == ItemKey::Instance(id(72)))
                );
                assert!(
                    crate::durability::item_craft::lose_item_craft_ack(craft)
                        .await
                        .is_none()
                );
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                        .fetch_one(&harness.pool)
                        .await?,
                    1,
                    "only the acknowledgement was lost",
                );
                owner.root.await_ready().await.map_err(debug)?;
                let observed = owner.observe_container(peer, Some(peer_fence), field).await;
                let Some(ContainerObservation::BrowseField { entries, .. }) = observed else {
                    return Err("second session could not browse after lost acknowledgement".into());
                };
                assert!(
                    !entries
                        .iter()
                        .any(|entry| entry.key == ItemKey::Instance(id(72)))
                );
                assert!(entries.iter().any(|entry| entry.appearance_id == 7442));
                let (_, replay, _) = exchange(&owner, admitted, command_id, &actual, None).await?;
                assert_eq!(replay, UseDisposition::Committed);
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            } else {
                craft.await
            }
            .ok_or("sculpture dispatch returned no outcome");
            if setup == SculptureSetup::Offered {
                assert_eq!(result?.disposition, UseDisposition::Rejected);
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                        .fetch_one(&harness.pool)
                        .await?,
                    0
                );
                assert!(!owner.states.player_trades.open(session));
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            (admitted, result?.disposition, actual)
        } else if carried {
            super::item_craft_fixtures::exchange_carried(
                &owner,
                admitted,
                command_id,
                &payload,
                reference(rod),
                reference(water),
            )
            .await?
        } else {
            exchange(&owner, admitted, command_id, &payload, reference(rod)).await?
        };
        if let Some(health) = before_shock {
            use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let player = states
                .get(&runtime, deps.actor, session)
                .ok_or("after shock")?;
            assert_eq!(player.vitals().health, health - 35);
            let now = owner.owner_now().get();
            assert!(matches!(
                player.owned_conditions().displayed_temporary_appearance_at(now),
                Some(TemporaryDisplayedAppearance::Outfit(selection))
                    if selection.outfit_key == "oteryn:outfit.source.canary.look33"
            ));
            assert!(
                player
                    .owned_conditions()
                    .displayed_temporary_appearance_at(now + 4_000_000)
                    .is_none()
            );
        }
        if deposit {
            assert_eq!(result, UseDisposition::Committed);
            assert_deposit(&harness).await?;
            let (_, replay, _) = exchange(&owner, next, command_id, &actual, None).await?;
            assert_eq!(replay, UseDisposition::Committed);
            assert_deposit(&harness).await?;
            assert_next_save(&harness, deps.admitted.world_id).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let actual_intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
            &[4, 6, 11, 15, 18],
            &actual,
        )
        .map_err(debug)?;
        assert_eq!(
            actual_intent.target,
            UseTarget::Item(
                std::num::NonZeroU64::new(counter + source_handle).ok_or("issued source handle")?
            )
        );
        if carried {
            assert_eq!(actual_intent.use_with_map_item, intent.use_with_map_item);
        }
        assert_eq!(
            result,
            if committed {
                UseDisposition::Committed
            } else {
                UseDisposition::NothingToUse
            }
        );
        let state: Option<i64> =
            sqlx::query_scalar("SELECT state_item_id FROM game_terrain_tool_transforms")
                .fetch_optional(&harness.pool)
                .await?;
        assert_eq!(
            state,
            (committed && !item_target).then(|| after.map_or(0, i64::from))
        );
        let map = owner.bundle_map().ok_or("bundle map")?;
        let tile = crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), target_pos)
            .map_err(debug)?
            .ok_or("target tile")?;
        if let Some(appearance) = if item_target { Some(target_id) } else { after } {
            assert!(
                tile.entries
                    .iter()
                    .any(|e| e.facts.appearance_id == appearance)
            );
        } else {
            assert!(!tile.entries.iter().any(|e| {
                e.source.key()
                    == crate::map::view::MapEntryKey::Base(
                        crate::map::view::placement_key(target_pos, u8::from(!desert_terrain))
                            .unwrap_or(0),
                    )
            }));
        }
        let live_yield: Option<i64> = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
            .bind(format!("oteryn:item.tibia.i{}", yield_item.unwrap_or(5878))).fetch_one(&harness.pool).await?;
        assert_eq!(live_yield, yield_item.map(|_| 1));
        if baitless_dirty_loot || setup == SculptureSetup::AuthoredDesert {
            let outputs: i64 = sqlx::query_scalar(
                "SELECT coalesce(sum(jsonb_array_length(outputs)), 0)::bigint
                 FROM game_item_craft_records",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(outputs, i64::from(yield_item.is_some()));
        }
        if yield_item == Some(12557) {
            assert_catch(&harness, tool == 3483).await?;
        }
        if carried && let Some(next_stage) = after {
            let minted: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1",
            ).bind(format!("oteryn:item.tibia.i{next_stage}")).fetch_one(&harness.pool).await?;
            assert_eq!(
                minted, 0,
                "a carried position has no map tile for its next ice stage"
            );
        }
        if full_nested
            || matches!(
                setup,
                SculptureSetup::ObtainBag | SculptureSetup::ConfiguredObtain
            )
        {
            let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(remaining, 0);
            let nested_outputs: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
                 WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.definition_production_key=$2",
            )
            .bind(id(73).as_slice())
            .bind(format!("oteryn:item.tibia.i{}", yield_item.ok_or("nested figurine")?))
            .fetch_one(&harness.pool).await?;
            assert_eq!(nested_outputs, 1, "use the selected nested bag");
        }
        if carried && after.is_some() {
            let state: i16 = sqlx::query_scalar(
                "SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(72).as_slice())
            .fetch_one(&harness.pool).await?;
            assert_eq!(state, 2, "the carried ice stage is consumed");
        }
        if fallback {
            let ground_outputs: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 AND g.spatial_position=$2")
                .bind(format!("oteryn:item.tibia.i{}", yield_item.ok_or("fallback figurine")?))
                .bind(crate::durability::map_item_mint_audit::map_item_spatial_position(start.x, start.y, start.floor))
                .fetch_one(&harness.pool).await?;
            assert_eq!(ground_outputs, 1);
        }
        if let Some(10427..=10429) = yield_item {
            let text: Option<String> = sqlx::query_scalar("SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1")
                .bind(format!("oteryn:item.tibia.i{}", yield_item.unwrap_or_default())).fetch_optional(&harness.pool).await?;
            let sculptor: String = sqlx::query_scalar(
                "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert!(
                text.is_some_and(|text| text.contains(&sculptor)),
                "figurine has the sculptor's name"
            );
        }
        let tool_quantity: i64 = sqlx::query_scalar("SELECT sum(quantity)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1").bind(rod).fetch_one(&harness.pool).await?;
        assert_eq!(tool_quantity, 1);
        let bait: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
        )
        .bind(supplies.0)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(
            bait,
            if item_target {
                0
            } else if matches!(tool, 3483 | 9306) && committed && !baitless_dirty_loot {
                2
            } else {
                3
            }
        );
        let earned = match (tool, target_id, yield_item) {
            (5908, 5969, Some(5878)) => Some("oteryn:achievement/skin_deep"),
            (5942, 5995, Some(5906)) => Some("oteryn:achievement/ashes_to_dust"),
            (3483 | 9306, 7236, Some(7158 | 3580 | 7159)) => {
                Some("oteryn:achievement/exquisite_taste")
            }
            (3483 | 9306, 7236, Some(3578)) => Some("oteryn:achievement/here_fishy_fishy"),
            _ => None,
        };
        let achievement = super::achievement_granters::assert_gathering(&harness, earned).await?;
        if committed {
            let (_, replay, _) = exchange(&owner, next, command_id, &actual, None).await?;
            assert_eq!(replay, UseDisposition::Committed);
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?,
                1
            );
            owner.refresh_terrain_tools().await;
        }
        assert_eq!(
            achievement,
            super::achievement_granters::assert_gathering(&harness, earned).await?
        );
        if let Some((first, counted, total, granted)) = sculpture {
            let receipt: String =
                sqlx::query_scalar("SELECT event_id::text FROM game_item_craft_records")
                    .fetch_one(&harness.pool)
                    .await?;
            let first = format!("oteryn:achievement/{first}");
            let first_event: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT source_event_id FROM game_account_achievement_grant_requests WHERE achievement_key=$1 AND source_kind='oteryn:item-craft'",
            )
            .bind(&first)
            .fetch_optional(&harness.pool)
            .await?;
            assert_eq!(
                first_event.as_deref(),
                granted.then_some(receipt.as_bytes()),
                "{first}"
            );
            let facts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind(&first)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(facts, i64::from(granted), "{first}");
            let progress = super::achievement_granters::assert_progress(
                &harness,
                &format!("oteryn:achievement/{counted}"),
                total - i64::from(!granted),
                granted,
                "oteryn:item-craft",
            )
            .await?;
            assert_eq!(
                progress.as_ref().map(|(_, event, _)| event.as_slice()),
                granted.then_some(receipt.as_bytes())
            );
        }
        if let Some(candidate) = &mut stale_pickup {
            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("pickup lane")?;
            let outcome = owner
                .root
                .commit_map_item_mint(&permit, owner.character, owner.holder, fence, candidate)
                .await;
            assert!(
                matches!(
                    outcome,
                    Err(crate::durability::map_item_mint::MapItemMintError::Refused(
                        crate::durability::map_item_mint::MapItemMintRefusal::AlreadyTaken
                    ))
                ),
                "stale pickup: {outcome:?}"
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_map_item_mint_receipts")
                    .fetch_one(&harness.pool)
                    .await?,
                0
            );
            if after == Some(7442) {
                let mut request = candidate.request().clone();
                request.command = crate::foundation::CommandRef::new(
                    session,
                    crate::foundation::CommandId::new(1000).map_err(debug)?,
                );
                let definition = crate::gameplay_transport::item_look::typed_definition(
                    index,
                    reference("oteryn:item.tibia.i7442").ok_or("sculpture ref")?,
                )
                .ok_or("sculpture definition")?;
                request.item =
                    crate::gameplay_transport::item_ref_admission::generation_item_facts(
                        native,
                        &definition,
                    )
                    .map_err(debug)?;
                let mut fresh = owner
                    .root
                    .freeze_map_item_mint(owner.character, owner.holder, fence, request)
                    .await
                    .map_err(debug)?;
                assert!(matches!(
                    owner
                        .root
                        .commit_map_item_mint(
                            &permit,
                            owner.character,
                            owner.holder,
                            fence,
                            &mut fresh
                        )
                        .await
                        .map_err(debug)?,
                    crate::durability::map_item_mint::MapItemMintOutcome::Committed(_)
                ));
                let key: String = sqlx::query_scalar(
                    "SELECT definition_production_key FROM game_map_item_mint_receipts",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(key, "oteryn:item.tibia.i7442");
            }
        }
        if (sewer || desert) && committed {
            let schedule: (Vec<i64>, Vec<i64>) = sqlx::query_as(
                "SELECT decay_states,decay_delays FROM game_terrain_tool_transforms",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(schedule, (vec![i64::from(target_id)], vec![1_200_000]));
            // Receipt replay preserves the rod and consumes exactly one unit of bait.
            let bait: i64 = sqlx::query_scalar(
                "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
            )
            .bind(bait_key)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(bait, 2);
            sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=0")
                .execute(&harness.pool)
                .await?;
            owner.refresh_terrain_tools().await;
            let map = owner.bundle_map().ok_or("bundle map")?;
            let tile =
                crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), target_pos)
                    .map_err(debug)?
                    .ok_or("tile")?;
            assert!(
                tile.entries
                    .iter()
                    .any(|e| e.facts.appearance_id == target_id)
            );
        }
        if target_id == 7236 && committed {
            let schedule: (Vec<i64>, Vec<i64>) = sqlx::query_as(
                "SELECT decay_states,decay_delays FROM game_terrain_tool_transforms",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(schedule, (vec![7200], vec![900_000])); // Crystal items.xml:18879-18880.
            sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=0")
                .execute(&harness.pool)
                .await?;
            owner.refresh_terrain_tools().await;
            let map = owner.bundle_map().ok_or("bundle map")?;
            let tile =
                crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), target_pos)
                    .map_err(debug)?
                    .ok_or("tile")?;
            assert!(tile.entries.iter().any(|e| e.facts.appearance_id == 7200));
        }
        if matches!(setup, SculptureSetup::ShimmerCoolingDown | SculptureSetup::ShimmerCooldownExpired) {
            use crate::durability::item_craft::{GatheringCraft, ItemCraftRequest, gathering_roll};
            use crate::durability::terrain_tool::{TerrainMutation, TerrainScope};
            use crate::foundation::{CommandId, CommandRef};
            use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
            use oteryn_gameplay_items::fishing::WaterFishing;

            // Recover the same tile while retaining the Character's cooldown.
            sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=0")
                .execute(&harness.pool).await?;
            owner.refresh_terrain_tools().await;
            let (placement, map_revision, revision, state): (Vec<u8>, String, i64, i64) =
                sqlx::query_as("SELECT placement,map_revision,object_revision,state_item_id FROM game_terrain_tool_transforms")
                    .fetch_one(&harness.pool).await?;
            assert_eq!(state, i64::from(target_id));
            let expired = setup == SculptureSetup::ShimmerCooldownExpired;
            if expired {
                sqlx::query("UPDATE game_fishing_shimmer_cooldowns SET available_at=clock_timestamp()-interval '1 second'")
                    .execute(&harness.pool).await?;
            }
            let prior: String = sqlx::query_scalar("SELECT available_at::text FROM game_fishing_shimmer_cooldowns")
                .fetch_one(&harness.pool).await?;
            let (command, catch) = (command_id + 1..command_id + 10_001).find_map(|command| {
                let roll = gathering_roll(native.source_digest(), session, command, &actual)?;
                let catch = WaterFishing::Dirty.catch(target_id, roll)?;
                (catch.yield_item == Some(12557)).then_some((command, catch))
            }).ok_or("second rare catch roll")?;
            let request = ItemCraftRequest {
                command: CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                source: id(72),
                tool: Some(id(71)),
                ingredient: None,
                station: None,
                intent: actual,
                gathering: Some(GatheringCraft {
                    scope: TerrainScope { map_revision, content_generation: native.source_digest(), reset_epoch: i64::try_from(epoch)? },
                    mutation: TerrainMutation {
                        quest_catalogue: None,
                        tool: id(71),
                        tool_key: rod.into(),
                        tool_revision: "definition-r1".into(),
                        placement,
                        expected_revision: revision,
                        before: target_id.into(),
                        after: (target_id - 3).into(),
                        decay: WaterFishing::Dirty.decay(target_id),
                    },
                    attempt: catch,
                    fishing_credit: None,
                }),
                enchanting: None,
            };
            let permit = crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(
                fence.runtime_scope,
            ).await.map_err(debug)?;
            let weights = NativeItemWeights(native);
            let writer = || harness.root.craft_item(&permit, &authority, &harness.node, fence, request.clone(), native, &weights, false);
            assert_eq!(writer().await?, Some(UseDisposition::Committed));
            assert_eq!(writer().await?, Some(UseDisposition::Committed));
            let (output, receipts): (String, i64) = sqlx::query_as(
                "SELECT max(outputs->0->>'key'),count(*) FROM game_item_craft_records WHERE command_id=$1::text::numeric",
            ).bind(command.to_string()).fetch_one(&harness.pool).await?;
            assert_eq!(receipts, 1);
            assert_eq!(output, if expired { "oteryn:item.tibia.i12557" } else { "oteryn:item.tibia.i3111" });
            let unchanged: bool = sqlx::query_scalar(
                "SELECT available_at=$1::text::timestamptz FROM game_fishing_shimmer_cooldowns",
            ).bind(prior).fetch_one(&harness.pool).await?;
            assert_eq!(unchanged, !expired);
            let bait: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE definition_production_key=$1")
                .bind(bait_key).fetch_one(&harness.pool).await?;
            assert_eq!(bait, 1);
        }
        eprintln!(
            "FIXM09_PG_END tool={tool} target={target_id} duration={:?}",
            started.elapsed()
        );
        eprintln!(
            "POSTGRES_CASE_COMPLETED P11 gathering tool={tool} target={target_id} earned={earned:?}"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn twisted_waters_wire_debits_corpse_and_replays_one_contribution() -> TestResult {
    run_gathering(4178, LakeState::Clean.water(), None, None, true)
}

#[test]
fn twisted_waters_wire_spends_water_and_worm_and_records_shimmer_catch() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering(3483, water, Some(water - 3), Some(12557), true)
}

#[test]
fn mechanical_dirty_water_can_spend_worm_without_a_catch() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering_at(9306, water, Some(water - 3), None, true, false, SculptureSetup::Base)
}

#[test]
fn shimmer_cooldown_blocks_second_catch_inside_window() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering_at(9306, water, Some(water - 3), Some(12557), true, false, SculptureSetup::ShimmerCoolingDown)
}

#[test]
fn shimmer_cooldown_allows_catch_after_window() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering_at(9306, water, Some(water - 3), Some(12557), true, false, SculptureSetup::ShimmerCooldownExpired)
}

#[test]
fn twisted_waters_wire_miss_spends_water_and_worm() -> TestResult {
    let water = LakeState::Dirty.water();
    run_gathering(3483, water, Some(water - 3), None, true)
}

#[test]
fn twisted_waters_wire_spent_water_refuses_a_cast() -> TestResult {
    let spent = LakeState::Dirty.water() - 3;
    run_gathering(3483, spent, Some(spent), None, false)
}

async fn seed_day(
    h: &Harness,
    world: crate::foundation::WorldId,
    water: u16,
    map_revision: &str,
) -> TestResult {
    let mut day = crate::durability::world_event::changes::roll(world, 0, 0)?;
    day.world_counters = false;
    day.lake_state = if water == LakeState::Clean.water() {
        LakeState::Clean
    } else {
        LakeState::Dirty
    };
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        SELECT world_id,0,$2,$3,server_artifact_digest,client_artifact_digest,frame_binding_digest,
               'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06'
        FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid AND activation_sequence=1
        ON CONFLICT DO NOTHING")
        .bind(world.as_bytes().as_slice()).bind([1u8;32].as_slice()).bind(map_revision).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0) ON CONFLICT DO NOTHING")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_change_days(world_id,reset_epoch,decision) VALUES(encode($1,'hex')::uuid,0,$2)")
        .bind(world.as_bytes().as_slice()).bind(serde_json::to_value(day)?).execute(&h.pool).await?;
    if day.lake_state == LakeState::Clean {
        sqlx::query("INSERT INTO game_world_change_tallies VALUES(encode($1,'hex')::uuid,0,'corpses',$2::text::numeric)")
            .bind(world.as_bytes().as_slice()).bind((CORPSE_POLLUTION - 1).to_string()).execute(&h.pool).await?;
    }
    Ok(())
}

async fn assert_deposit(h: &Harness) -> TestResult {
    let (quantity, lifecycle): (i64, i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i4178'").fetch_one(&h.pool).await?;
    assert_eq!((quantity, lifecycle), (0, 2));
    let (count, tally): (i64, i64) = sqlx::query_as(
        "SELECT count(*),max(resulting_tally)::bigint FROM game_world_change_contributions WHERE resource='corpses'",
    ).fetch_one(&h.pool).await?;
    assert_eq!((count, u64::try_from(tally)?), (1, CORPSE_POLLUTION));
    let world = crate::foundation::WorldId::decode(&super::fixture::id(42))
        .map_err(super::fixture::debug)?;
    let day = h.root.world_changes(world, 0).await?.ok_or("current day")?;
    assert_eq!(day.lake_state, LakeState::Clean);
    Ok(())
}

async fn assert_catch(h: &Harness, legacy_receipt: bool) -> TestResult {
    let recorded: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_twisted_water_catches c JOIN game_item_craft_records r USING(transaction_id) WHERE c.character_id=r.character_id AND r.outputs->0->>'key'='oteryn:item.tibia.i12557')",
    ).fetch_one(&h.pool).await?;
    assert_eq!(recorded, legacy_receipt);
    let cooldown: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_fishing_shimmer_cooldowns c
         JOIN game_item_craft_records r USING(character_id)
         WHERE c.available_at > clock_timestamp() AND r.outputs->0->>'key'='oteryn:item.tibia.i12557')",
    ).fetch_one(&h.pool).await?;
    assert!(cooldown);
    let progress: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress WHERE achievement_key='oteryn:achievement/biodegradable'",
    ).fetch_one(&h.pool).await?;
    assert_eq!(progress, 1);
    Ok(())
}

async fn assert_next_save(h: &Harness, world: crate::foundation::WorldId) -> TestResult {
    for (epoch, expected) in [(1_i64, LakeState::Dirty), (2, LakeState::Clean)] {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) SELECT world_id,$2,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at+($2 * interval '1 day'),reset_month FROM game_world_reset_epochs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0")
            .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2 WHERE world_id=encode($1,'hex')::uuid")
            .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
        let day = h
            .root
            .world_changes(world, u64::try_from(epoch)?)
            .await?
            .ok_or("saved day")?;
        assert_eq!(day.lake_state, expected);
    }
    Ok(())
}

async fn river_reset(
    h: &Harness,
    world: crate::foundation::WorldId,
    first: u64,
) -> TestResult<u64> {
    use oteryn_gameplay_world_change::recipes::Selected;
    let epoch = (first..first + 1_000)
        .find(|epoch| {
            Selected::roll(world.as_bytes(), *epoch).is_ok_and(|selected| {
                selected
                    .active()
                    .any(|(definition, _)| definition.key == "river_runs_deep")
            })
        })
        .ok_or("flowing Zao river epoch")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'1970-01-01T09:00:00Z','1970-01')")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind([7_u8;32].as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&mut *tx).await?;
    crate::durability::world_event::changes::finalize_reset_for_test(&mut tx, world, epoch).await?;
    tx.commit().await?;
    Ok(epoch)
}

#[test]
fn daily_variant_river_fishing_spends_bait_and_replays_the_single_sandfish() -> TestResult {
    run_gathering_at(
        3483,
        13989,
        Some(13988),
        Some(oteryn_gameplay_items::fishing::SANDFISH),
        true,
        false,
        SculptureSetup::RiverTerrain,
    )
}
#[test]
fn daily_variant_river_fishing_spends_bait_without_a_sandfish() -> TestResult {
    run_gathering_at(
        3483,
        13989,
        Some(13988),
        None,
        true,
        false,
        SculptureSetup::Base,
    )
}
#[test]
fn daily_variant_river_fishing_refuses_a_mechanical_cast_after_reset() -> TestResult {
    run_gathering_at(
        9306,
        13989,
        None,
        None,
        false,
        false,
        SculptureSetup::RiverRetired,
    )
}
#[test]
fn daily_variant_river_fishing_refuses_a_cast_on_spent_projected_water() -> TestResult {
    run_gathering_at(3483, 13988, None, None, false, false, SculptureSetup::Base)
}
async fn fish_corpse(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    expected_yield: u16,
) -> TestResult {
    use crate::durability::item_mint::{
        CORPSE_MATERIALIZATION_PURPOSE_KEY, GroundPlacement, ItemMintCause, ItemMintOutcome,
        ItemMintRequest, TypedDefinitionRef,
    };
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_view::ItemKey;
    use std::num::NonZeroU64;

    super::maintain_ready(owner.root).await?;
    let inventory = owner
        .root
        .read_item_use_inventory(owner.character, owner.holder, fence)
        .await?;
    let rod = inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .find(|entry| entry.item.definition.production_key == "oteryn:item.tibia.i3483")
        .ok_or("carried rod")?
        .item
        .item_instance_id;
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i9582".into(),
        revision_ref: "definition-r1".into(),
    };
    let native = owner
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .ok_or("active loot table")?;
    let race = native
        .reward_table()
        .row("oteryn:creature.water_elemental")
        .map_err(debug)?
        .race
        .clone()
        .ok_or("water elemental race")?;
    let cause = ItemMintCause::for_test(
        owner.world_id,
        owner.channel_id,
        fence.scope_ownership_generation,
        819,
        1,
        definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
        0,
    )
    .with_corpse_race(race)
    .map_err(debug)?;
    let (map_digest, content_digest, frame_digest) = {
        let runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin();
        (
            pin.map_revision_digest(),
            pin.server_artifact_digest(),
            pin.frame_binding_digest(),
        )
    };
    let mut candidate = owner
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause,
                item: definition,
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7),
                    corpse_ref: vec![5; 16],
                    map_revision: crate::durability::map_item_mint_audit::map_revision_of(
                        &map_digest,
                    ),
                    content_revision: crate::durability::map_item_mint_audit::map_revision_of(
                        &content_digest,
                    ),
                    native_room_placement_context: frame_digest.to_vec(),
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await?;
    let permit = candidate.fresh_death_lane_permit().await;
    let ItemMintOutcome::Committed(minted) = owner
        .root
        .commit_corpse_mint(
            &permit,
            owner.character,
            &harness.node,
            &mut candidate,
            id(41),
        )
        .await?
    else {
        return Err("water elemental corpse was not minted".into());
    };
    drop(permit);
    let corpse = minted.item_instance_id;
    let intent = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            NonZeroU64::new(2).ok_or("target handle")?,
        )),
        use_with_position: None,
    };
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    use sha2::{Digest, Sha256};
    let command_id = (940_u64..4_000)
        .find(|candidate| {
            let digest = Sha256::new()
                .chain_update(fence.game_session_id.as_bytes())
                .chain_update(candidate.to_be_bytes())
                .chain_update(corpse)
                .finalize();
            let mut occurrence = [0; 16];
            occurrence.copy_from_slice(&digest[..16]);
            // Last of the five ordinary trash outcomes: 90% / 5 of all draws.
            deterministic_decision_u64(
                &GameplayDecisionRoot::from_bytes(native.source_digest()),
                DecisionOccurrenceId::from_bytes(occurrence),
                "oteryn.corpse-fishing.v1",
                0,
            )
            .is_ok_and(|roll| roll % 6000 >= 4920)
        })
        .ok_or("deterministic trash-tier corpse draw")?;
    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let first = owner
        .use_cooking_conversion(
            actor,
            command,
            intent.clone(),
            Some(ItemKey::Instance(rod)),
            Some(ItemKey::Instance(corpse)),
        )
        .await
        .ok_or("corpse fishing disposition")?;
    assert_eq!(first.disposition, UseDisposition::Committed);
    let replay = owner
        .use_cooking_conversion(actor, command, intent, None, None)
        .await
        .ok_or("corpse fishing replay disposition")?;
    assert_eq!(replay.disposition, UseDisposition::Committed);
    let (key, revision): (String, String) = sqlx::query_as(
        "SELECT definition_production_key,state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(corpse.as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(key, "oteryn:item.tibia.i9583");
    assert_eq!(revision, "2");
    let reached: bool = sqlx::query_scalar(
        "SELECT game_ordinary_corpse_skinning_reached(item_instance_id,1,definition_production_key,
            definition_revision_ref,state_revision,last_transaction_id)
         FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(corpse.as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert!(
        reached,
        "spent remains must retain the original decay chain"
    );
    let craft_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records WHERE NOT consume_source")
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(craft_count, 1);
    let outputs: serde_json::Value = sqlx::query_scalar(
        "SELECT outputs FROM game_item_craft_records WHERE recipe='oteryn:fishing.corpse'",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(outputs.as_array().ok_or("corpse craft outputs")?.len(), 1);
    assert_eq!(
        outputs[0]["key"],
        format!("oteryn:item.tibia.i{expected_yield}")
    );
    Ok(())
}

#[test]
fn fishing_sources_owned_elemental_remains_are_spent_once_without_bait() -> TestResult {
    run_gathering_at(
        3483,
        9582,
        Some(9583),
        Some(3578),
        true,
        false,
        SculptureSetup::Base,
    )
}

#[test]
fn fishing_sources_mechanical_shallows_and_drain_replay_the_exact_spent_appearance() -> TestResult {
    for (target, spent) in [(629, 4809), (21312, 21314)] {
        run_gathering_at(
            9306,
            target,
            Some(spent),
            Some(9307),
            true,
            true,
            SculptureSetup::Base,
        )?;
    }
    Ok(())
}

#[test]
fn fishing_sources_dirty_loot_uses_the_weighted_table_without_bait() -> TestResult {
    run_gathering_at(
        3483,
        12560,
        Some(12560),
        Some(3578),
        true,
        false,
        SculptureSetup::Base,
    )
}

#[test]
fn fishing_sources_desert_water_yields_sandfish_on_the_four_percent_tier() -> TestResult {
    run_gathering_at(
        3483,
        13988,
        Some(13989),
        Some(13992),
        true,
        false,
        SculptureSetup::AuthoredDesert,
    )
}

#[test]
fn fishing_sources_spent_desert_water_cannot_yield_fish() -> TestResult {
    run_gathering_at(
        3483,
        13989,
        Some(13989),
        None,
        false,
        false,
        SculptureSetup::AuthoredDesert,
    )
}
