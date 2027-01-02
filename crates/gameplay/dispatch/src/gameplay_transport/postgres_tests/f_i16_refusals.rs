#[path = "f_i16_refusals/f_i16_grant_reconnect.rs"]
mod f_i16_grant_reconnect;
#[path = "f_i16_refusals/f_i16_trade_expiry.rs"]
mod f_i16_trade_expiry;

use std::{cell::Cell, sync::Arc, time::Duration};

use oteryn_protocol_oteryn::{
    self as protocol, ClientCommandValue, CommandStatus, MessageType,
    inspection::{self as wire, Reply, Request},
    world_spatial_entities::EntityRef,
};
use tokio::{
    io::{AsyncWriteExt, DuplexStream},
    sync::Notify,
};

use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id, run},
    item_look_fixtures::{read_frame, seed_character_backpack_id, seed_main_backpack},
    prepare_current_session, reset,
};
use crate::{
    durability::fresh_admission::FreshAdmissionStore,
    gameplay_transport::{
        ComposedFreshAdmission,
        capabilities::SelectedCapabilities,
        connection::{
            AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
            serve_admitted,
        },
        inspection::{PAUSE_ITEM_LOOKUP, PAUSE_PUBLICATION},
        item_fence_of,
        item_look::ITEM_LOOK_COMMANDS_PER_SECOND,
        item_ref_admission::{definition_ref, pinned_index},
        item_view::{InventoryItems, SessionItemView, inventory_from_backpack},
        tcp_tls::write_frame,
    },
};

#[test]
fn f_i16_malformed_inspection_is_rejected_with_no_details() -> TestResult {
    on_connection_thread(Case::Malformed)
}

#[test]
fn f_i16_exhausted_look_budget_refuses_inspection_with_no_details() -> TestResult {
    on_connection_thread(Case::Budget)
}

#[test]
fn f_i16_retired_item_handle_does_not_return_details() -> TestResult {
    on_connection_thread(Case::Stale)
}

#[test]
fn f_i16_loaded_backpack_and_counted_fish_have_exact_weights() -> TestResult {
    on_connection_thread(Case::Weights)
}

#[test]
fn f_i16_blocked_item_read_refuses_after_controller_generation_changes() -> TestResult {
    on_connection_thread(Case::ItemFence)
}

#[test]
fn f_i16_inspecting_visible_player_without_a_grant_refuses_private_details() -> TestResult {
    on_connection_thread(Case::PermissionDenied)
}

#[test]
fn f_i16_revocation_while_player_inspection_is_blocked_hides_equipment() -> TestResult {
    on_connection_thread(Case::RevokeInFlight)
}

#[test]
fn f_i16_player_inspection_orders_equipped_imbuements_and_loaded_backpack() -> TestResult {
    on_connection_thread(Case::Equipped)
}

#[test]
fn f_i16_expired_trade_offer_refuses_exact_instance_details() -> TestResult {
    on_connection_thread(Case::ExpiredTrade)
}

#[test]
fn f_i16_lost_grant_ack_reconnect_and_replay_do_not_regrant_after_revoke() -> TestResult {
    on_connection_thread(Case::GrantReplay)
}

#[derive(Clone, Copy)]
enum Case {
    Malformed,
    Budget,
    Stale,
    Weights,
    ItemFence,
    PermissionDenied,
    RevokeInFlight,
    Equipped,
    ExpiredTrade,
    GrantReplay,
}

fn on_connection_thread(case: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "inspection connection thread panicked")??;
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        reset();
        let harness =
            Harness::create_with_admission_seed(admin, "i16_refusals", true, false).await?;
        let recovery = if matches!(case, Case::GrantReplay) {
            use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
            let source = RecoverySource::start(&harness).await?;
            prepare_owned_session(&harness).await?;
            Some(source)
        } else {
            prepare_current_session(&harness).await?;
            None
        };
        let item_case = matches!(case, Case::Stale | Case::Weights | Case::ItemFence);
        let peer_case = matches!(
            case,
            Case::PermissionDenied
                | Case::RevokeInFlight
                | Case::Equipped
                | Case::ExpiredTrade
                | Case::GrantReplay
        );
        let peer_current = if peer_case {
            let now =
                sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                    .fetch_one(&harness.pool)
                    .await?;
            use crate::world_party_runtime_postgres_cases::{
                FreshPlayerOwners, committed_fresh_player_from_source_owned,
            };
            let (peer, _) = committed_fresh_player_from_source_owned(
                &FreshPlayerOwners {
                    root: harness.root.clone(),
                    node: harness.node.clone(),
                    recovery: &harness.recovery,
                },
                60,
                63,
                70,
                now,
                recovery.as_ref().map(|_| "platform-test"),
            )
            .await
            .map_err(|error| format!("peer admission fixture: {error}"))?;
            let character = *peer.commit().character_id().as_bytes();
            seed_character_backpack_id(
                &harness.pool,
                character,
                90,
                &[
                    ("oteryn:item.tibia.i3578", 3),
                    ("oteryn:item.tibia.i3264", 1),
                ],
            )
            .await?;
            seed_equipped_sword(&harness, character).await?;
            Some(peer)
        } else {
            None
        };
        if item_case || matches!(case, Case::ExpiredTrade | Case::GrantReplay) {
            seed_main_backpack(&harness, &[("oteryn:item.tibia.i3578", 3)]).await?;
        }
        {
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = super::fixture::fence(1)?.runtime_scope.world_id();
            let (controller, pin) =
                crate::content::native_gameplay::test_support::activated_with_loot_tables(
                    world, None,
                );
            let room = pin.qualified_room().clone();
            let frame_digest = pin.frame_binding().digest();
            let dependencies = Dependencies::with_content(
                pin.into_channel_pin(),
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut admitted = dependencies.admitted;
            let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
                .current_session_at(admitted.game_session_id)
                .await
                .map_err(|error| format!("initial inspection session read: {error}"))?;
            admitted.item_fence = item_fence_of(current);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            {
                let mut runtime = dependencies.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(dependencies.actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        dependencies.actor,
                        admitted.game_session_id,
                        current.current_character_lease(),
                    )
                    .map_err(debug)?;
            }
            let peer = if let Some(current) = peer_current {
                let session = current.current_game_session_id();
                let mut runtime = dependencies.runtime.lock().await;
                let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
                let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .bind_attacker_lease(actor, session, current.current_character_lease())
                    .map_err(debug)?;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                Some(AdmittedSession {
                    game_session_id: session,
                    runtime_actor: Some(actor),
                    item_fence: item_fence_of(current),
                    controller: Some(crate::gameplay_transport::connection::ControllerBinding {
                        account_id: id(63),
                        transport: current.current_transport().ok_or("peer transport")?,
                    }),
                    ..admitted
                })
            } else {
                None
            };
            let mut owner = dependencies.owner(&harness, &authority);
            if let Some(source) = &recovery {
                owner.evidence = &source.evidence;
                sqlx::query(
                    "INSERT INTO game_character_equipment_state(character_id,revision)
                    VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO NOTHING",
                )
                .bind(id(41).as_slice())
                .execute(&harness.pool)
                .await?;
            }
            if matches!(case, Case::ExpiredTrade) {
                owner.rooms = crate::gameplay_transport::SeamRooms::new(
                    Some(&dependencies.room),
                    Some(&dependencies.room),
                );
            }
            owner.active_generation = Some(controller.active().ok_or("active fixture generation")?);
            dependencies.initialize(&owner).await;
            let capabilities: &[u32] = if matches!(case, Case::ExpiredTrade) {
                &[4, 6, 21, 60, 132]
            } else {
                &[4, 6, 132]
            };
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
                    .ok_or("inspection capability")?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .command_selected(wire::COMMAND_TYPE_INSPECTION),
                "inspection must be routed for this fixture"
            );

            if let Some(mut peer) = peer {
                peer.continuity.selected_capabilities = admitted.continuity.selected_capabilities;
                dependencies
                    .initialize_player(
                        &owner,
                        peer.runtime_actor.ok_or("peer actor")?,
                        peer.game_session_id,
                    )
                    .await;
                sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4) ON CONFLICT DO NOTHING")
                    .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice()).execute(&harness.pool).await?;
                let active = owner
                    .active_generation
                    .ok_or("active generation")?
                    .identity();
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
                    .bind(active.server_artifact_digest().as_slice()).bind(active.client_artifact_digest().as_slice())
                    .bind(frame_digest.as_slice()).execute(&harness.pool).await?;
                inspect_player(&owner, admitted, peer, case).await?;
            } else if item_case {
                inspect_items(&harness, &owner, admitted, case).await?;
            } else {
                inspect_wire(&owner, admitted, case).await?;
            }
        }
        harness.cleanup().await?;
        let name = match case {
            Case::Malformed => "f_i16_malformed_inspection_is_rejected_with_no_details",
            Case::Budget => "f_i16_exhausted_look_budget_refuses_inspection_with_no_details",
            Case::Stale => "f_i16_retired_item_handle_does_not_return_details",
            Case::Weights => "f_i16_loaded_backpack_and_counted_fish_have_exact_weights",
            Case::ItemFence => {
                "f_i16_blocked_item_read_refuses_after_controller_generation_changes"
            }
            Case::PermissionDenied => {
                "f_i16_inspecting_visible_player_without_a_grant_refuses_private_details"
            }
            Case::RevokeInFlight => {
                "f_i16_revocation_while_player_inspection_is_blocked_hides_equipment"
            }
            Case::Equipped => {
                "f_i16_player_inspection_orders_equipped_imbuements_and_loaded_backpack"
            }
            Case::ExpiredTrade => "f_i16_expired_trade_offer_refuses_exact_instance_details",
            Case::GrantReplay => {
                "f_i16_lost_grant_ack_reconnect_and_replay_do_not_regrant_after_revoke"
            }
        };
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn inspect_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        let _ = server.shutdown().await;
        end
    };
    let drive = async {
        while protocol::decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type()
            != MessageType::SnapshotCommit
        {}
        let poll = wire::encode_request(Request::Permission {
            action: 6,
            target: None,
        })
        .map_err(debug)?;
        match case {
            Case::Malformed => {
                // A truncated length-delimited request cannot reach the owner.
                let (status, payload) =
                    command(&mut client, admitted, 1, &[0x0a, 0x02, 0xff]).await?;
                assert_eq!(status, CommandStatus::Rejected);
                assert!(payload.is_empty());
            }
            Case::Budget => {
                // The current-thread clock keeps all requests in the same window.
                tokio::time::pause();
                for index in 0..=ITEM_LOOK_COMMANDS_PER_SECOND {
                    let (status, payload) =
                        command(&mut client, admitted, u64::try_from(index)? + 1, &poll).await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    let expected = if index == ITEM_LOOK_COMMANDS_PER_SECOND {
                        5
                    } else {
                        8
                    };
                    assert_eq!(
                        wire::decode_reply(&payload).map_err(debug)?,
                        Reply::refused(expected)
                    );
                }
                tokio::time::resume();
            }
            _ => return Err("expected a wire refusal case".into()),
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serve, drive),
    )
    .await?;
    result
}

async fn inspect_items(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let index = pinned_index(&*owner.runtime.lock().await, owner.active_generation)
        .ok_or("pinned item index")?;
    let backpack = harness
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await?;
    let inventory = inventory_from_backpack(backpack.as_ref(), |item| definition_ref(index, item))
        .ok_or("inventory projection")?;
    let mut views = SessionItemView::resume(Default::default());
    let [inventory_domain, _] = views.snapshot(inventory, None).map_err(debug)?;
    let shown = protocol::item_view::decode_character_inventory(&inventory_domain.payload)
        .map_err(debug)?;
    let bag = shown.main_backpack.ok_or("backpack handle")?;
    let fish = shown.entries.first().ok_or("fish stack")?;
    let request = Request::Item(bag.handle);
    let loaded = owner
        .inspection_command(admitted, 1, request, Some(&views))
        .await;
    assert_eq!(loaded.status, 1, "{loaded:?}");
    assert_eq!(loaded.items.len(), 1);
    match case {
        Case::Stale => {
            views
                .snapshot(InventoryItems::default(), None)
                .map_err(debug)?;
            assert_eq!(views.resolve(bag.handle), None);
            assert_eq!(
                owner
                    .inspection_command(admitted, 2, request, Some(&views))
                    .await,
                Reply::refused(2),
            );
        }
        Case::Weights => {
            // https://tibia.fandom.com/wiki/Backpack lists 18.00 oz and capacity 20.
            // https://tibia.fandom.com/wiki/Fish lists 5.20 oz per fish.
            let stack = owner
                .inspection_command(admitted, 2, Request::Item(fish.handle), Some(&views))
                .await;
            assert_eq!(stack.status, 1, "{stack:?}");
            assert_eq!(stack.items.len(), 1);
            let labels = |item: &wire::InspectedItem, wanted: &[&str]| {
                item.attributes
                    .iter()
                    .filter(|(label, _)| wanted.contains(&label.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                loaded.items[0].definition_ref,
                bag.item_definition_ref.get()
            );
            assert_eq!(
                labels(&loaded.items[0], &["Capacity", "Total Weight"]),
                [
                    ("Capacity".into(), "20".into()),
                    ("Total Weight".into(), "33.60 oz".into()),
                ]
            );
            assert_eq!(
                stack.items[0].definition_ref,
                fish.item_definition_ref.get()
            );
            assert_eq!(stack.items[0].count, 3);
            assert_eq!(
                labels(&stack.items[0], &["Weight", "Total Weight"]),
                [("Weight".into(), "15.60 oz".into()),]
            );
        }
        Case::ItemFence => {
            let entered = Arc::new(Notify::new());
            let resume = Arc::new(Notify::new());
            let mut inspection = std::pin::pin!(PAUSE_ITEM_LOOKUP.scope(
                Cell::new(Some((true, (entered.clone(), resume.clone())))),
                owner.inspection_command(admitted, 2, request, Some(&views)),
            ));
            tokio::time::timeout(Duration::from_secs(5), async {
                tokio::select! {
                    _ = entered.notified() => {},
                    reply = &mut inspection => return Err(format!("inspection finished before second lookup: {reply:?}").into()),
                }
                // Advance the durable generation while the old controller still holds its view.
                super::set_receipt_replay_generation(
                    &harness.pool, fence, admitted.continuity.connection_generation + 1,
                ).await?;
                resume.notify_one();
                assert_eq!(inspection.await, Reply::refused(2));
                Ok::<_, Box<dyn std::error::Error>>(())
            }).await??;
        }
        _ => return Err("expected an item inspection case".into()),
    }
    Ok(())
}

async fn seed_equipped_sword(harness: &Harness, character: [u8; 16]) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let moved = sqlx::query("WITH item AS (
        DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid
        RETURNING character_id,world_id,item_instance_id,placed_transaction_id
    ) INSERT INTO game_character_equipment_slots(character_id,world_id,item_instance_id,placed_transaction_id,slot)
    SELECT character_id,world_id,item_instance_id,placed_transaction_id,$2 FROM item")
        .bind(id(92).as_slice())
        .bind(i16::from(protocol::item_view::durable_slot(protocol::item_view::EquipmentSlot::RightHand).ok_or("weapon slot")?))
        .execute(&mut *tx).await?;
    assert_eq!(moved.rows_affected(), 1);
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id,revision)
        VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO NOTHING",
    )
    .bind(character.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id)
        VALUES(encode($1,'hex')::uuid,0,0,'oteryn:imbuement.strike',$2,3,72000000,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(92).as_slice()).bind(oteryn_gameplay_items::imbuement::IMBUEMENT_CATALOGUE_REVISION)
        .bind(id(93).as_slice()).bind(id(94).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn inspect_player(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    peer: AdmittedSession,
    case: Case,
) -> TestResult {
    let (reader, subject) = {
        let runtime = owner.runtime.lock().await;
        let visible = runtime.visible_entities();
        let entity = |session: AdmittedSession| {
            visible
                .players
                .iter()
                .find(|player| Some(player.actor) == session.runtime_actor)
                .map(|player| EntityRef {
                    identity: player.actor.placement_identity(),
                    generation: player.generation,
                })
        };
        (
            entity(admitted).ok_or("reader entity")?,
            entity(peer).ok_or("subject entity")?,
        )
    };
    if matches!(case, Case::ExpiredTrade) {
        return f_i16_trade_expiry::inspect_expired_offer(owner, admitted, peer, subject).await;
    }
    if matches!(case, Case::GrantReplay) {
        return f_i16_grant_reconnect::grant_survives_reconnect_once(
            owner, admitted, peer, reader, subject,
        )
        .await;
    }
    let target = Request::Player(subject);
    if matches!(case, Case::PermissionDenied) {
        assert_eq!(
            owner.inspection_command(admitted, 1, target, None).await,
            Reply::refused(6)
        );
        assert_eq!(
            owner
                .inspection_described_player(admitted, 2, subject)
                .await,
            (Reply::refused(6), None)
        );
        return Ok(());
    }
    let permission = |action| Request::Permission {
        action,
        target: Some(reader),
    };
    assert_eq!(
        owner.inspection_command(peer, 1, permission(2), None).await,
        Reply::refused(8)
    );
    let granted = owner.inspection_command(admitted, 1, target, None).await;
    assert_eq!(granted.status, 1, "{granted:?}");
    assert_eq!(granted.items.len(), 2, "{granted:?}");
    if matches!(case, Case::Equipped) {
        // https://tibia.fandom.com/wiki/Sword lists the attack, defence, slots and weight.
        // https://tibia.fandom.com/wiki/Powerful_Strike lists the level and critical effect.
        // https://tibia.fandom.com/wiki/Backpack and https://tibia.fandom.com/wiki/Fish give 18 + 3 × 5.20 oz.
        let sword = &granted.items[0];
        let bag = &granted.items[1];
        assert_eq!(sword.slot, 4);
        assert_eq!(bag.slot, 10);
        let labels = [
            "Attack",
            "Defence",
            "Imbuement Slot 1",
            "Imbuement Slot 2",
            "Weight",
        ];
        let attributes: Vec<_> = sword
            .attributes
            .iter()
            .filter_map(|(label, value)| {
                labels
                    .contains(&label.as_str())
                    .then_some((label.as_str(), value.as_str()))
            })
            .collect();
        assert_eq!(
            attributes,
            [
                ("Attack", "14"),
                ("Defence", "12 +1"),
                (
                    "Imbuement Slot 1",
                    "Powerful Strike (+40% critical extra damage, +5% critical hit chance), lasts 20:00h while fighting."
                ),
                ("Imbuement Slot 2", "empty"),
                ("Weight", "35.00 oz"),
            ]
        );
        assert!(
            bag.attributes
                .contains(&("Total Weight".into(), "33.60 oz".into()))
        );
        return Ok(());
    }
    let entered = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let mut inspection = std::pin::pin!(PAUSE_PUBLICATION.scope(
        Cell::new(Some((entered.clone(), resume.clone()))),
        owner.inspection_described_player(admitted, 2, subject),
    ));
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::select! {
            _ = entered.notified() => {},
            reply = &mut inspection => return Err(format!("player inspection finished before publication barrier: {reply:?}").into()),
        }
        assert_eq!(owner.inspection_command(peer, 2, permission(3), None).await, Reply::refused(8));
        resume.notify_one();
        assert_eq!(inspection.await, (Reply::refused(6), None));
        Ok::<_, Box<dyn std::error::Error>>(())
    }).await??;
    Ok(())
}

async fn command(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    send_command(
        client,
        admitted,
        command_id,
        wire::COMMAND_TYPE_INSPECTION,
        payload,
    )
    .await
}

async fn send_command(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let frame = protocol::encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_type,
            command_id,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command_id);
            return Ok((reply.status, reply.payload.to_vec()));
        }
    }
}
