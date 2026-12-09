use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::foundation::{FoundationProtocolError, WorldId};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, OfferedCapability, SelectedCapabilities},
    connection::{ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted},
    tcp_tls,
};
use oteryn_protocol_oteryn::{
    self as wire, ClientCommandValue, CommandStatus, MessageType,
    hotkey_equip::{self, COMMAND_TYPE_HOTKEY_EQUIP, Request, TieredRequest},
    item_view::{self, ItemMoveOutcome},
};
use std::{sync::Arc, time::Duration};
use tokio::{io::AsyncWriteExt, sync::Notify};

const SWORD: &str = "oteryn:item.tibia.i3264";
const RING: &str = "oteryn:item.tibia.i6529";
const BAG: &str = "oteryn:item.tibia.i2854";
const GOLD: &str = "oteryn:item.tibia.i3031";

#[derive(Clone, Copy)]
enum Case {
    UnnegotiatedTier,
    MissingCopy,
    IncompatibleSlot,
    MissingView,
    MismatchedGeneration,
    SupersededWhileWaiting,
    CarriedOrder,
}

#[test]
fn hotkey_refuses_unnegotiated_tier_without_receipt() -> TestResult {
    run_case(
        Case::UnnegotiatedTier,
        "hotkey_refuses_unnegotiated_tier_without_receipt",
    )
}

#[test]
fn hotkey_refuses_missing_carried_copy_without_receipt() -> TestResult {
    run_case(
        Case::MissingCopy,
        "hotkey_refuses_missing_carried_copy_without_receipt",
    )
}

#[test]
fn hotkey_refuses_incompatible_slot_without_receipt() -> TestResult {
    run_case(
        Case::IncompatibleSlot,
        "hotkey_refuses_incompatible_slot_without_receipt",
    )
}

#[test]
fn hotkey_refuses_without_item_view_or_receipt() -> TestResult {
    run_case(
        Case::MissingView,
        "hotkey_refuses_without_item_view_or_receipt",
    )
}

#[test]
fn hotkey_refuses_mismatched_connection_generation_without_receipt() -> TestResult {
    run_case(
        Case::MismatchedGeneration,
        "hotkey_refuses_mismatched_connection_generation_without_receipt",
    )
}

#[test]
fn waiting_hotkey_cannot_equip_after_session_generation_advances() -> TestResult {
    run_case(
        Case::SupersededWhileWaiting,
        "waiting_hotkey_cannot_equip_after_session_generation_advances",
    )
}

#[test]
fn tiered_hotkey_selects_first_deep_copy_before_direct_and_pouch_copies() -> TestResult {
    run_case(
        Case::CarriedOrder,
        "tiered_hotkey_selects_first_deep_copy_before_direct_and_pouch_copies",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_i17a_refusals", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (controller, pin) =
            production_generation_with_pin(WorldId::decode(&id(42)).map_err(debug)?, "content-1")?;
        let generation = controller.active().ok_or("active content")?;
        let room = pin.qualified_room().clone();
        let frame_digest = pin.frame_binding().digest();
        let deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        admitted.runtime_actor = Some(deps.actor);
        admitted.item_fence = Some(
            current_fence(&owner, admitted.game_session_id)
                .await?
                .item_fence(),
        );
        admitted.first_entry = FirstEntryOutcome::Positioned;

        let offered_without_view = [
            OfferedCapability {
                id: 6,
                requires: &[],
            },
            OfferedCapability {
                id: hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
                requires: &[],
            },
        ];
        admitted.continuity.selected_capabilities = if matches!(case, Case::MissingView) {
            // Model inconsistent admitted capabilities to reach the defensive route check.
            // Normal negotiation requires the item-view capabilities for command 348.
            SelectedCapabilities::select(&offered_without_view, &[6, 179])
        } else if matches!(case, Case::CarriedOrder) {
            SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[4, 6, 12, 14, 179, 180, 485],
            )
        } else {
            SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[4, 6, 12, 14, 179, 180],
            )
        }
        .ok_or("selected capabilities")?;
        let selected = admitted.continuity.selected_capabilities;
        assert!(selected.command_selected(COMMAND_TYPE_HOTKEY_EQUIP));
        assert_eq!(
            selected.contains(hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1),
            matches!(case, Case::CarriedOrder)
        );
        assert_eq!(
            selected.domain_selected(item_view::STATE_DOMAIN_CHARACTER_INVENTORY),
            !matches!(case, Case::MissingView)
        );

        let (requested, carried) = match case {
            Case::MissingCopy => (SWORD, GOLD),
            Case::IncompatibleSlot => (GOLD, GOLD),
            Case::CarriedOrder => (RING, RING),
            _ => (SWORD, SWORD),
        };
        item_look_fixtures::seed_main_backpack(&h, &[(carried, 1)]).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame_digest.as_slice()).execute(&h.pool).await?;
        if matches!(case, Case::CarriedOrder) {
            seed_deep_copies(&h).await?;
        }
        let definition = generation
            .native_gameplay()
            .and_then(|native| native.item_index())
            .and_then(|index| index.definition_ref("Item", requested, "definition-r1"))
            .ok_or("requested definition")?;
        let request = Request { definition };
        let payload = if matches!(case, Case::UnnegotiatedTier | Case::CarriedOrder) {
            TieredRequest {
                request,
                upgrade_tier: Some(0),
            }
            .encode()
            .ok_or("tiered request")?
        } else {
            request.encode().to_vec()
        };
        let command_id = admitted.continuity.next_command_id;
        let stale = matches!(case, Case::MismatchedGeneration);
        let generation = admitted.continuity.connection_generation;
        let frame = wire::encode_client_command(
            if stale { generation + 1 } else { generation },
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_HOTKEY_EQUIP,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        tcp_tls::write_frame(&mut client, &frame).await?;
        client.shutdown().await?;
        let serve = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
        let end = if matches!(case, Case::SupersededWhileWaiting) {
            let ready = Arc::new(Notify::new());
            let resume = Arc::new(Notify::new());
            let supersede = async {
                ready.notified().await;
                let updated = sqlx::query(
                        "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid",
                    ).bind(admitted.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
                assert_eq!(updated.rows_affected(), 1);
                resume.notify_one();
                Ok::<_, sqlx::Error>(())
            };
            let serve = crate::gameplay_transport::equipment_move::BEFORE_EQUIPMENT_CUSTODY
                .scope((ready.clone(), resume.clone()), async { Ok(serve.await) });
            let (end, ()) = tokio::time::timeout(Duration::from_secs(30), async {
                tokio::try_join!(serve, supersede)
            })
            .await??;
            end
        } else {
            serve.await
        };
        if stale {
            assert!(
                matches!(
                    end,
                    ConnectionEnd::AdmittedThenClosed(
                        _,
                        FoundationProtocolError::StaleConnectionGeneration
                    )
                ),
                "{end:?}"
            );
        } else {
            assert!(
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                "{end:?}"
            );
        }
        drop(server);
        let expected = match case {
            Case::MismatchedGeneration => None,
            Case::MissingCopy => Some(ItemMoveOutcome::Stale),
            Case::IncompatibleSlot => Some(ItemMoveOutcome::SlotMismatch),
            Case::CarriedOrder => Some(ItemMoveOutcome::Moved),
            _ => Some(ItemMoveOutcome::Rejected),
        };
        let mut replies = Vec::new();
        while let Ok(frame) = item_look_fixtures::read_frame(&mut client).await {
            let envelope = wire::decode_wire_envelope(&frame).map_err(debug)?;
            if matches!(case, Case::CarriedOrder)
                && envelope.message_type() == MessageType::StateDelta
            {
                let d = wire::decode_state_delta(envelope.payload()).map_err(debug)?;
                if d.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                    eprintln!("I17A_RECORD {:?} {}", d.payload, definition.get());
                }
            }
            if matches!(case, Case::CarriedOrder)
                && envelope.message_type() == MessageType::SnapshotChunk
            {
                let (_, domains) =
                    wire::decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains.iter().filter(|d| matches!(d.domain_id, 9 | 14)) {
                    eprintln!("I17A_SNAPSHOT {} {:?}", domain.domain_id, domain.payload);
                }
            }
            if envelope.message_type() == MessageType::CommandResult {
                let reply = wire::decode_command_result(envelope.payload()).map_err(debug)?;
                if matches!(case, Case::CarriedOrder) {
                    eprintln!("I17A_REPLY {:?}", reply.payload);
                }
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, CommandStatus::Accepted);
                replies.push(hotkey_equip::decode_reply(reply.payload).map_err(debug)?);
            }
        }
        assert_eq!(replies, expected.as_slice());
        let state: (i64, i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_character_equipment_receipts),
                        (SELECT count(*) FROM game_item_loop_move_receipts),
                        (SELECT count(*) FROM game_character_equipment_slots),
                        (SELECT count(*) FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
                         WHERE e.item_instance_id=encode($1,'hex')::uuid AND i.quantity=1 AND i.lifecycle=1)"
            ).bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        if matches!(case, Case::CarriedOrder) {
            assert_eq!(state, (1, 0, 1, 1));
            let equipped: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_character_equipment_slots WHERE slot=8")
                    .fetch_one(&h.pool).await?;
            assert_eq!(
                equipped,
                id(100),
                "first matching copy inside the deepest bag"
            );
        } else {
            assert_eq!(
                state,
                (0, 0, 0, 1),
                "receipt counts, equipment count, original carried copy"
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn seed_deep_copies(h: &Harness) -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:3662-3674,3743-3751 takes the first
    // same-tier match in the backpack iterator before trying the loot pouch.
    // Crystal src/items/containers/container.cpp:1045-1087 descends before the next sibling.
    // Put the deep candidate ahead of the older direct copy in carried order.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key) in [
        (72, BAG),
        (73, BAG),
        (100, RING),
        (101, RING),
        (102, "oteryn:item.tibia.i23721"),
        (103, RING),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", 1),
        ))
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("INSERT INTO game_item_container_entries(character_id,world_id,item_instance_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT character_id,world_id,encode($2,'hex')::uuid,parent_item_instance_id,placement_ordinal+1,encode($2,'hex')::uuid FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(71).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    for (child, parent, ordinal) in [(73, 72, 1_i64), (100, 73, 2), (101, 73, 1), (103, 102, 1)] {
        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)")
            .bind(id(child).as_slice()).bind(id(42).as_slice()).bind(id(parent).as_slice()).bind(ordinal)
            .execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_character_inbox_locations(item_instance_id,character_id,world_id,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)")
        .bind(id(102).as_slice()).bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    for seed in [71, 100, 101, 103] {
        sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,remaining_ms,state_revision) VALUES(encode($1,'hex')::uuid,14000000,1)")
            .bind(id(seed).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
