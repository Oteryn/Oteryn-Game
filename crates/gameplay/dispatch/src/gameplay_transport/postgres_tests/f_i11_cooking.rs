//! I11 cooking through admitted USE and PostgreSQL.
use super::item_craft_fixtures::{exchange, exchange_carried};

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};

use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[derive(Clone, Copy)]
enum Case {
    Mill,
    Cookies,
    Chocolate,
    Garlic,
    ChocolateMix,
    GarlicMix,
    WrongOrder,
    Foreign,
    Changed,
    ContentChanged,
    Locked,
    AcrossFloor,
    Fenced,
    LostReply,
}

#[test]
fn milling_wheat_mints_one_flour() -> TestResult {
    postgres_case(Case::Mill, "milling_wheat_mints_one_flour")
}

#[test]
fn baking_cookie_tray_returns_empty_tray_before_twelve_cookies() -> TestResult {
    postgres_case(
        Case::Cookies,
        "baking_cookie_tray_returns_empty_tray_before_twelve_cookies",
    )
}

#[test]
fn chocolate_dough_bakes_into_chocolate_cake() -> TestResult {
    postgres_case(Case::Chocolate, "chocolate_dough_bakes_into_chocolate_cake")
}

#[test]
fn garlic_dough_bakes_into_garlic_bread() -> TestResult {
    postgres_case(Case::Garlic, "garlic_dough_bakes_into_garlic_bread")
}

#[test]
fn cake_dough_and_chocolate_make_chocolate_dough() -> TestResult {
    postgres_case(
        Case::ChocolateMix,
        "cake_dough_and_chocolate_make_chocolate_dough",
    )
}

#[test]
fn holy_water_dough_and_garlic_make_garlic_dough() -> TestResult {
    postgres_case(
        Case::GarlicMix,
        "holy_water_dough_and_garlic_make_garlic_dough",
    )
}

#[test]
fn chocolate_on_cake_dough_refuses_reversed_ingredients() -> TestResult {
    postgres_case(
        Case::WrongOrder,
        "chocolate_on_cake_dough_refuses_reversed_ingredients",
    )
}

#[test]
fn oven_use_refuses_a_foreign_map_placement() -> TestResult {
    postgres_case(Case::Foreign, "oven_use_refuses_a_foreign_map_placement")
}

#[test]
fn oven_use_refuses_a_stale_station_revision() -> TestResult {
    postgres_case(Case::Changed, "oven_use_refuses_a_stale_station_revision")
}

#[test]
fn baking_under_superseded_content_preserves_dough() -> TestResult {
    postgres_case(
        Case::ContentChanged,
        "baking_under_superseded_content_preserves_dough",
    )
}

#[test]
fn mixing_refuses_trade_locked_chocolate() -> TestResult {
    postgres_case(Case::Locked, "mixing_refuses_trade_locked_chocolate")
}

#[test]
fn oven_on_another_floor_refuses_without_consuming_dough() -> TestResult {
    postgres_case(
        Case::AcrossFloor,
        "oven_on_another_floor_refuses_without_consuming_dough",
    )
}

#[test]
fn generation_change_while_craft_write_is_blocked_preserves_ingredients() -> TestResult {
    postgres_case(
        Case::Fenced,
        "generation_change_while_craft_write_is_blocked_preserves_ingredients",
    )
}

#[test]
fn lost_bake_reply_reconnect_replays_commit_and_credits_one_achievement() -> TestResult {
    postgres_case(
        Case::LostReply,
        "lost_bake_reply_reconnect_replays_commit_and_credits_one_achievement",
    )
}

fn postgres_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case, name).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "I11 scenario panicked")??;
    Ok(())
}

fn scenario(case: Case, name: &str) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_i11_cooking", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if matches!(case, Case::LostReply) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let bag = "oteryn:item.tibia.i2854";
        let station_key = if matches!(case, Case::Mill) {
            "oteryn:item.tibia.i1943"
        } else {
            "oteryn:item.tibia.i2535"
        };
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (
                station_key,
                reference(station_key).ok_or("station")?.get() - 1,
            ),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let bundle_room = super::rust_lottery_fixtures::bundle_action_room(
            pin.qualified_room(),
            &map,
            deps.admitted.world_id,
            &cells,
        )?;
        let action_room = &bundle_room;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            action_room.frame_binding().digest(),
            action_room.map_revision_digest(),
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
                    floor: if matches!(case, Case::AcrossFloor) {
                        8
                    } else {
                        7
                    },
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(action_room));
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        if recovery.is_some() {
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        if matches!(case, Case::ContentChanged) {
            let mut new_digest = pin.identity().server_artifact_digest();
            new_digest[0] ^= 1;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,1,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(new_digest.as_slice())
                .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
                .execute(&harness.pool).await?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft offer selectable")?;
        let mut placement = map.base().digest().to_vec();
        let station_pos = crate::map::overlay::TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(station_pos, 1)
                .ok_or("station placement")?
                .to_be_bytes(),
        );
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: 0,
            })),
            use_with_position: None,
        };

        // Crystal 201189f8, data-global/scripts/actions/other/baking.lua:24-31 (mixing),
        // :38-50 (baking), :58-61 (milling).
        // TibiaWiki "Baking Tray (Cookie)", revision 1008370, specifies twelve cookies
        // and the reusable tray. The craft receipt records the replacement tray before the minted cookies.
        let (source, target, expected, disposition): (u32, Option<u32>, &[(u32, u32)], _) =
            match case {
                Case::Mill => (3605, None, &[(3603, 1)], UseDisposition::Committed),
                Case::Cookies => (
                    8020,
                    None,
                    &[(3464, 1), (3598, 12)],
                    UseDisposition::Committed,
                ),
                Case::Chocolate => (8018, None, &[(8019, 1)], UseDisposition::Committed),
                Case::Garlic => (8196, None, &[(8194, 1)], UseDisposition::Committed),
                Case::ChocolateMix => (6276, Some(6574), &[(8018, 1)], UseDisposition::Committed),
                Case::GarlicMix => (8195, Some(8197), &[(8196, 1)], UseDisposition::Committed),
                Case::WrongOrder => (6574, Some(6276), &[], UseDisposition::NothingToUse),
                Case::Foreign => (3604, None, &[], UseDisposition::StaleState),
                Case::Changed => (3604, None, &[], UseDisposition::StaleState),
                Case::Locked => (6276, Some(6574), &[], UseDisposition::Rejected),
                Case::Fenced | Case::ContentChanged => (3604, None, &[], UseDisposition::Rejected),
                Case::AcrossFloor => (3604, None, &[], UseDisposition::TooFar),
                Case::LostReply => (6276, None, &[(6277, 1)], UseDisposition::Committed),
            };
        let item_key = |id| format!("oteryn:item.tibia.i{id}");
        let source_key = item_key(source);
        let target_key = target.map(item_key);
        let mut entries = vec![(source_key.as_str(), 1)];
        if let Some(target_key) = &target_key {
            entries.push((target_key.as_str(), 1));
        }
        super::item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
        let mut intent = intent;
        if target.is_some() {
            intent.use_with_map_item = Some(MapUseTarget::Item(std::num::NonZeroU64::MIN));
        } else if let Some(MapUseTarget::Object(station)) = &mut intent.use_with_map_item {
            match case {
                Case::Foreign => station.placement[0] ^= 1,
                Case::Changed => station.expected_revision += 1,
                _ => {}
            }
        }
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let result = if matches!(case, Case::LostReply) {
            bake_and_resume(
                &harness,
                &owner,
                admitted,
                intent,
                reference(&source_key).ok_or("dough reference")?,
            )
            .await?
        } else if matches!(case, Case::Fenced) {
            use crate::durability::item_craft::ItemCraftRequest;
            use crate::foundation::{CommandId, CommandRef};
            use crate::gameplay_transport::{
                fixture_checkout, item_look::typed_definition,
                item_ref_admission::NativeItemWeights,
            };

            let permit = fixture_checkout(owner.try_spell_lane_permit().await)?;
            let weights = NativeItemWeights(native).for_admission(&owner);
            let station =
                typed_definition(index, reference(station_key).ok_or("station reference")?)
                    .ok_or("station definition")?;
            let request = ItemCraftRequest {
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(1).map_err(debug)?,
                ),
                source: id(71),
                tool: None,
                ingredient: None,
                station: Some(station),
                intent: payload,
                gathering: None,
                enchanting: None,
            };
            let mut blocker = harness.pool.begin().await?;
            let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker)
                .await?;
            // Block the durable craft transaction just before its fence check.
            sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN EXCLUSIVE MODE")
                .execute(&mut *blocker)
                .await?;
            let craft = harness.root.craft_item(
                &permit,
                &authority,
                &harness.node,
                fence,
                request,
                native,
                &weights,
                false,
            );
            let supersede = async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)) AND query LIKE 'LOCK TABLE%game_durability_reconnect_sessions%')",
                    ).bind(pid).fetch_one(&harness.pool).await?;
                    if blocked {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                let changed = sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid")
                    .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&mut *blocker).await?;
                assert_eq!(changed.rows_affected(), 1);
                blocker.commit().await
            };
            let (outcome, changed) = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                super::fixture::join_two(craft, supersede),
            )
            .await?;
            changed?;
            outcome?.ok_or("durable craft outcome")?
        } else if matches!(
            case,
            Case::Locked | Case::AcrossFloor | Case::ContentChanged
        ) {
            use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
            if matches!(case, Case::Locked) {
                let binding = owner.runtime.lock().await.binding();
                owner
                    .states
                    .player_trades
                    .seed_offered_for_test(
                        binding,
                        admitted.game_session_id,
                        crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?,
                        id(72),
                    )
                    .ok_or("trade offer")?;
            }
            owner
                .use_craft(
                    deps.actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 1,
                        item_fence: Some(fence),
                    },
                    intent,
                    Some(ItemKey::Instance(id(71))),
                    target.map(|_| ItemKey::Instance(id(72))),
                )
                .await
                .ok_or("craft outcome")?
                .disposition
        } else if let Some(target) = &target_key {
            exchange_carried(
                &owner,
                admitted,
                1,
                &payload,
                reference(&source_key),
                reference(target),
            )
            .await?
            .1
        } else {
            exchange(&owner, admitted, 1, &payload, reference(&source_key))
                .await?
                .1
        };
        assert_eq!(result, disposition, "{name}");
        let receipts: Vec<serde_json::Value> =
            sqlx::query_scalar("SELECT outputs FROM game_item_craft_records")
                .fetch_all(&harness.pool)
                .await?;
        if expected.is_empty() {
            assert!(receipts.is_empty());
        } else {
            let [receipt] = receipts.as_slice() else {
                return Err(format!("expected one receipt, found {}", receipts.len()).into());
            };
            let outputs = receipt.as_array().ok_or("receipt outputs")?;
            assert_eq!(outputs.len(), expected.len());
            for (output, (item, count)) in outputs.iter().zip(expected) {
                assert_eq!(output["key"], item_key(*item));
                assert_eq!(output["count"], *count);
                let (key, quantity): (String, i64) = sqlx::query_as(
                    "SELECT definition_production_key, quantity FROM game_item_instances WHERE item_instance_id=$1::text::uuid"
                ).bind(output["item"].as_str().ok_or("output instance")?)
                    .fetch_one(&harness.pool).await?;
                assert_eq!((key, quantity), (item_key(*item), i64::from(*count)));
            }
        }
        let remaining = i64::from(expected.is_empty());
        for instance in [id(71), id(72)].into_iter().take(entries.len()) {
            let quantity: i64 = sqlx::query_scalar(
                "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid"
            ).bind(instance.as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(quantity, remaining);
        }
        drop(owner);
        drop(recovery);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn bake_and_resume(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    mut intent: UseIntent,
    dough: std::num::NonZeroU32,
) -> TestResult<UseDisposition> {
    use crate::foundation::{CommandId, CommandRef, MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted,
    };
    use oteryn_protocol_oteryn::item_view::{
        STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
    };
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result};
    use tokio::io::AsyncWriteExt;

    let achievement = "oteryn:achievement/the_cake_s_the_truth";
    super::achievement_granters::seed_progress(harness, achievement, 27).await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let send = async {
        let mut source = None;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&raw)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                let (_, domains) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory(domain.payload).map_err(debug)?;
                        source = inventory
                            .entries
                            .iter()
                            .find(|item| item.item_definition_ref == dough)
                            .map(|item| item.handle)
                            .or(source);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        intent.target = UseTarget::Item(source.ok_or("admitted dough handle")?);
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 1,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let serve = crate::durability::item_craft::lose_item_craft_ack(serve_admitted(
        &mut server,
        admitted,
        owner,
        IDLE_LIVENESS,
    ));
    let (end, sent) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::fixture::join_two(serve, send),
    )
    .await?;
    let payload = sent?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost bake reply: {end:?}").into());
    };
    let command = CommandRef::new(lost.game_session_id, CommandId::new(1).map_err(debug)?);
    assert!(owner.states.command_ingress.pending_reconciliation(command));
    drop(server);
    loop {
        match super::item_look_fixtures::read_frame(&mut client).await {
            Ok(frame) => assert_ne!(
                decode_wire_envelope(&frame)?.message_type(),
                MessageType::CommandResult
            ),
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof) =>
            {
                break;
            }
            Err(error) => return Err(error),
        }
    }
    // Keep the counter below its cap so an erroneous second increment is observable.
    super::achievement_granters::assert_progress(
        harness,
        achievement,
        28,
        false,
        "oteryn:item-craft",
    )
    .await?;
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        command,
        COMMAND_TYPE_USE_INTENT,
        &payload,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(resumed.continuity.next_command_id, 2);
    assert!(!owner.states.command_ingress.pending_reconciliation(command));
    super::achievement_granters::assert_progress(
        harness,
        achievement,
        28,
        false,
        "oteryn:item-craft",
    )
    .await?;
    decode_use_result(&replay).map_err(debug)
}
