use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{FakePlatform, Ledger, fresh_store_session, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::native_admission_source::store::StoreClient;
use oteryn_client_ui::{purchase_history as history_ui, store as ui};
use oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_protocol_oteryn::store as wire;
use oteryn_session::GatedCommandResult;
use std::sync::{Arc, Mutex as SyncMutex};
use tokio::io::AsyncWriteExt;

const SWORD: &str = "store:exercise-sword";

#[test]
fn native_store_buy_claim_and_tied_history_survive_lost_purchase_reply() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("e10-history", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "e10_history", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let account: sqlx::types::Uuid =
            sqlx::query_scalar("SELECT account_id FROM game_character_roots")
                .fetch_one(&harness.pool)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("fence")?);
        let mut controller_binding = admitted.controller.ok_or("controller")?;
        controller_binding.account_id = *account.as_bytes();
        admitted.controller = Some(controller_binding);
        let ledger = Arc::new(SyncMutex::new(Ledger {
            balance: 2 * 25,
            advertise_claims: true,
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        ))));
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                wire::CAPABILITY_STORE_V1,
                wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1,
            ],
        )
        .ok_or("Store history selection")?;

        // Crystal 201189f8, data/modules/scripts/gamestore/gamestore.lua:461-464.
        let mut panel = ui::StorePanel {
            selected: true,
            category: "consumables.exercise-weapons".into(),
            purchase_request_id: id(62),
            ..ui::StorePanel::default()
        };
        let quoted = exchange(
            &owner,
            &mut admitted,
            ui::catalogue(&mut panel).ok_or("catalogue request")?,
        )
        .await?;
        capture("catalogue", &quoted.payload)?;
        ui::apply_result(&mut panel, &quoted);
        let quote = panel.catalogue.clone().ok_or("catalogue applied")?;
        panel.selected_offer = quote
            .offers
            .iter()
            .position(|offer| offer.offer_key == SWORD)
            .ok_or("Exercise Sword quote")?;
        let offer = &quote.offers[panel.selected_offer];
        assert_eq!((offer.price, offer.currency.as_str()), (25, "TIBIA_COIN"));
        assert!(ui::panel_text(&panel).contains("Exercise Sword: 25 TIBIA_COIN"));

        panel.purchase_confirmed = true;
        let request = ui::purchase(&mut panel).ok_or("confirmed purchase")?;
        let sent = wire::decode_purchase_request(&request.payload).map_err(debug)?;
        assert_eq!(
            (sent.price, sent.currency),
            (offer.price, offer.currency.clone())
        );
        assert_eq!(sent.catalog_revision, quote.catalog_revision);
        let bought = exchange(&owner, &mut admitted, request).await?;
        capture("purchase", &bought.payload)?;
        ui::apply_result(&mut panel, &bought);
        let order = panel.purchase.as_ref().ok_or("purchase applied")?;
        assert_eq!(order.code, wire::StorePurchaseCode::Accepted);
        assert!(ui::panel_text(&panel).contains("Purchase completed."));
        let first_order = order.order_id.ok_or("settled order")?;
        let delivery = order.operation_id.ok_or("delivery")?;

        super::item_look_fixtures::seed_main_backpack(&harness, &[]).await?;
        sqlx::query(
            "INSERT INTO game_control_scope_grants VALUES(session_user,$1,$2,4) ON CONFLICT DO NOTHING",
        )
        .bind(sqlx::types::Uuid::from_bytes(*admitted.world_id.as_bytes()))
        .bind(sqlx::types::Uuid::from_bytes(*admitted.channel_id.as_bytes()))
        .execute(&harness.pool)
        .await?;
        sqlx::query("SELECT game_content_record_activation($1,$2,1,NULL,$3,$4,$5)")
            .bind(sqlx::types::Uuid::from_bytes(*admitted.world_id.as_bytes()))
            .bind(sqlx::types::Uuid::from_bytes(
                *admitted.channel_id.as_bytes(),
            ))
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice())
            .execute(&harness.pool)
            .await?;
        let inbox_command = ui::command(
            wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
            wire::encode_inbox_query(None),
        )
        .and_then(|command| ui::request(&mut panel, command))
        .ok_or("Inbox request")?;
        panel.inbox_query_pending = Some(None);
        let inbox = exchange(&owner, &mut admitted, inbox_command).await?;
        capture("inbox", &inbox.payload)?;
        ui::apply_result(&mut panel, &inbox);
        assert_eq!(
            panel.inbox.entries,
            [wire::StoreInboxEntry {
                fulfilment_unit_id: delivery,
                item_id: 28552,
            }]
        );
        panel.fulfilment_unit_id = panel.inbox.entries[0].claim_key();

        let claim = ui::claim(&mut panel).ok_or("claim request")?;
        let claimed = exchange(&owner, &mut admitted, claim).await?;
        capture("claim", &claimed.payload)?;
        ui::apply_result(&mut panel, &claimed);
        let receipt = panel.claim.as_ref().ok_or("claim applied")?;
        assert_eq!(receipt.result, wire::StoreClaimCode::Committed);
        assert_eq!(receipt.fulfilment_unit_id, uuid(&delivery));
        assert!(panel.inbox.entries.is_empty());
        assert!(ui::panel_text(&panel).contains(&format!("{}: Committed", uuid(&delivery))));
        let committed = receipt.clone();
        let claim_retry = ui::claim(&mut panel).ok_or("claim retry request")?;
        let claim_replay = exchange(&owner, &mut admitted, claim_retry).await?;
        capture("claim-retry", &claim_replay.payload)?;
        ui::apply_result(&mut panel, &claim_replay);
        assert_eq!(panel.claim.as_ref(), Some(&committed));
        let moved: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_depot_search_retrieve_receipts WHERE retrieved=1",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(moved, 1);
        let in_backpack: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM store_delivery_receipts r
                JOIN store_purchase_requests p ON p.character_id=r.character_id
                    AND (convert_from(p.answer,'UTF8')::jsonb -> 'operation_ids') ? r.operation_id::text
                JOIN game_store_purchase_history h ON h.purchase_request_id=p.purchase_request_id
                JOIN game_item_bindings b ON b.item_instance_id=r.item_instance_id
                    AND b.character_id=r.character_id
                JOIN game_item_container_entries e ON e.item_instance_id=r.item_instance_id
                    AND e.character_id=r.character_id
                JOIN game_item_container_slots s ON s.item_instance_id=e.parent_item_instance_id
                    AND s.character_id=r.character_id
                WHERE r.operation_id=$1 AND h.order_id=$2 AND b.cause='STORE_PURCHASE'
            )",
        )
        .bind(sqlx::types::Uuid::from_bytes(delivery))
        .bind(sqlx::types::Uuid::from_bytes(first_order))
        .fetch_one(&harness.pool)
        .await?;
        assert!(
            in_backpack,
            "the settled order's bound item moved into the buyer's backpack"
        );

        ledger.lock().map_err(debug)?.advertise_claims = false;

        let initial_history = history(
            &owner,
            &mut admitted,
            &mut history_ui::Panel {
                selected: true,
                ..history_ui::Panel::default()
            },
            false,
        )
        .await?;
        assert_eq!(initial_history.entries.len(), 1);
        assert_eq!(initial_history.entries[0].order_id, first_order);
        assert_eq!(initial_history.entries[0].offer_key, offer.offer_key);

        let lost_seed = 95;
        panel.purchase_request_id = id(lost_seed);
        panel.purchase_confirmed = true;
        let sent = ui::purchase(&mut panel).ok_or("second confirmed purchase")?;
        submit_without_reading_reply(&owner, &mut admitted, &sent).await?;
        let lost_order: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT order_id FROM game_store_purchase_history WHERE purchase_request_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(id(lost_seed)))
        .fetch_one(&harness.pool)
        .await?;
        // Fill the older timestamp with settled fixture rows to split a tie across
        // pages. Keep the two real orders and their immutable timestamps intact.
        let mut orders = vec![first_order];
        for seed in 63..95 {
            let order_id = id(seed + 100);
            seed_history_row(&harness, id(62), id(seed), order_id).await?;
            orders.push(order_id);
        }
        orders.push(*lost_order.as_bytes());

        let mut history_panel = history_ui::Panel {
            selected: true,
            ..history_ui::Panel::default()
        };
        let first = history(&owner, &mut admitted, &mut history_panel, false).await?;
        assert_eq!(first.entries.len(), 32);
        assert!(!first.next_page_cursor.is_empty());

        // The native panel retains the confirmation across a disconnected session.
        let previous = admitted.item_fence.ok_or("previous fence")?;
        admitted = fresh_store_session(&harness, &owner, admitted, 109)
            .await?
            .0;
        assert_ne!(admitted.item_fence, Some(previous));
        panel.pending = false;
        panel.purchase_confirmed = true;
        let retry_command = ui::purchase(&mut panel).ok_or("retry confirmation")?;
        assert_eq!(retry_command.payload, sent.payload);
        let response = exchange(&owner, &mut admitted, retry_command).await?;
        ui::apply_result(&mut panel, &response);
        let retry = panel.purchase.as_ref().ok_or("retry applied to client")?;
        assert_eq!(retry.code, wire::StorePurchaseCode::Accepted);
        assert_eq!(retry.order_id, Some(*lost_order.as_bytes()));
        let durable_delivery: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT r.operation_id
             FROM store_delivery_receipts r
             JOIN store_purchase_requests p ON p.character_id=r.character_id
                 AND (convert_from(p.answer,'UTF8')::jsonb -> 'operation_ids') ? r.operation_id::text
             WHERE p.purchase_request_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(id(lost_seed)))
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(retry.operation_id, Some(*durable_delivery.as_bytes()));
        assert!(panel.confirmed_purchase.is_none());
        assert_eq!(
            history(&owner, &mut admitted, &mut history_panel, false).await?,
            first
        );
        let second = history(&owner, &mut admitted, &mut history_panel, true).await?;
        assert_eq!(second.entries.len(), 2);
        assert!(second.next_page_cursor.is_empty());
        for (entry, order) in first
            .entries
            .iter()
            .chain(&second.entries)
            .zip(orders.iter().rev())
        {
            assert_eq!(entry.order_id, *order);
            if entry.order_id != *lost_order.as_bytes() {
                assert_eq!(
                    entry.purchased_at_unix_ms,
                    initial_history.entries[0].purchased_at_unix_ms
                );
            }
            assert_eq!(entry.offer_key, offer.offer_key);
            assert_eq!(entry.price, offer.price);
            assert_eq!(entry.currency, offer.currency);
            assert_eq!(entry.catalog_revision, quote.catalog_revision);
        }
        {
            let ledger = ledger.lock().map_err(debug)?;
            assert_eq!(ledger.debits, [25; 2]);
            assert_eq!(ledger.purchases, 2);
            assert_eq!(ledger.balance, 0);
        }
        let items: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i28552'",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(items, 2);
        eprintln!(
            "POSTGRES_CASE_COMPLETED native_store_buy_claim_and_tied_history_survive_lost_purchase_reply"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn seed_history_row(
    harness: &Harness,
    original: [u8; 16],
    request: [u8; 16],
    order: [u8; 16],
) -> TestResult {
    let inserted = sqlx::query(
        "WITH journal AS (
             INSERT INTO store_purchase_requests
                 (purchase_request_id, account_id, character_id, binding_digest, state, answer, checkout_world_id)
             SELECT $2, account_id, character_id, binding_digest, state, answer, checkout_world_id
             FROM store_purchase_requests WHERE purchase_request_id=$1
             RETURNING purchase_request_id
         )
         INSERT INTO game_store_purchase_history
             (purchase_request_id, account_id, character_id, order_id, offer_key,
              catalog_revision, price, currency, purchased_at_ms)
         SELECT journal.purchase_request_id, account_id, character_id, $3, offer_key,
                catalog_revision, price, currency, purchased_at_ms
         FROM game_store_purchase_history CROSS JOIN journal
         WHERE game_store_purchase_history.purchase_request_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(original))
    .bind(sqlx::types::Uuid::from_bytes(request))
    .bind(sqlx::types::Uuid::from_bytes(order))
    .execute(&harness.pool)
    .await?;
    assert_eq!(inserted.rows_affected(), 1);
    Ok(())
}

async fn history(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    panel: &mut history_ui::Panel,
    next: bool,
) -> TestResult<wire::StoreHistoryPage> {
    let command = history_ui::protocol::request(panel, next).ok_or("history request")?;
    let response = exchange(owner, admitted, command).await?;
    let decoded = wire::decode_history_page(&response.payload).map_err(debug)?;
    if !next && decoded.entries.len() == 1 {
        capture("history", &response.payload)?;
    }
    history_ui::protocol::apply_result(panel, &response);
    assert_eq!(panel.page.as_ref(), Some(&decoded));
    assert!(history_ui::panel_text(panel).contains("store:exercise-sword"));
    Ok(decoded)
}

// Opt in to recording the real dispatch replies used by the standalone client test.
fn capture(name: &str, payload: &[u8]) -> TestResult {
    if let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let path = std::path::Path::new(&directory).join(format!("f-e10-{name}.bin"));
        std::fs::write(path, payload)?;
    }
    Ok(())
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: ServerMechanicCommand,
) -> TestResult<GatedCommandResult> {
    let command_id = admitted.continuity.next_command_id;
    let mut replies = serve(owner, admitted, &[(command.command_type, command.payload)]).await?;
    assert_eq!(replies.len(), 1);
    let (status, payload) = replies.pop().ok_or("Store response")?;
    assert_eq!(status, CommandStatus::Accepted);
    Ok(GatedCommandResult {
        command_id,
        status,
        payload,
        server_sequence: admitted.continuity.server_sequence,
    })
}

async fn submit_without_reading_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: &ServerMechanicCommand,
) -> TestResult {
    let frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: command.command_type,
            payload: &command.payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&u32::try_from(frame.len())?.to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(client);
    let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
        return Err(format!("expected disconnect after purchase, got {end:?}").into());
    };
    *admitted = current;
    Ok(())
}
