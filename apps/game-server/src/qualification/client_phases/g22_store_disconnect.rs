//! Cut the live transport while the accepted Platform debit awaits the Game history write.
use super::g22_store_browse::{
    Expected, PURCHASE, SWORD_CHARGES, SWORD_PRICE, catalogue, check_sword_charges, coin_history,
    coin_history_reply, inbox_reply, is_sword_debit, read_inbox,
};
use super::*;
use oteryn_dev_client::client_ui::store as store_ui;
use oteryn_dev_client::{Recovery, RecoveryState, RecoveryTransport, resume_session};
use oteryn_protocol_oteryn::store;

const BUYER: usize = 0;

pub(super) async fn run(
    clients: &SeamClients<'_>,
    expected: &Expected,
    capture: Option<&Path>,
) -> TestResult {
    let mut purchase_trace = None;
    let mut relog_trace = None;
    let result = journey(
        clients,
        expected,
        capture,
        &mut purchase_trace,
        &mut relog_trace,
    )
    .await;
    let trace = |id: Option<[u8; 16]>| {
        id.map_or_else(
            || "unobserved".to_owned(),
            |bytes| sqlx::types::Uuid::from_bytes(bytes).to_string(),
        )
    };
    let status = if result.is_ok() { "PASS" } else { "FAIL" };
    evidence(&format!(
        "G22_CHECK disconnect-after-debit {status} purchase_trace={} relog_trace={}",
        trace(purchase_trace),
        trace(relog_trace),
    ));
    if let Err(error) = &result {
        evidence(&format!(
            "G22_DISCONNECT_FAILURE evidence={}",
            super::compact(&error.to_string())
        ));
    }
    result
}

async fn journey(
    clients: &SeamClients<'_>,
    expected: &Expected,
    capture: Option<&Path>,
    purchase_trace: &mut Option<[u8; 16]>,
    relog_trace: &mut Option<[u8; 16]>,
) -> TestResult {
    let mut buyer = connect_character(clients, 0x88, BUYER).await?;
    *purchase_trace = buyer.session_mut().connection_trace();
    let original_trace = purchase_trace.ok_or("purchase transport did not expose its trace")?;
    let original_session = buyer.join_snapshot().game_session_id;
    let quotes = catalogue(&mut buyer, expected, SWORD_PRICE).await?;
    if !read_inbox(&mut buyer).await?.is_empty()
        || coin_history(&mut buyer)
            .await?
            .entries
            .iter()
            .any(|row| row.kind == "STORE_PURCHASE")
    {
        return Err("disconnect fixture has existing Store purchases or Inbox items".into());
    }
    let request = expected.purchase_request(PURCHASE)?;
    let payload = confirmed_sword(quotes, &request)?;
    let mut blocker = sqlx::PgConnection::connect(clients.url).await?;
    let mut observer = sqlx::PgConnection::connect(clients.url).await?;
    let mut barrier = blocker.begin().await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *barrier)
        .await?;
    // SHARE permits catalogue/history reads. Only the answer-history INSERT must
    // wait, and the Store owner issues it after Platform has accepted the debit.
    sqlx::query("LOCK TABLE game_store_purchase_history IN SHARE MODE")
        .execute(&mut *barrier)
        .await?;
    let observed = tokio::select! {
        reply = super::send_reply(&mut buyer, store::CAPABILITY_STORE_V1, store::COMMAND_TYPE_STORE_PURCHASE, &payload) => {
            Err(format!("purchase answered before the debit cut: {:?}", reply?.status).into())
        }
        result = wait_for_debit(&mut observer, blocker_pid, &request.purchase_request_id) => result,
    };
    let previous = buyer.disconnect();
    barrier.rollback().await?;
    observed?;
    evidence("G22_CHECK disconnect-debit-cut PASS answer_insert_blocked=true");

    let mut fresh = relog(clients, original_session, previous).await?;
    *relog_trace = fresh.session_mut().connection_trace();
    let readback = async {
        if fresh.join_snapshot().game_session_id == original_session
            || relog_trace.is_none_or(|trace| trace == original_trace)
        {
            return Err("Store relog did not start a fresh traced session".into());
        }
        let quotes = catalogue(&mut fresh, expected, 0).await?;
        let sword_id = expected.sword_item_id()?;
        let before = read_inbox(&mut fresh).await?;
        let present = before.iter().any(|entry| entry.item_id == sword_id);
        evidence(&format!(
            "G22_OBSERVATION disconnect-before-reconfirm balance=0 sword_visible={present}"
        ));
        let browse_frame = if capture.is_some() {
            let mut panel = store_ui::StorePanel { selected: true, ..Default::default() };
            let query = store_ui::browse(&mut panel, "featured", "Exercise Sword", 1, 0)
                .ok_or("Store browser did not issue the featured search")?;
            let (browse, frame) = super::send_reply_with_frame(&mut fresh, query.capability, query.command_type, &query.payload).await?;
            if browse.status != CommandStatus::Accepted {
                return Err(format!("featured Store search refused: {:?}", browse.status).into());
            }
            Some(frame)
        } else {
            None
        };
        let reconfirmed = confirmed_sword(quotes, &request)?;
        if reconfirmed != payload {
            return Err("relog changed the confirmation of the interrupted purchase".into());
        }
        let (reply, purchase_frame) = super::send_reply_with_frame(
            &mut fresh, store::CAPABILITY_STORE_V1, store::COMMAND_TYPE_STORE_PURCHASE, &reconfirmed,
        ).await?;
        evidence(&format!(
            "G22_RECONFIRM trace={} command_id={} server_sequence={} status={:?}",
            super::trace(&mut fresh), reply.command_id, reply.server_sequence, reply.status
        ));
        let result = store::decode_purchase_result(&reply.payload)
            .map_err(|error| format!("reconfirmed purchase decode: {error:?}"))?;
        if reply.status != CommandStatus::Accepted || result.code != store::StorePurchaseCode::Accepted {
            return Err(format!("reconfirmed purchase refused: {:?} {:?}", reply.status, result.code).into());
        }
        let operation = result.operation_id.ok_or("reconfirmed purchase lacks an operation")?;
        catalogue(&mut fresh, expected, 0).await?;
        let (history, history_frame) = coin_history_reply(&mut fresh).await?;
        let (inbox, inbox_frame) = inbox_reply(&mut fresh).await?;
        let deliveries: Vec<(Vec<u8>, String, sqlx::types::Uuid, String, String)> = sqlx::query_as(
            "SELECT uuid_send(h.order_id), r.fulfilment_unit_id, i.item_instance_id,
                 d.definition_production_key, d.definition_revision_ref
             FROM game_store_purchase_history h
             JOIN store_delivery_receipts r ON r.account_id=h.account_id AND r.character_id=h.character_id
             JOIN game_item_character_inbox_locations i ON i.item_instance_id=r.item_instance_id
               AND i.world_id=r.world_id AND i.character_id=r.character_id
             JOIN game_item_instances d ON d.item_instance_id=i.item_instance_id
               AND d.world_id=i.world_id
             WHERE uuid_send(h.purchase_request_id)=$1 AND d.lifecycle=1 AND h.account_id=$2::text::uuid
               AND h.offer_key=$3 AND h.price=$4 AND h.currency='TIBIA_COIN'
               AND uuid_send(r.operation_id)=$5",
        )
        .bind(request.purchase_request_id.as_slice())
        .bind(&clients.accounts[BUYER])
        .bind(PURCHASE)
        .bind(i64::try_from(SWORD_PRICE)?)
        .bind(operation.as_slice())
        .fetch_all(&mut observer)
        .await?;
        let [(order, fulfilment, instance, key, revision)] = deliveries.as_slice() else {
            return Err("disconnect purchase did not leave exactly one matching durable delivery".into());
        };
        let order = order.as_slice().try_into()?;
        if result.order_id != Some(order) {
            return Err("reconfirmed purchase changed the durable Store order".into());
        }
        let debits: Vec<_> = history.entries.iter().filter(|row| row.kind == "STORE_PURCHASE").collect();
        if !history.next_page_cursor.is_empty() || !matches!(debits.as_slice(), [debit] if is_sword_debit(debit, order)) {
            return Err("disconnect purchase did not leave exactly one 25-coin debit".into());
        }
        if !matches!(inbox.as_slice(), [sword] if sword.item_id == sword_id && &sword.claim_key() == fulfilment) {
            return Err("disconnect purchase did not leave exactly one Store Inbox sword".into());
        }
        let source = check_sword_charges(&mut observer, *instance, key, revision, sword_id).await?;
        evidence(&format!(
            "G22_CHECK disconnect-ledger-and-inbox PASS command=184 debits=1 debit=-25 balance=0 inbox=1 charges={SWORD_CHARGES} charge_source={source}"
        ));
        if let (Some(root), Some(browse_frame)) = (capture, browse_frame) {
            let head = std::env::var("E2E_ALL_GAME_HEAD")?;
            for (name, payload) in [
                ("g22-browse.bin", browse_frame.as_slice()),
                ("g22-purchase.bin", purchase_frame.as_slice()),
                ("g22-history.bin", history_frame.as_slice()),
                ("g22-inbox.bin", inbox_frame.as_slice()),
                ("g22-head.txt", head.as_bytes()),
            ] {
                std::fs::write(root.join(name), payload)?;
            }
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    }.await;
    let closed = super::finish_fixture(&mut fresh, "disconnect-readback").await;
    readback?;
    closed
}

fn confirmed_sword(
    quotes: store::StoreCataloguePage,
    expected: &store::StorePurchaseRequest,
) -> TestResult<Vec<u8>> {
    let selected_offer = quotes
        .offers
        .iter()
        .position(|offer| offer.offer_key == PURCHASE)
        .ok_or("Exercise Sword quote missing from Store confirmation")?;
    let mut panel = store_ui::StorePanel {
        selected: true,
        purchase_confirmed: true,
        purchase_request_id: expected.purchase_request_id,
        selected_offer,
        catalogue: Some(quotes),
        ..Default::default()
    };
    let command =
        store_ui::purchase(&mut panel).ok_or("Store did not confirm the Exercise Sword")?;
    let actual = store::decode_purchase_request(&command.payload)
        .map_err(|error| format!("confirmed Store purchase decode: {error:?}"))?;
    if command.capability != store::CAPABILITY_STORE_V1
        || command.command_type != store::COMMAND_TYPE_STORE_PURCHASE
        || &actual != expected
    {
        return Err("Store confirmation differs from the expected purchase binding".into());
    }
    Ok(command.payload)
}

async fn wait_for_debit(
    observer: &mut sqlx::PgConnection,
    blocker_pid: i32,
    request: &[u8; 16],
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity a
                 WHERE a.query LIKE '%INSERT INTO game_store_purchase_history%'
                   AND CASE WHEN a.wait_event_type='Lock' THEN $1=ANY(pg_blocking_pids(a.pid)) ELSE false END)
                 AND EXISTS (SELECT 1 FROM store_purchase_requests
                             WHERE uuid_send(purchase_request_id)=$2 AND state=1)",
            )
            .bind(blocker_pid)
            .bind(request.as_slice())
            .fetch_one(&mut *observer)
            .await?;
            if blocked {
                return Ok::<(), sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.map_err(|_| "purchase never reached its post-debit history write")??;
    Ok(())
}

async fn relog(
    clients: &SeamClients<'_>,
    session: crate::foundation::GameSessionId,
    previous: RecoveryState,
) -> TestResult<DevClientSession> {
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            if matches!(
                session_loss_row(clients.url, *session.as_bytes()).await?,
                Some((1, _, _))
            ) {
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| "disconnect purchase session never became reconnectable")??;
    let generation = platform_generation(clients.descriptor, &clients.accounts[BUYER]).await?;
    let token = sign_recovery(
        clients.recovery,
        &clients.accounts[BUYER],
        &clients.characters[BUYER],
        &clients.world,
        generation,
        now_seconds()?,
        crate::node::operator_files::random_bytes::<32>()?,
    );
    let mut resumed = resume_session(
        RecoveryTransport {
            address: clients.address,
            server_name: "localhost",
            root_certificate: clients.certificate,
            deadline: Duration::from_secs(20),
        },
        previous,
        Recovery {
            reconnect_material: token.as_bytes(),
            schema_revision: 1,
            client_build_id: "oteryn-dev-client/store-disconnect-qualification",
            deadline: Duration::from_secs(20),
            appearance_items: None,
        },
    )
    .await?;
    if resumed.join_snapshot().game_session_id != session {
        return Err("disconnect recovery did not reclaim the original session".into());
    }
    // Recovery reclaims the old transport's session so the client can release it
    // normally. Then the player-facing re-confirmation happens on a fresh login.
    super::finish_fixture(&mut resumed, "disconnect-recovery").await?;
    connect_character(clients, 0x89, BUYER).await
}
