//! Cut the live transport while the accepted Platform debit awaits the Game history write.
use super::g22_store_browse::{
    Expected, PURCHASE, SWORD_CHARGES, SWORD_PRICE, catalogue, coin_history, is_sword_debit,
    read_inbox, read_inbox_into, store_panel,
};
use super::*;
use oteryn_dev_client::client_ui::store as store_ui;
use oteryn_dev_client::{Recovery, RecoveryState, RecoveryTransport, resume_session};
use oteryn_protocol_oteryn::{item_view::ItemEntry, store, timed_item as timed};

const BUYER: usize = 0;

pub(super) async fn run(
    clients: &SeamClients<'_>,
    expected: &Expected,
    capture: Option<&Path>,
    ordinary_purchases: bool,
) -> TestResult {
    let mut purchase_trace = None;
    let mut relog_trace = None;
    let result = journey(
        clients,
        expected,
        capture,
        ordinary_purchases,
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
    ordinary_purchases: bool,
    purchase_trace: &mut Option<[u8; 16]>,
    relog_trace: &mut Option<[u8; 16]>,
) -> TestResult {
    let mut buyer = connect_character(clients, 0x88, BUYER).await?;
    *purchase_trace = buyer.session_mut().connection_trace();
    let original_trace = purchase_trace.ok_or("purchase transport did not expose its trace")?;
    let original_session = buyer.join_snapshot().game_session_id;
    if capture.is_some() {
        buyer.session_mut().start_wire_transcript()?;
    }
    catalogue(&mut buyer, expected, SWORD_PRICE).await?;
    let initial_history = coin_history(&mut buyer).await?;
    if !read_inbox(&mut buyer).await?.is_empty()
        || !initial_history.next_page_cursor.is_empty()
        || initial_history
            .entries
            .iter()
            .any(|row| row.kind == "STORE_PURCHASE")
    {
        return Err("disconnect fixture has existing Store purchases or Inbox items".into());
    }
    let recovery = store_ui::StoreReentry::default().character(clients.characters[BUYER]);
    let mut panel = store_panel();
    search_sword(&mut buyer, &mut panel, expected, SWORD_PRICE).await?;
    if !store_ui::select_product(&mut panel, 0) {
        return Err("native Store could not select Exercise Sword".into());
    }
    let first = store_ui::confirm_purchase(&mut panel, 0, true)
        .ok_or("native Store did not issue confirmation")?;
    if first.capability != store::CAPABILITY_STORE_V1
        || first.command_type != store::COMMAND_TYPE_STORE_PURCHASE
    {
        return Err("native Store did not issue a Store purchase command".into());
    }
    let request = store::decode_purchase_request(&first.payload)
        .map_err(|error| format!("native Store quote: {error:?}"))?;
    expected.check_sword_quote(&request)?;

    let mut blocker = sqlx::PgConnection::connect(clients.url).await?;
    let mut observer = sqlx::PgConnection::connect(clients.url).await?;
    let mut barrier = blocker.begin().await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *barrier)
        .await?;
    sqlx::query("LOCK TABLE game_store_purchase_history IN SHARE MODE")
        .execute(&mut *barrier)
        .await?;
    let (pending_reply, pending_frame) = {
        let response = super::send_reply_with_frame(
            &mut buyer,
            first.capability,
            first.command_type,
            &first.payload,
        );
        tokio::pin!(response);
        tokio::select! {
            reply = &mut response => {
                return Err(format!("purchase answered before the debit probe: {:?}", reply?).into());
            }
            result = wait_for_debit(&mut observer, blocker_pid, &request.purchase_request_id) => result?,
        }
        evidence("G22_CHECK disconnect-debit-cut PASS answer_insert_blocked=true");
        // Read the first wire outcome while the barrier is still held. Busy
        // fails in the one-shot Store command path and prints Server evidence.
        response.await?
    };
    let pending = purchase_outcome(&pending_reply, store::StorePurchaseCode::Pending)?;
    super::log_reply(
        "G22_PAID_PENDING",
        first.command_type,
        1,
        &pending_reply,
        &pending_frame,
        &sqlx::types::Uuid::from_bytes(original_trace).to_string(),
    );
    recovery.apply(&mut panel, &pending_reply);
    if panel.purchase.as_ref() != Some(&pending)
        || panel.confirmed_purchase.as_deref() != Some(first.payload.as_slice())
    {
        return Err("native Store did not retain the exact paid Pending confirmation".into());
    }
    let order = pending
        .order_id
        .ok_or("paid Pending response missing order")?;
    let operation = pending
        .operation_id
        .ok_or("paid Pending response missing operation")?;
    let original_capture = buyer.session_mut().take_wire_transcript();
    drop(panel);
    let previous = buyer.disconnect();

    let mut fresh = relog(clients, original_session, previous).await?;
    *relog_trace = fresh.session_mut().connection_trace();
    if fresh.join_snapshot().game_session_id == original_session
        || relog_trace.is_none_or(|trace| trace == original_trace)
    {
        return Err("Store relog did not start a fresh traced session".into());
    }
    if capture.is_some() {
        fresh.session_mut().start_wire_transcript()?;
    }
    let fresh_session = fresh.join_snapshot().game_session_id;
    let fresh_trace = relog_trace.ok_or("fresh Store admission trace missing")?;
    let mut panel = store_panel();
    recovery.restore(&mut panel);
    if panel.purchase.as_ref() != Some(&pending) {
        return Err("fresh native Store did not restore its paid Pending confirmation".into());
    }
    let readback = async {
        catalogue(&mut fresh, expected, 0).await?;
        if !read_inbox(&mut fresh).await?.is_empty() {
            return Err("first fresh login already has a Store Inbox item".into());
        }
        check_disconnect_debit(&mut fresh, order).await?;
        evidence("G22_CHECK first-fresh-login PASS balance=0 sword_visible=false debits=1");
        search_sword(&mut fresh, &mut panel, expected, 0).await?;
        if !read_inbox(&mut fresh).await?.is_empty() {
            return Err("Sword visible before native reconfirmation".into());
        }
        let reconfirmed = store_ui::retry_purchase(&mut panel)
            .ok_or("fresh native Store has no Retry Purchase control")?;
        if reconfirmed != first {
            return Err("native Store reconfirmation changed the idempotency key or quote".into());
        }
        evidence("G22_CHECK native-paid-reentry PASS mailbox=fresh action=retry-purchase");
        let trace = super::trace(&mut fresh);
        let command_id = fresh.next_command_id();
        let expected_event = format!("event=store_purchase_recovery_started trace={trace} command_id={command_id} session={} request_id={} order_id={} operation_id={}",
            uuid(fresh_session.as_bytes()), uuid(&request.purchase_request_id), uuid(&order), uuid(&operation));
        let (reply, frame) = {
            let response = fresh.session_mut().gated_command_with_frame(
                reconfirmed.capability, reconfirmed.command_type, &reconfirmed.payload,
            );
            tokio::pin!(response);
            let event = tokio::select! {
                early = &mut response => {
                    let (reply, frame) = early?;
                    super::log_reply("G22_PREMATURE_RECONFIRM", reconfirmed.command_type, 1, &reply, &frame, &trace);
                    super::print_store_server_lines(&trace).await;
                    return Err("reconfirmation answered before the server recovery reached the barrier".into());
                }
                event = wait_for_recovery(&mut observer, blocker_pid, &request.purchase_request_id, &operation, &expected_event) => event?,
            };
            evidence(&format!("G22_CHECK reconfirmation-recovery PASS history_barrier_held=true {event}"));
            barrier.rollback().await?;
            response.await?
        };
        super::log_reply("G22_RECONFIRM", reconfirmed.command_type, 1, &reply, &frame, &trace);
        if super::busy(&reply) {
            super::print_store_server_lines(&trace).await;
            return Err("server returned Busy for a paid native reconfirmation".into());
        }
        fresh.service_liveness(Duration::from_millis(50)).await?;
        if reply.command_id == pending_reply.command_id {
            return Err("native reconfirmation reused the original wire command ID".into());
        }
        let result = purchase_outcome(&reply, store::StorePurchaseCode::Accepted)?;
        if result.order_id != Some(order) || result.operation_id != Some(operation) {
            return Err("paid reconfirmation changed its original operation or order".into());
        }
        recovery.apply(&mut panel, &reply);
        if panel.purchase.as_ref() != Some(&result) || panel.confirmed_purchase.is_some() {
            return Err("native Store did not complete the retained confirmation".into());
        }
        catalogue(&mut fresh, expected, 0).await?;
        check_disconnect_debit(&mut fresh, order).await?;
        let inbox = read_inbox_into(&mut fresh, &mut panel).await?;
        let sword_id = expected.sword_item_id()?;
        let deliveries: Vec<(Vec<u8>, String, sqlx::types::Uuid, String, i64)> = sqlx::query_as(
            "SELECT uuid_send(h.order_id), r.fulfilment_unit_id, i.item_instance_id,
                    d.definition_production_key, d.quantity
             FROM game_store_purchase_history h
             JOIN store_delivery_receipts r ON r.account_id=h.account_id AND r.character_id=h.character_id
             JOIN game_item_character_inbox_locations i ON i.item_instance_id=r.item_instance_id
               AND i.world_id=r.world_id AND i.character_id=r.character_id
             JOIN game_item_instances d ON d.item_instance_id=i.item_instance_id
               AND d.world_id=i.world_id
             JOIN game_reward_claim_inbox_mint_lines l ON l.item_instance_id=d.item_instance_id
             JOIN game_reward_claim_inbox_mint_receipts m ON m.transaction_id=l.transaction_id
             WHERE uuid_send(h.purchase_request_id)=$1 AND d.lifecycle=1 AND h.account_id=$2::text::uuid
               AND h.offer_key=$3 AND h.price=$4 AND h.currency='TIBIA_COIN'
               AND uuid_send(r.operation_id)=$5 AND uuid_send(m.game_session_id)=$6
               AND m.command_id=$7::text::numeric AND l.quantity=1",
        )
        .bind(request.purchase_request_id.as_slice())
        .bind(&clients.accounts[BUYER])
        .bind(PURCHASE)
        .bind(i64::try_from(SWORD_PRICE)?)
        .bind(operation.as_slice())
        .bind(fresh_session.as_bytes().as_slice())
        .bind(reply.command_id.to_string())
        .fetch_all(&mut observer)
        .await?;
        let [(durable_order, fulfilment, instance, key, quantity)] = deliveries.as_slice() else {
            return Err("reconfirmation did not mint exactly one unit under its own session and command".into());
        };
        if durable_order.as_slice() != order
            || *quantity != 1
            || key != &format!("oteryn:item.tibia.i{sword_id}")
            || !matches!(inbox.as_slice(), [sword] if sword.item_id == sword_id && &sword.claim_key() == fulfilment)
        {
            return Err("reconfirmed purchase must have its original order and exactly one Inbox sword".into());
        }
        evidence(&format!("G22_CHECK reconfirmation-mint PASS session={} command_id={} order_id={} operation_id={} instance={instance}", uuid(fresh_session.as_bytes()), reply.command_id, uuid(&order), uuid(&operation)));
        super::g22_store_browse::ranked(&mut fresh, clients, expected, 0, ordinary_purchases, true).await?;
        let charges = claim_inbox_sword(&mut fresh, &mut panel, fulfilment, sword_id).await?;
        require_claimed_inbox(&mut fresh, fulfilment, sword_id).await?;
        evidence(&format!("G22_CHECK claimed-custody PASS session={} inbox=0 carried=1 charges={charges}", uuid(fresh_session.as_bytes())));
        evidence(&format!("G22_CHECK disconnect-ledger-and-inbox PASS command=184 debits=1 debit=-25 balance=0 inbox=1 quantity={quantity} charges={charges} charge_source=live-timed-item instance={instance}"));
        let fresh_capture = fresh.session_mut().take_wire_transcript();
        harness_support::asserted_logout(&mut fresh, clients.url).await?;
        drop(fresh);

        let mut completed = connect_character(clients, 0x8a, BUYER).await?;
        let completed_session = completed.join_snapshot().game_session_id;
        let completed_trace = completed.session_mut().connection_trace().ok_or("completed Store admission trace missing")?;
        if [original_session, fresh_session].contains(&completed_session)
            || [original_trace, fresh_trace].contains(&completed_trace)
        {
            return Err("claim readback did not open another traced session".into());
        }
        if capture.is_some() {
            completed.session_mut().start_wire_transcript()?;
        }
        let reference = sword_reference(sword_id)?;
        let sword = carried_sword(&completed, reference, sword_id)?;
        catalogue(&mut completed, expected, 0).await?;
        check_disconnect_debit(&mut completed, order).await?;
        require_claimed_inbox(&mut completed, fulfilment, sword_id).await?;
        let charges = inspect_carried_sword(&mut completed, sword).await?;
        evidence(&format!("G22_CHECK claimed-relog PASS session={} trace={} debits=1 debit=-25 balance=0 inbox=0 carried=1 charges={charges}", uuid(completed_session.as_bytes()), uuid(&completed_trace)));
        if let Some(root) = capture {
            let original = original_capture.ok_or("G22 original wire transcript missing")?;
            let fresh = fresh_capture.ok_or("G22 fresh wire transcript missing")?;
            let inventory = completed.session_mut().admission_snapshot(oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
                .ok_or("G22 completed admission inventory missing")?.payload.clone();
            let projection = completed.session_mut().take_wire_transcript().ok_or("G22 completed wire transcript missing")?;
            let head = std::env::var("E2E_ALL_GAME_HEAD")?;
            let admissions = admission_ids([(original_session, original_trace), (fresh_session, fresh_trace), (completed_session, completed_trace)]);
            let archive = serde_json::json!({
                "head": head,
                "admissions": admissions,
                "character": clients.characters[BUYER],
                "original": transcript(original),
                "fresh": transcript(fresh),
                "completed": transcript(projection),
                "completed_inventory": inventory,
                "delivery": { "operation": operation, "fulfilment": fulfilment, "quantity": quantity },
            });
            std::fs::write(root.join("g22-journey.json"), serde_json::to_vec(&archive)?)?;
            evidence(&format!("G22_ADMISSIONS ids={admissions}"));
        }
        harness_support::asserted_logout(&mut completed, clients.url).await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    }.await;
    readback
}

type SwordReference = std::num::NonZeroU32;

fn sword_reference(sword_id: u16) -> TestResult<SwordReference> {
    provisioning::item_reference(&provisioning::item_index()?, u32::from(sword_id))
}

fn carried_items(client: &DevClientSession, reference: SwordReference) -> TestResult<Vec<ItemEntry>> {
    Ok(client.inventory().ok_or("Sword inventory missing")?.entries.iter()
        .filter(|entry| entry.item_definition_ref == reference).copied().collect())
}

fn carried_sword(client: &DevClientSession, reference: SwordReference, sword_id: u16) -> TestResult<ItemEntry> {
    match carried_items(client, reference)?.as_slice() {
        [sword] if sword.appearance_id == sword_id && sword.count.get() == 1 => Ok(*sword),
        _ => Err("inventory projection must show exactly one carried Exercise Sword".into()),
    }
}

async fn require_claimed_inbox(client: &mut DevClientSession, fulfilment: &str, sword_id: u16) -> TestResult {
    if read_inbox(client).await?.iter().any(|entry| entry.claim_key() == fulfilment || entry.item_id == sword_id) {
        return Err("claimed Exercise Sword is still visible in the Store Inbox".into());
    }
    Ok(())
}

async fn claim_inbox_sword(
    client: &mut DevClientSession,
    panel: &mut store_ui::StorePanel,
    fulfilment: &str,
    sword_id: u16,
) -> TestResult<u32> {
    // ITEM-TIMED-1 requires a carried item handle. First observe delivery in
    // the Inbox, then claim that fulfilment through the native Store action.
    let reference = sword_reference(sword_id)?;
    if !carried_items(client, reference)?.is_empty() {
        return Err("fixture already carries an Exercise Sword before the Inbox claim".into());
    }
    panel.fulfilment_unit_id = panel.inbox.entries.iter().find(|entry| entry.claim_key() == fulfilment)
        .ok_or("native Store Inbox does not show the Sword to claim")?.claim_key();
    let command = store_ui::claim(panel).ok_or("native Store did not issue the Sword claim")?;
    let (reply, frame) = super::send_reply_with_frame(
        client,
        command.capability,
        command.command_type,
        &command.payload,
    )
    .await?;
    let trace = super::trace(client);
    super::log_reply("G22_CLAIM", command.command_type, 1, &reply, &frame, &trace);
    let receipt = store::decode_claim_receipt(&reply.payload)
        .map_err(|error| format!("Sword claim: {error:?}"))?;
    if reply.status != CommandStatus::Accepted
        || receipt.result != store::StoreClaimCode::Committed
        || receipt.fulfilment_unit_id != fulfilment
    {
        return Err("Store did not commit the verified Sword fulfilment claim".into());
    }
    store_ui::apply_result(panel, &reply);
    // The claim result precedes the inventory push. Keep servicing the live
    // stream until that push exposes the carried handle, without resending 186.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    verdict::Harness::global().bounded_wait(deadline, "G22-claimed-sword-inventory");
    while carried_items(client, reference)?.is_empty() {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("client never observed inventory for the committed Sword claim".into());
        }
        client.session_mut().wait_for_events(remaining).await?;
    }
    let sword = carried_sword(client, reference, sword_id)?;
    inspect_carried_sword(client, sword).await
}

async fn inspect_carried_sword(client: &mut DevClientSession, sword: ItemEntry) -> TestResult<u32> {
    let inspect = oteryn_dev_client::client_ui::timed_item::inspect_item(sword.handle)
        .ok_or("native inventory did not issue Sword inspection")?;
    let reply = super::send_reply(
        client,
        inspect.capability,
        inspect.kind,
        &inspect.payload,
    )
    .await?;
    let state = timed::decode_timed_item_result(&reply.payload)
        .map_err(|error| format!("Sword inspect result: {error:?}"))?;
    if reply.status != CommandStatus::Accepted
        || state.disposition != timed::TimedDisposition::Ok
        || state.retired
        || state.charges != Some(SWORD_CHARGES)
    {
        return Err(format!("client observed unexpected Sword timed state: {state:?}").into());
    }
    Ok(SWORD_CHARGES)
}

fn uuid(bytes: &[u8; 16]) -> sqlx::types::Uuid {
    sqlx::types::Uuid::from_bytes(*bytes)
}

fn admission_ids(ids: [(crate::foundation::GameSessionId, [u8; 16]); 3]) -> String {
    ids.iter().map(|(session, trace)| format!("{}:{}", uuid(session.as_bytes()), uuid(trace)))
        .collect::<Vec<_>>().join(",")
}

fn transcript(record: oteryn_dev_client::native_session::WireTranscript) -> serde_json::Value {
    let frames: Vec<_> = record
        .frames
        .into_iter()
        .map(|frame| serde_json::json!({ "session": frame.session, "payload": frame.payload }))
        .collect();
    serde_json::json!({ "admission": record.admission, "snapshot_begin": record.snapshot_begin, "frames": frames })
}

fn purchase_outcome(
    reply: &oteryn_dev_client::native_session::GatedCommandResult,
    code: store::StorePurchaseCode,
) -> TestResult<store::StorePurchaseResult> {
    let outcome = store::decode_purchase_result(&reply.payload)
        .map_err(|error| format!("Store expected {code:?}, got {:?}: {error:?}", reply.status))?;
    if reply.status != CommandStatus::Accepted || outcome.code != code {
        return Err(format!(
            "Store expected {code:?}, got {:?} {:?}",
            reply.status, outcome.code
        )
        .into());
    }
    Ok(outcome)
}

async fn check_disconnect_debit(client: &mut DevClientSession, order: [u8; 16]) -> TestResult {
    let page = coin_history(client).await?;
    let debits: Vec<_> = page
        .entries
        .iter()
        .filter(|row| row.kind == "STORE_PURCHASE")
        .collect();
    if !page.next_page_cursor.is_empty()
        || !matches!(debits.as_slice(), [debit] if is_sword_debit(debit, order))
    {
        return Err("disconnect purchase must have exactly one original 25-coin debit".into());
    }
    Ok(())
}

async fn search_sword(
    client: &mut DevClientSession,
    panel: &mut store_ui::StorePanel,
    expected: &Expected,
    balance: u64,
) -> TestResult {
    let query = store_ui::browse(panel, "featured", PURCHASE, 1, 0)
        .ok_or("native Store did not issue its featured search")?;
    let reply =
        super::send_reply(client, query.capability, query.command_type, &query.payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("featured Store search refused: {:?}", reply.status).into());
    }
    store_ui::apply_result(panel, &reply);
    let page = panel
        .browser
        .page
        .as_ref()
        .ok_or("native Store did not render search results")?;
    expected.check_sword_search(page, balance)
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

async fn wait_for_recovery(
    observer: &mut sqlx::PgConnection,
    blocker_pid: i32,
    request: &[u8; 16],
    operation: &[u8; 16],
    expected_event: &str,
) -> TestResult<String> {
    use tokio::io::AsyncBufReadExt;

    let path = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG").ok_or("Store recovery log unavailable")?;
    let mut lines = tokio::io::BufReader::new(tokio::fs::File::open(path).await?).lines();
    let observed = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            while let Some(line) = lines.next_line().await? {
                if expected_event.split_ascii_whitespace().all(|expected| line.split_ascii_whitespace().any(|field| field == expected)) {
                    return Ok::<_, std::io::Error>(line);
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.map_err(|_| "server never began recovery for the exact paid reconfirmation")??;
    wait_for_debit(observer, blocker_pid, request).await?;
    let awaiting_history: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM store_purchase_requests WHERE uuid_send(purchase_request_id)=$1 AND state=1 AND answer IS NULL)
            AND NOT EXISTS (SELECT 1 FROM game_store_purchase_history WHERE uuid_send(purchase_request_id)=$1)
            AND NOT EXISTS (SELECT 1 FROM store_delivery_receipts WHERE uuid_send(operation_id)=$2)",
    ).bind(request.as_slice()).bind(operation.as_slice()).fetch_one(observer).await?;
    if !awaiting_history {
        return Err("original purchase completed independently before reconfirmation released the barrier".into());
    }
    Ok(observed)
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
    harness_support::asserted_logout(&mut resumed, clients.url).await?;
    connect_character(clients, 0x89, BUYER).await
}
