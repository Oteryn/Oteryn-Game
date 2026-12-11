//! PR #3859: receipt-first replay, reservation uncertainty and fresh delivery commands.
use super::fixture::{Harness, debug, id};
use super::store_fixtures::{
    FakePlatform, Ledger, purchase, purchase_request, recover_store_result, serve,
};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use crate::native_admission_source::{
    descriptor::Operation,
    store::{StoreClient, StoreTransport, TransportFailure},
};
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Clone, Copy)]
enum Case {
    PaidItem,
    PaidLamp,
    LegacyPaid,
    Receipt,
    Conflict,
    Eligibility,
    Reservation(u8),
    Prewrite { inbox: bool },
}
#[test]
fn store_paid_item_refusal_new_command_delivers_once_postgres() -> TestResult {
    case(Case::PaidItem)
}
#[test]
fn store_paid_lamp_refusal_new_command_delivers_once_postgres() -> TestResult {
    case(Case::PaidLamp)
}
#[test]
fn store_legacy_paid_refusal_keeps_original_rejection_bytes_postgres() -> TestResult {
    case(Case::LegacyPaid)
}
#[test]
fn store_terminal_delivery_replays_before_live_intent_postgres() -> TestResult {
    case(Case::Receipt)
}
#[test]
fn store_restore_conflict_terminalizes_and_keeps_marker_postgres() -> TestResult {
    case(Case::Conflict)
}
#[test]
fn store_blessing_eligibility_read_failure_is_sequenced_postgres() -> TestResult {
    case(Case::Eligibility)
}
#[test]
fn store_reservation_commit_ack_loss_retains_original_owner_postgres() -> TestResult {
    for family in 0..8 {
        case(Case::Reservation(family))
            .map_err(|error| format!("reservation family {family}: {error}"))?;
    }
    Ok(())
}

#[test]
fn store_disconnect_at_prejournal_lookup_replays_refusal_postgres() -> TestResult {
    case(Case::Prewrite { inbox: false })
}

#[test]
fn store_channel_inbox_disconnect_replays_refusal_and_resumes_postgres() -> TestResult {
    case(Case::Prewrite { inbox: true })
}

struct Platform {
    inner: FakePlatform,
    pool: sqlx::PgPool,
    fill: Arc<AtomicBool>,
    fail_intent: Arc<AtomicBool>,
    intent_reads: Arc<AtomicUsize>,
    character: [u8; 16],
    world: [u8; 16],
}
impl StoreTransport for Platform {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
    > {
        if operation == Operation::ReadStoreOperationIntentV1 {
            self.intent_reads.fetch_add(1, Ordering::SeqCst);
            if self.fail_intent.load(Ordering::SeqCst) {
                return Box::pin(async { Err(TransportFailure::Unavailable) });
            }
        }
        let fill =
            operation == Operation::PurchaseStoreOfferV1 && self.fill.swap(false, Ordering::SeqCst);
        let pool = self.pool.clone();
        let (character, world) = (self.character, self.world);
        let answer = self.inner.exchange(operation, body);
        Box::pin(async move {
            let answer = answer.await?;
            if fill {
                fill_inbox(&pool, character, world)
                    .await
                    .map_err(|_| TransportFailure::Unavailable)?;
            }
            Ok(answer)
        })
    }
}

async fn fill_inbox(pool: &sqlx::PgPool, character: [u8; 16], world: [u8; 16]) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for ordinal in 0..20_i32 {
        let item = id(200 + u8::try_from(ordinal)?);
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i28552','definition-r1',1,1,uuidv7())")
            .bind(item.as_slice()).bind(world.as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_character_inbox_locations(item_instance_id,world_id,character_id,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4)")
            .bind(item.as_slice()).bind(world.as_slice()).bind(character.as_slice()).bind(1000 + ordinal).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

fn case(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = if matches!(case, Case::Reservation(4 | 5)) {
            Harness::create_appearance(admin, "store_review_repairs").await?
        } else {
            Harness::create_with_admission_seed(admin, "store_review_repairs", true, false).await?
        };
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (generation, _pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current = crate::gameplay_transport::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let account: sqlx::types::Uuid =
            sqlx::query_scalar("SELECT account_id FROM game_character_roots")
                .fetch_one(&h.pool)
                .await?;
        admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();
        let paid = matches!(
            case,
            Case::PaidItem | Case::PaidLamp | Case::LegacyPaid | Case::Conflict
        );
        let fill = Arc::new(AtomicBool::new(paid));
        let fail_intent = Arc::new(AtomicBool::new(false));
        let intent_reads = Arc::new(AtomicUsize::new(0));
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 10_000,
            world: super::store_fixtures::uuid(admitted.world_id.as_bytes()),
            // Permanent Prey slot recovery validates the exact Platform grant.
            enforce_active_import: matches!(case, Case::Reservation(7)),
            ..Default::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(Platform {
                inner: FakePlatform(ledger.clone()),
                pool: h.pool.clone(),
                fill,
                fail_intent: fail_intent.clone(),
                intent_reads: intent_reads.clone(),
                character: *admitted.item_fence.ok_or("fence")?.character_id.as_bytes(),
                world: *admitted.world_id.as_bytes(),
            }),
            "oteryn-game/store-consumer".into(),
        ))));
        let mut capabilities = vec![154, 587];
        if !matches!(case, Case::LegacyPaid) {
            capabilities.push(753);
        }
        let mut offered = owner.offered_capabilities().to_vec();
        if matches!(case, Case::PaidLamp | Case::Reservation(1)) {
            // Match the existing Hireling fixture's explicit management negotiation.
            capabilities.extend([3, 51, 165, 250]);
            for capability in [
                crate::gameplay_transport::capabilities::OfferedCapability {
                    id: 3,
                    requires: &[],
                },
                crate::gameplay_transport::capabilities::OfferedCapability {
                    id: 51,
                    requires: &[],
                },
                crate::gameplay_transport::capabilities::OfferedCapability {
                    id: 165,
                    requires: &[3, 51],
                },
                crate::gameplay_transport::capabilities::OfferedCapability {
                    id: 250,
                    requires: &[165],
                },
            ] {
                if !offered.iter().any(|entry| entry.id == capability.id) {
                    offered.push(capability);
                }
            }
        }
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &capabilities).ok_or("Store capabilities")?;
        let mut command = if matches!(case, Case::PaidLamp) {
            super::hireling_store_fixtures::command(
                80,
                25440,
                150,
                Some(super::hireling_store_fixtures::new_hire("River")),
            )?
        } else if matches!(case, Case::Prewrite { inbox: true }) {
            (
                wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
                wire::encode_inbox_query(None),
            )
        } else {
            purchase_request(80, "store:exercise-sword", 25)?
        };
        if let Case::Reservation(family) = case {
            command = match family {
                0 => command,
                1 => super::hireling_store_fixtures::command(
                    80,
                    25440,
                    150,
                    Some(super::hireling_store_fixtures::new_hire("River")),
                )?,
                2 => purchase_request(80, "store:charm-expansion", 450)?,
                3 => purchase_request(80, "store:blessing:twist_of_fate", 8)?,
                4 => purchase_request(80, "store:character-sex-change", 120)?,
                5 => {
                    let (_, bytes) = purchase_request(80, "store:character-name-change", 250)?;
                    let mut request = wire::decode_purchase_request(&bytes).map_err(debug)?;
                    request.requested_name = Some("Aldric Vale".into());
                    (185, wire::encode_purchase_request(&request).map_err(debug)?)
                }
                6 => purchase_request(80, "store:outfit:field-surgeon", 870)?,
                _ => purchase_request(80, "store:permanent-prey-slot", 900)?,
            };
        }
        let reference = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
        );
        match case {
            Case::Prewrite { inbox } => {
                let replies = super::store_fixtures::disconnect_at_store_lookup(
                    &owner,
                    &mut admitted,
                    command.clone(),
                )
                .await?;
                assert!(replies.is_empty());
                assert_eq!(
                    recover_store_result(&owner, &mut admitted, reference).await?,
                    Vec::<u8>::new()
                );
                assert!(ledger.lock().map_err(|_| "ledger")?.debits.is_empty());
                if inbox {
                    assert!(owner.states.command_ingress.resumable(&admitted));
                    let next = serve(&owner, &mut admitted, &[command]).await?;
                    assert_eq!(next.len(), 1);
                    assert_eq!(next[0].0, CommandStatus::Accepted);
                    let page = wire::decode_inbox_page(&next[0].1).map_err(debug)?;
                    assert!(!page.claims_require_channel);
                }
            }
            Case::Reservation(family) => {
                let (replies, injected) = crate::durability::with_store_commit_ack_loss(serve(
                    &owner,
                    &mut admitted,
                    std::slice::from_ref(&command),
                ))
                .await;
                let replies = replies?;
                assert!(
                    injected,
                    "fault reached a real Store COMMIT for family {family}"
                );
                assert!(replies.is_empty());
                assert!(
                    owner
                        .states
                        .command_ingress
                        .pending_reconciliation(reference)
                );
                let requests: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM store_purchase_requests WHERE state=1",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(requests, 1);
                assert!(ledger.lock().map_err(|_| "ledger")?.debits.is_empty());
                super::maintain_authority_ready(&owner).await;
                let bytes = recover_store_result(&owner, &mut admitted, reference).await?;
                assert_eq!(
                    wire::decode_purchase_result(&bytes).map_err(debug)?.code,
                    wire::StorePurchaseCode::Accepted
                );
            }
            Case::Eligibility => {
                sqlx::query("ALTER TABLE game_spell_field_world_policies RENAME TO store_policy_unavailable").execute(&h.pool).await?;
                let request = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                    category: "consumables.blessings".into(),
                    page_cursor: String::new(),
                })
                .map_err(debug)?;
                let reply = serve(&owner, &mut admitted, &[(183, request.clone())]).await?;
                assert_eq!(reply, [(CommandStatus::Rejected, Vec::new())]);
                sqlx::query("ALTER TABLE store_policy_unavailable RENAME TO game_spell_field_world_policies").execute(&h.pool).await?;
                assert_eq!(
                    serve(&owner, &mut admitted, &[(183, request)]).await?[0].0,
                    CommandStatus::Accepted
                );
                assert!(ledger.lock().map_err(|_| "ledger")?.debits.is_empty());
            }
            Case::Receipt => {
                let original = purchase(&owner, &mut admitted, command.clone()).await?;
                fail_intent.store(true, Ordering::SeqCst);
                let reads = intent_reads.load(Ordering::SeqCst);
                assert_eq!(purchase(&owner, &mut admitted, command).await?, original);
                assert_eq!(intent_reads.load(Ordering::SeqCst), reads);
            }
            Case::PaidItem | Case::PaidLamp | Case::LegacyPaid | Case::Conflict => {
                let reply = serve(&owner, &mut admitted, std::slice::from_ref(&command)).await?;
                let expected = if matches!(case, Case::LegacyPaid) {
                    Vec::new()
                } else {
                    vec![8, 7]
                };
                assert_eq!(reply, [(CommandStatus::Rejected, expected.clone())]);
                assert_eq!(
                    ledger.lock().map_err(|_| "ledger")?.debits,
                    [if matches!(case, Case::PaidLamp) {
                        150
                    } else {
                        25
                    }]
                );
                let receipts: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM store_delivery_receipts")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(receipts, 0);
                // Replaying the rejected original must never issue its native mint again.
                assert_eq!(
                    recover_store_result(&owner, &mut admitted, reference).await?,
                    expected
                );
                if matches!(case, Case::Conflict) {
                    let operation: String = sqlx::query_scalar("SELECT convert_from(answer,'UTF8')::jsonb->'operation_ids'->>0 FROM store_purchase_requests WHERE state=2").fetch_one(&h.pool).await?;
                    sqlx::query(
                        "INSERT INTO game_store_restore_conflicts(operation_id) VALUES($1::uuid)",
                    )
                    .bind(&operation)
                    .execute(&h.pool)
                    .await?;
                    fail_intent.store(true, Ordering::SeqCst);
                    let expected = wire::encode_purchase_result(&wire::StorePurchaseResult {
                        code: wire::StorePurchaseCode::OfferUnavailable,
                        order_id: None,
                        operation_id: None,
                    })
                    .map_err(debug)?;
                    assert_eq!(
                        serve(&owner, &mut admitted, &[command]).await?,
                        [(CommandStatus::Rejected, expected)]
                    );
                    assert!(
                        owner
                            .root
                            .has_store_restore_conflict(
                                *operation.parse::<sqlx::types::Uuid>()?.as_bytes()
                            )
                            .await
                            .map_err(debug)?
                    );
                } else {
                    for _ in 0..3 {
                        sqlx::query("SELECT c.work_units_used FROM game_reward_claim_inbox_mint_reservations r CROSS JOIN LATERAL game_reward_claim_inbox_mint_charge(r.game_session_id,r.command_id,r.transaction_id,r.plan_binding) c WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric")
                            .bind(reference.game_session_id().as_bytes().as_slice()).bind(reference.command_id().get().to_string()).fetch_all(&h.pool).await?;
                    }
                    let mut tx = h.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role = replica")
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query(
                        "DELETE FROM game_item_character_inbox_locations WHERE ordinal>=1000",
                    )
                    .execute(&mut *tx)
                    .await?;
                    tx.commit().await?;
                    let result = purchase(&owner, &mut admitted, command.clone()).await?;
                    assert_eq!(result.code, wire::StorePurchaseCode::Accepted);
                    assert_eq!(purchase(&owner, &mut admitted, command).await?, result);
                    let winning: i64 = sqlx::query_scalar("SELECT count(*) FROM store_delivery_receipts WHERE native_transaction_id IS NOT NULL").fetch_one(&h.pool).await?;
                    assert_eq!(winning, 1);
                    let attempts: i64 = sqlx::query_scalar("SELECT count(DISTINCT transaction_id) FROM game_reward_claim_inbox_mint_reservations").fetch_one(&h.pool).await?;
                    let exhausted: i16 = sqlx::query_scalar("SELECT work_units_used FROM game_reward_claim_inbox_mint_reservations WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
                        .bind(reference.game_session_id().as_bytes().as_slice()).bind(reference.command_id().get().to_string()).fetch_one(&h.pool).await?;
                    assert_eq!(
                        exhausted, 3,
                        "new command must not reset the old attempt's work budget"
                    );
                    assert!(
                        attempts >= 2,
                        "new command must receive its own native attempt"
                    );
                }
            }
        }
        if !matches!(case, Case::Eligibility | Case::Prewrite { .. }) {
            assert_eq!(ledger.lock().map_err(|_| "ledger")?.debits.len(), 1);
        }
        eprintln!("STORE_REVIEW_REPAIR_POSTGRES_EXECUTED");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
