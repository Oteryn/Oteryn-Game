use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{
    FakePlatform, Ledger, SlowClaimReads, purchase, purchase_request, serve, uuid,
};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{
    ClientCommandValue, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command, store as wire,
};
use std::future::{Future, poll_fn};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const SWORD: &str = "store:exercise-sword";

#[derive(Clone, Copy)]
enum Case {
    FullBackpack,
    InboxPaging,
    SlowDiscovery,
    BindingHolderBusy { release: bool },
}

#[test]
fn full_backpack_refuses_claim_until_space_is_available() -> TestResult {
    claim_case("store-full-backpack-claim", Case::FullBackpack)
}

#[test]
fn store_inbox_pages_past_twenty_overweight_deliveries() -> TestResult {
    claim_case("store-inbox-paging", Case::InboxPaging)
}

#[test]
fn slow_uncached_claim_leaves_time_for_a_queued_balance_read() -> TestResult {
    claim_case("store-bounded-claim-discovery", Case::SlowDiscovery)
}

#[test]
fn store_inbox_claim_waits_for_busy_binding_holder_postgres() -> TestResult {
    claim_case(
        "store-claim-binding-holder",
        Case::BindingHolderBusy { release: true },
    )
}

#[test]
fn store_inbox_claim_returns_unavailable_when_binding_holder_stays_busy_postgres() -> TestResult {
    claim_case(
        "store-claim-binding-holder-unavailable",
        Case::BindingHolderBusy { release: false },
    )
}

fn claim_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "store_b2_claim", true, false).await?;
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let (generation, pin) =
                crate::content::native_gameplay::test_support::activated_with_loot_tables(
                    deps.admitted.world_id,
                    None,
                );
            let mut owner = deps.owner(&harness, &authority);
            owner.active_generation = Some(generation.active().ok_or("active generation")?);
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
                Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
            admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();

            let ledger = Arc::new(Mutex::new(Ledger {
                balance: 60,
                world: uuid(admitted.world_id.as_bytes()),
                advertise_claims: true,
                ..Ledger::default()
            }));
            owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
                Box::new(FakePlatform(ledger.clone())),
                "oteryn-game/store-consumer".into(),
            ))));
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[wire::CAPABILITY_STORE_V1],
            )
            .ok_or("Store selection")?;
            if matches!(
                case,
                Case::FullBackpack | Case::InboxPaging | Case::BindingHolderBusy { .. }
            ) {
                sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4) ON CONFLICT DO NOTHING")
                    .bind(admitted.world_id.as_bytes().as_slice())
                    .bind(admitted.channel_id.as_bytes().as_slice())
                    .execute(&harness.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(admitted.world_id.as_bytes().as_slice())
                    .bind(admitted.channel_id.as_bytes().as_slice())
                    .bind(pin.identity().server_artifact_digest().as_slice())
                    .bind(pin.identity().client_artifact_digest().as_slice())
                    .bind(pin.frame_binding().digest().as_slice())
                    .execute(&harness.pool).await?;
            }
            match case {
                Case::InboxPaging => test_inbox_paging(&owner, &mut admitted, &harness).await?,
                Case::FullBackpack | Case::SlowDiscovery | Case::BindingHolderBusy { .. } => {
                    let order =
                        purchase(&owner, &mut admitted, purchase_request(80, SWORD, 25)?).await?;
                    assert_eq!(order.code, wire::StorePurchaseCode::Accepted);
                    let claim = claim_command(&uuid(&order.operation_id.ok_or("delivery")?))?;
                    if matches!(case, Case::FullBackpack) {
                        test_capacity(&owner, &mut admitted, &harness, &claim).await?;
                    } else if let Case::BindingHolderBusy { release } = case {
                        super::item_look_fixtures::seed_main_backpack(&harness, &[]).await?;
                        let (status, payload) =
                            claim_with_busy_binding(&owner, admitted, &ledger, &claim, release)
                                .await?;
                        if release {
                            assert_eq!(
                                status,
                                CommandStatus::Accepted,
                                "binding checkout returned {payload:?}"
                            );
                            let receipt = wire::decode_claim_receipt(&payload).map_err(debug)?;
                            assert_eq!(receipt.result, wire::StoreClaimCode::Committed);
                        } else {
                            assert_eq!(status, CommandStatus::Rejected);
                            assert_eq!(
                                wire::StoreClaimRefusal::decode(&payload).map_err(debug)?,
                                wire::StoreClaimRefusal::Unavailable
                            );
                        }
                        let (bound, moved): (i64, i64) = sqlx::query_as(
                            "SELECT (SELECT count(*) FROM game_store_claim_operations),
                                    (SELECT count(*) FROM game_item_loop_move_lines WHERE from_kind=6 AND to_kind=1)",
                        ).fetch_one(&harness.pool).await?;
                        assert_eq!((bound, moved), if release { (1, 1) } else { (0, 0) });
                        assert_eq!(ledger.lock().map_err(debug)?.claims, usize::from(release));
                        eprintln!("STORE_CLAIM_BINDING POSTGRES_CASE_COMPLETED release={release}");
                    } else {
                        test_discovery(&owner, &mut admitted, &ledger, &claim).await?;
                    }
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await
        })
    })
}

fn claim_command(key: &str) -> TestResult<(u32, Vec<u8>)> {
    Ok((
        wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
        wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
            fulfilment_unit_id: key.into(),
        })
        .map_err(debug)?,
    ))
}

async fn test_inbox_paging(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
) -> TestResult {
    let order = purchase(
        owner,
        admitted,
        purchase_request(79, "store:health-keg", 26)?,
    )
    .await?;
    assert_eq!(order.code, wire::StorePurchaseCode::Accepted);
    let keg = order.operation_id.ok_or("health keg delivery")?;
    let order = purchase(owner, admitted, purchase_request(80, SWORD, 25)?).await?;
    assert_eq!(order.code, wire::StorePurchaseCode::Accepted);
    let sword = order.operation_id.ok_or("exercise sword delivery")?;

    // Pre-cap Store deliveries (for example f0b1961ff) could leave more than 20
    // items in custody. The current purchase guard applies only to new deliveries.
    let mut kegs = seed_legacy_keg_deliveries(harness, keg).await?;
    kegs.push(keg);
    // Fill 17 of 20 slots, leaving weight for a 10 oz sword but not a 675 oz keg.
    super::item_look_fixtures::seed_main_backpack(harness, &[("oteryn:item.tibia.i6120", 1); 17])
        .await?;
    assert_eq!(
        serve(owner, admitted, &[claim_command(&uuid(&keg))?]).await?,
        [(CommandStatus::Rejected, Vec::new())],
    );
    let attempted: (bool, i64) =
        sqlx::query_as("SELECT found, retrieved FROM game_depot_search_retrieve_receipts")
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(
        attempted,
        (true, 0),
        "the keg must exceed carrying capacity"
    );

    let command = wire::COMMAND_TYPE_STORE_INBOX_CLAIM;
    let first_page = serve(
        owner,
        admitted,
        &[(command, wire::encode_inbox_query(None))],
    )
    .await?;
    let [(status, payload)] = first_page.as_slice() else {
        return Err("expected first Inbox page".into());
    };
    assert_eq!(*status, CommandStatus::Accepted);
    let cursor = kegs.last().ok_or("twentieth delivery")?;
    let continuation = [&[18, 16], cursor.as_slice()].concat();
    assert!(
        payload.ends_with(&continuation),
        "20 heavier deliveries hide a claimable 21st delivery without a continuation"
    );
    let entries = wire::decode_inbox_entries(&payload[..payload.len() - continuation.len()])
        .map_err(debug)?;
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.fulfilment_unit_id)
            .collect::<Vec<_>>(),
        kegs
    );
    assert!(entries.iter().all(|entry| entry.item_id == 25903));

    let next = wire::encode_inbox_query(Some(*cursor));
    let second_page = serve(owner, admitted, &[(command, next)]).await?;
    let [(status, payload)] = second_page.as_slice() else {
        return Err("expected second Inbox page".into());
    };
    assert_eq!(*status, CommandStatus::Accepted);
    assert_eq!(
        wire::decode_inbox_entries(payload).map_err(debug)?,
        [wire::StoreInboxEntry {
            fulfilment_unit_id: sword,
            item_id: 28552
        }]
    );
    let claimed = serve(owner, admitted, &[claim_command(&uuid(&sword))?]).await?;
    let [(status, payload)] = claimed.as_slice() else {
        return Err("expected claim receipt".into());
    };
    assert_eq!(*status, CommandStatus::Accepted);
    assert_eq!(
        wire::decode_claim_receipt(payload).map_err(debug)?.result,
        wire::StoreClaimCode::Committed
    );
    let remaining: Vec<String> = sqlx::query_scalar(
        "SELECT r.fulfilment_unit_id FROM game_item_character_inbox_locations x
         JOIN store_delivery_receipts r USING (item_instance_id) ORDER BY r.fulfilment_unit_id",
    )
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(remaining, kegs.iter().map(uuid).collect::<Vec<_>>());
    Ok(())
}

async fn seed_legacy_keg_deliveries(harness: &Harness, keg: [u8; 16]) -> TestResult<Vec<[u8; 16]>> {
    let mut tx = harness.pool.begin().await?;
    // Seed rows as a retained snapshot, using the same elevated fixture route as backpack items.
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let keg = sqlx::types::Uuid::from_bytes(keg);
    let deliveries: Vec<_> = (1..=19).map(id).collect();
    for (ordinal, delivery) in (100_u8..).zip(&deliveries) {
        let operation = sqlx::types::Uuid::from_bytes(*delivery);
        let item = sqlx::types::Uuid::from_bytes(id(ordinal + 50));
        sqlx::query(
            "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,
                    definition_revision_ref,quantity,lifecycle,minted_transaction_id)
             SELECT $2,i.world_id,i.definition_family,i.definition_production_key,i.definition_revision_ref,
                    i.quantity,i.lifecycle,i.minted_transaction_id
             FROM store_delivery_receipts r JOIN game_item_instances i USING (item_instance_id)
             WHERE r.operation_id=$1",
        )
        .bind(keg)
        .bind(item)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_item_character_inbox_locations(item_instance_id,world_id,character_id,ordinal)
             SELECT $2,world_id,character_id,$3 FROM store_delivery_receipts WHERE operation_id=$1",
        )
        .bind(keg)
        .bind(item)
        .bind(i64::from(ordinal))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO store_delivery_receipts(operation_id,account_id,character_id,world_id,
                    fulfilment_unit_id,result,recovery_generation,decided_at,receipt,item_instance_id)
             SELECT $2,account_id,character_id,world_id,$2::uuid::text,result,recovery_generation,decided_at,
                    convert_to(replace(convert_from(receipt,'UTF8'),operation_id::text,$2::uuid::text),'UTF8'),$3
             FROM store_delivery_receipts WHERE operation_id=$1",
        )
        .bind(keg)
        .bind(operation)
        .bind(item)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(deliveries)
}

async fn test_capacity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    claim: &(u32, Vec<u8>),
) -> TestResult {
    super::item_look_fixtures::seed_main_backpack(harness, &[("oteryn:item.tibia.i6120", 1); 20])
        .await?;
    let claim = std::slice::from_ref(claim);
    let refused = serve(owner, admitted, claim).await?;
    assert_eq!(
        refused,
        [(CommandStatus::Rejected, Vec::new())],
        "full backpack must give a retryable command refusal"
    );

    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=$1")
        .bind(sqlx::types::Uuid::from_bytes(id(90)))
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_item_instances WHERE item_instance_id=$1")
        .bind(sqlx::types::Uuid::from_bytes(id(90)))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let accepted = serve(owner, admitted, claim).await?;
    let [(status, bytes)] = accepted.as_slice() else {
        return Err("expected a claim reply".into());
    };
    assert_eq!(*status, CommandStatus::Accepted);
    let receipt = wire::decode_claim_receipt(bytes).map_err(debug)?;
    assert_eq!(receipt.result, wire::StoreClaimCode::Committed);
    assert!(receipt.decided_at_unix_ms > 0);
    assert_eq!(serve(owner, admitted, claim).await?, accepted);
    let moves: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_loop_move_lines WHERE from_kind=6 AND to_kind=1",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(moves, 1);
    Ok(())
}

async fn test_discovery(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    ledger: &Mutex<Ledger>,
    claim: &(u32, Vec<u8>),
) -> TestResult {
    let slow = Arc::new(SlowClaimReads::default());
    {
        let mut ledger = ledger.lock().map_err(debug)?;
        let claim = ledger
            .intents
            .values()
            .find(|intent| intent["operation_kind"] == "CLAIM")
            .ok_or("Platform claim")?
            .clone();
        // The buyer's claim is beyond the first page presented to this command.
        ledger
            .intents
            .retain(|_, intent| intent["operation_kind"] != "CLAIM");
        for ordinal in 0..32 {
            let mut unrelated = claim.clone();
            let operation = uuid(&id(150 + ordinal));
            unrelated["operation_id"] = operation.clone().into();
            unrelated["account_id"] = uuid(&id(190)).into();
            unrelated["source_revision"] = "1".into();
            ledger.intents.insert(operation, unrelated);
        }
        ledger.slow_claim_reads = Some(slow.clone());
    }
    let account = uuid(&admitted.controller.ok_or("controller")?.account_id);
    let platform = owner.store.as_ref().ok_or("Store client")?;
    let bound = Duration::from_secs(4);
    let request = serve(owner, admitted, std::slice::from_ref(claim));
    let balance = async {
        slow.first_started.notified().await;
        platform.lock().await.balance(&account).await.map_err(debug)
    };
    let (reply, balance) = tokio::join!(
        tokio::time::timeout(bound, request),
        tokio::time::timeout(bound, balance)
    );
    assert!(
        reply.is_ok() && balance.is_ok(),
        "a stalled claim blocked command 186 or the queued balance read"
    );
    assert_eq!(reply??, [(CommandStatus::Rejected, Vec::new())]);
    let balance = balance??;
    let [coins] = balance.balances.as_slice() else {
        return Err("expected coin balance".into());
    };
    assert_eq!(coins.available, "35");
    Ok(())
}

async fn claim_with_busy_binding(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    ledger: &Mutex<Ledger>,
    claim: &(u32, Vec<u8>),
    release: bool,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let slow = Arc::new(SlowClaimReads::default());
    ledger.lock().map_err(debug)?.slow_claim_reads = Some(slow.clone());

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let command_id = admitted.continuity.next_command_id;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: claim.0,
            payload: &claim.1,
        },
    )
    .map_err(debug)?;
    write_frame(&mut client, &frame).await?;
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let mut serving = std::pin::pin!(serving);
    let bound = Duration::from_secs(4);
    tokio::select! {
        _ = &mut serving => return Err("connection ended before Platform discovery".into()),
        ready = tokio::time::timeout(bound, slow.first_started.notified()) => ready?,
    }

    // Discovery has read the unbound delivery. Hold the real PostgreSQL holder
    // across the first poll after Platform returns the claim identity.
    let mut holder = Some(owner.root.try_issue_semantic_pass().map_err(debug)?);
    ledger.lock().map_err(debug)?.slow_claim_reads = None;
    slow.release_first.notify_one();
    poll_fn(|cx| {
        assert!(serving.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    assert!(owner.runtime.try_lock().is_ok());
    if release {
        drop(holder.take());
    }

    // Observe the command result before closing the connection. Teardown needs
    // its own checkout and runs only after the test releases the holder.
    let receive = async {
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                return Ok::<_, Box<dyn std::error::Error>>((
                    result.status,
                    result.payload.to_vec(),
                ));
            }
        }
    };
    let result = tokio::select! {
        _ = &mut serving => return Err("connection ended before the claim reply".into()),
        result = tokio::time::timeout(bound, receive) => result??,
    };
    drop(holder);
    client.shutdown().await?;
    let _ = tokio::time::timeout(bound, serving).await?;
    Ok(result)
}
