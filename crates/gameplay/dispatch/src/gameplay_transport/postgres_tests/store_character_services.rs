//! Paid character services through command 185, the Store client and the migrated database.
use super::fixture::{Harness, debug, id, run};
use super::hireling_store_fixtures::{FakePlatform, Ledger, purchase, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::store::CHARACTER_SEX_CHANGE_OFFER;
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{StoreClient, StoreTransport, TransportFailure};
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};

#[test]
fn store_character_sex_change_commits_once_and_refuses_without_a_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-character-sex", || {
        scenario(false, Followup::OriginalRequest)
    })
}

#[test]
fn store_character_rename_commits_once_and_refuses_invalid_or_reserved_names() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-character-name", || {
        scenario(true, Followup::OriginalRequest)
    })
}

#[test]
fn f3s_paid_rename_recovers_after_reconnect_with_original_purchase_id() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-rename-reconnect", || {
        scenario(true, Followup::ReconnectRetry)
    })
}

#[test]
fn f3s_paid_sex_change_recovers_after_reconnect_with_original_purchase_id() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-sex-reconnect", || {
        scenario(false, Followup::ReconnectRetry)
    })
}

#[test]
fn f3s_paid_character_services_finish_at_login_without_a_store_retry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-login", || {
        for rename in [true, false] {
            scenario(rename, Followup::Login)?;
        }
        Ok(())
    })
}

#[test]
fn f3s_paid_character_services_replay_original_id_after_login_fulfils() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-login-retry", || {
        for rename in [false, true] {
            scenario(rename, Followup::LoginThenRetry)?;
        }
        Ok(())
    })
}

#[test]
fn f3s_paid_character_service_recovery_rolls_back_after_fence_loss() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-login-fence", || {
        // A rename refusal exercises release. An accepted sex change exercises history.
        for rename in [true, false] {
            scenario(rename, Followup::LoseFence)?;
        }
        Ok(())
    })
}

#[test]
fn retry_after_xp_award_does_not_double_charge() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-xp-retry", || {
        scenario(false, Followup::LoginThenXpRetry)?;
        scenario(true, Followup::LoginThenXpRetry)
    })
}

#[test]
fn second_sex_change_after_reconnect_applies() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-second-purchase", || {
        scenario(false, Followup::LoginThenNewPurchase)
    })
}

#[test]
fn command_recovery_of_sent_service_refused_after_fence_loss() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-command-fence", move || {
        for rename in [true, false] {
            scenario_with_admin(rename, Followup::CommandLosesFence, Some(admin.clone()))?;
        }
        Ok(())
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Followup {
    OriginalRequest,
    ReconnectRetry,
    Login,
    LoginThenRetry,
    LoginThenXpRetry,
    LoginThenNewPurchase,
    LoseFence,
    CommandLosesFence,
}

fn scenario(rename: bool, followup: Followup) -> TestResult {
    scenario_with_admin(rename, followup, None)
}

fn scenario_with_admin(rename: bool, followup: Followup, admin_url: Option<String>) -> TestResult {
    run(async move |admin| {
        let harness = Harness::create_appearance(admin_url.unwrap_or(admin), "store_char_service").await?;
        let result: TestResult = async {
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let (controller, _) =
                crate::content::native_gameplay::test_support::activated_with_loot_tables(
                    deps.admitted.world_id,
                    None,
                );
            let mut owner = deps.owner(&harness, &authority);
            if matches!(followup, Followup::OriginalRequest | Followup::ReconnectRetry) {
                owner.active_generation = Some(controller.active().ok_or("active generation")?);
            }
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            )
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            let account: Vec<u8> =
                sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots")
                    .fetch_one(&harness.pool)
                    .await?;
            admitted.controller.as_mut().ok_or("controller")?.account_id =
                account.try_into().map_err(|_| "account UUID")?;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                &[
                    OfferedCapability {
                        id: wire::CAPABILITY_STORE_V1,
                        requires: &[],
                    },
                    OfferedCapability {
                        id: wire::CAPABILITY_NAME_INPUT_V1,
                        requires: &[],
                    },
                ],
                &[wire::CAPABILITY_STORE_V1, wire::CAPABILITY_NAME_INPUT_V1],
            )
            .ok_or("Store capabilities")?;
            let price = if rename { 250 } else { 120 };
            let balance = match followup {
                Followup::OriginalRequest => price,
                Followup::LoseFence | Followup::CommandLosesFence if rename => 0,
                _ => 2 * price,
            };
            let ledger = Arc::new(Mutex::new(Ledger {
                balance,
                world: uuid(admitted.world_id.as_bytes()),
                ..Ledger::default()
            }));
            owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
                Box::new(FakePlatform(ledger.clone())),
                "oteryn-game/store-consumer".into(),
            ))));
            let key = if rename {
                wire::CHARACTER_NAME_CHANGE_OFFER
            } else {
                CHARACTER_SEX_CHANGE_OFFER
            };
            let catalogue_request = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                category: "extras.extra-services".into(),
                page_cursor: String::new(),
            })
            .map_err(debug)?;
            let (status, bytes) = serve(
                &owner,
                &mut admitted,
                (wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE, catalogue_request),
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let catalogue = wire::decode_catalogue_page(&bytes).map_err(debug)?;
            let offer = catalogue
                .offers
                .iter()
                .find(|offer| offer.offer_key == key)
                .ok_or("service offer")?;
            assert_eq!(offer.price, price);

            let request = |seed, name: Option<&str>| -> TestResult<_> {
                let bytes = wire::encode_purchase_request(&wire::StorePurchaseRequest {
                    purchase_request_id: id(seed),
                    offer_key: key.into(),
                    catalog_revision: catalogue.catalog_revision.clone(),
                    price: offer.price,
                    currency: offer.currency.clone(),
                    requested_name: name.map(str::to_owned),
                })
                .map_err(debug)?;
                Ok((wire::COMMAND_TYPE_STORE_PURCHASE, bytes))
            };
            let before = root(&harness).await?;
            if rename {
                for (seed, name) in [(60, "Invalid  Name"), (61, before.0.as_str())] {
                    assert_eq!(
                        purchase(&owner, &mut admitted, request(seed, Some(name))?)
                            .await?
                            .code,
                        wire::StorePurchaseCode::OfferUnavailable
                    );
                }
                assert_eq!(ledger.lock().map_err(|_| "ledger")?.calls, 0);
            }
            assert_eq!(root(&harness).await?, before);

            // Lose the accepted answer once, leaving the confirmed service pending.
            ledger.lock().map_err(|_| "ledger")?.lose_next_answer = true;
            let name = rename.then_some("Aldric Vale");
            let buyer = request(62, name)?;
            assert_eq!(
                serve(&owner, &mut admitted, buyer.clone()).await?.0,
                CommandStatus::Rejected
            );
            if followup != Followup::Login {
                // A second request in this session cannot claim the in-flight service.
                assert_eq!(
                    purchase(&owner, &mut admitted, request(63, name)?)
                        .await?
                        .code,
                    wire::StorePurchaseCode::OfferUnavailable
                );
            }
            assert_eq!(root(&harness).await?, before);
            assert_eq!(receipt_count(&harness).await?, 0);

            if !matches!(followup, Followup::OriginalRequest | Followup::ReconnectRetry) {
                assert_eq!(ledger.lock().map_err(|_| "ledger")?.debits, usize::from(balance >= price));
                let (successor, login) = relogin(&harness, &owner, admitted, 110).await?;
                if matches!(followup, Followup::LoseFence | Followup::CommandLosesFence) {
                    owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
                        Box::new(LoseFence {
                            platform: FakePlatform(ledger.clone()),
                            pool: harness.pool.clone(),
                            session: sqlx::types::Uuid::from_bytes(*successor.game_session_id.as_bytes()),
                        }),
                        "oteryn-game/store-consumer".into(),
                    ))));
                    let command_status = if followup == Followup::CommandLosesFence {
                        let (kind, payload) = buyer;
                        Some(crate::gameplay_transport::store::execute(
                            &owner, successor, successor.continuity.next_command_id, kind, &payload,
                        ).await.0)
                    } else {
                        let _ = Box::pin(owner.finish_channel_entry(successor, &login)).await;
                        None
                    };
                    let generation: String = sqlx::query_scalar(
                        "SELECT current_generation::text FROM game_durability_reconnect_sessions WHERE game_session_id=$1",
                    ).bind(sqlx::types::Uuid::from_bytes(*successor.game_session_id.as_bytes()))
                        .fetch_one(&harness.pool).await?;
                    assert_eq!(generation, "2");
                    assert_eq!(reservation(&harness).await?, (1, None, 0));
                    if let Some(status) = command_status {
                        assert_eq!(status, CommandStatus::Rejected);
                    }
                    assert_eq!(root(&harness).await?, before);
                    assert_eq!(receipt_count(&harness).await?, 0);
                    if followup == Followup::CommandLosesFence {
                        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
                            Box::new(FakePlatform(ledger.clone())),
                            "oteryn-game/store-consumer".into(),
                        ))));
                        let calls = ledger.lock().map_err(|_| "ledger")?.calls;
                        let (next, login) = relogin(&harness, &owner, successor, 111).await?;
                        let entered = Box::pin(owner.finish_channel_entry(next, &login))
                            .await.map_err(debug)?;
                        let terminal = reservation(&harness).await?;
                        let answer: serde_json::Value = serde_json::from_slice(
                            terminal.1.as_deref().ok_or("recovered Platform answer")?,
                        )?;
                        let after = root(&harness).await?;
                        if rename {
                            assert_eq!((terminal.0, answer["result"].as_str(), terminal.2),
                                (3, Some("INSUFFICIENT_BALANCE"), 0));
                            assert_eq!(after, before);
                        } else {
                            assert_eq!((terminal.0, answer["result"].as_str(), terminal.2),
                                (2, Some("ACCEPTED"), 1));
                            assert_service_applied(false, &before, &after)?;
                        }
                        Box::pin(owner.finish_channel_entry(entered, &login)).await.map_err(debug)?;
                        assert_eq!(reservation(&harness).await?, terminal);
                        assert_eq!(root(&harness).await?, after);
                        assert_eq!(receipt_count(&harness).await?, i64::from(!rename));
                        let ledger = ledger.lock().map_err(|_| "ledger")?;
                        assert_eq!((ledger.calls, ledger.debits, ledger.answers.len()),
                            (calls + 1, usize::from(!rename), 1));
                    }
                    return Ok(());
                }
                let mut entered = Box::pin(owner.finish_channel_entry(successor, &login))
                    .await
                    .map_err(debug)?;
                assert!(
                    matches!(entered.first_entry, FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled),
                    "{:?}", entered.first_entry,
                );
                let after = root(&harness).await?;
                assert_service_applied(rename, &before, &after)?;
                let receipt = stored_receipt(&harness, id(62)).await?;
                // An unpublished join can run this finalizer again for the same fresh session.
                Box::pin(owner.finish_channel_entry(entered, &login))
                    .await
                    .map_err(debug)?;
                assert_eq!(root(&harness).await?, after);
                assert_eq!(stored_receipt(&harness, id(62)).await?, receipt);
                assert_eq!(receipt_count(&harness).await?, 1);
                if followup == Followup::LoginThenRetry {
                    let replay = purchase(&owner, &mut entered, buyer.clone()).await?;
                    assert_eq!(root(&harness).await?, after);
                    assert_eq!(receipt_count(&harness).await?, 1);
                    let original = purchase(&owner, &mut entered, buyer).await?;
                    assert_eq!(original.code, wire::StorePurchaseCode::Accepted);
                    assert_eq!(replay, original);
                } else if followup == Followup::LoginThenXpRetry {
                    let mut fence = super::fixture::fence(after.2.parse()?)?;
                    let item = entered.item_fence.ok_or("XP item fence")?;
                    fence.game_session_id = item.game_session_id;
                    fence.connection_generation = item.connection_generation;
                    fence.character_lease_generation = item.character_lease_generation;
                    fence.runtime_scope = item.runtime_scope;
                    fence.scope_ownership_generation = item.scope_ownership_generation;
                    let award = harness.root.commit_character_experience(
                        &authority, &harness.node, fence, super::fixture::xp_request(91)?,
                    ).await.map_err(debug)?;
                    assert!(matches!(award, crate::durability::character_progression::ExperienceCommitOutcome::Committed(_)));
                    let after_xp = root(&harness).await?;
                    assert_eq!(after_xp.2.parse::<u64>()?, after.2.parse::<u64>()? + 1);
                    let calls = ledger.lock().map_err(|_| "ledger")?.calls;
                    let replay = purchase(&owner, &mut entered, buyer.clone()).await?;
                    assert_eq!(replay.code, wire::StorePurchaseCode::Accepted);
                    assert_eq!(replay, purchase(&owner, &mut entered, buyer).await?);
                    assert_eq!(ledger.lock().map_err(|_| "ledger")?.calls, calls);
                    assert_eq!(root(&harness).await?, after_xp);
                    assert_eq!(stored_receipt(&harness, id(62)).await?, receipt);
                    assert_eq!(receipt_count(&harness).await?, 1);
                } else if followup == Followup::LoginThenNewPurchase {
                    let original = purchase(&owner, &mut entered, buyer).await?;
                    let second = purchase(&owner, &mut entered, request(66, None)?).await?;
                    assert_eq!(second.code, wire::StorePurchaseCode::Accepted);
                    let twice = root(&harness).await?;
                    assert_service_applied(false, &after, &twice)?;
                    assert_eq!(twice.1, before.1);
                    assert_ne!(second.order_id, original.order_id);
                    assert_ne!(second.operation_id, original.operation_id);
                    assert_eq!(receipt_count(&harness).await?, 2);
                    let ledger = ledger.lock().map_err(|_| "ledger")?;
                    assert_eq!((ledger.debits, ledger.balance, ledger.answers.len()), (2, 0, 2));
                    return Ok(());
                }
                let ledger = ledger.lock().map_err(|_| "ledger")?;
                assert_eq!(
                    (ledger.debits, ledger.balance, ledger.answers.len()),
                    (1, price, 1)
                );
                return Ok(());
            }

            if followup == Followup::ReconnectRetry {
                assert_eq!(ledger.lock().map_err(|_| "ledger")?.debits, 1);
                let old = admitted;
                let session = super::antidup::relogin(&harness, old).await?;
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    harness.root.clone(),
                )
                .current_session(session)
                .await?;
                let actor = {
                    let mut runtime = owner.runtime.lock().await;
                    runtime
                        .remove_terminal_session(old.game_session_id, deps.actor)
                        .map_err(debug)?;
                    let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
                    let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
                    runtime
                        .initialize_first_entry_position(actor)
                        .map_err(debug)?;
                    runtime
                        .bind_attacker_lease(actor, session, current.current_character_lease())
                        .map_err(debug)?;
                    actor
                };
                deps.initialize_player(&owner, actor, session).await;
                admitted.game_session_id = session;
                admitted.runtime_actor = Some(actor);
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                admitted.controller.as_mut().ok_or("controller")?.transport =
                    current.current_transport().ok_or("successor transport")?;
                admitted.continuity = crate::gameplay_transport::connection::SessionContinuity {
                    selected_capabilities: old.continuity.selected_capabilities,
                    ..crate::gameplay_transport::connection::SessionContinuity::FRESH
                };
            }
            let accepted = purchase(&owner, &mut admitted, buyer.clone()).await?;
            assert_eq!(accepted.code, wire::StorePurchaseCode::Accepted);
            let after = root(&harness).await?;
            assert_service_applied(rename, &before, &after)?;
            let receipt = stored_receipt(&harness, id(62)).await?;
            // A retained receipt must replay even when Platform no longer serves the intent.
            ledger.lock().map_err(|_| "ledger")?.intents.clear();
            assert_eq!(purchase(&owner, &mut admitted, buyer).await?, accepted);
            assert_eq!(stored_receipt(&harness, id(62)).await?, receipt);
            if followup == Followup::ReconnectRetry {
                assert_eq!(receipt_count(&harness).await?, 1);
                assert_eq!(root(&harness).await?, after);
                let ledger = ledger.lock().map_err(|_| "ledger")?;
                assert_eq!((ledger.debits, ledger.balance), (1, price));
                assert!(!ledger.answers.contains_key(&uuid(&id(66))));
                return Ok(());
            }

            if rename {
                assert_eq!(
                    purchase(&owner, &mut admitted, request(67, Some("ALDRICVALE"))?)
                        .await?
                        .code,
                    wire::StorePurchaseCode::OfferUnavailable
                );
                assert_eq!(
                    serve(&owner, &mut admitted, request(62, Some("Aldric Moor"))?)
                        .await?
                        .0,
                    CommandStatus::Rejected
                );

                assert_eq!(
                    purchase(&owner, &mut admitted, request(64, Some(&before.0))?)
                        .await?
                        .code,
                    wire::StorePurchaseCode::OfferUnavailable
                );
            }
            assert_eq!(
                purchase(
                    &owner,
                    &mut admitted,
                    request(65, rename.then_some("Aldric Moor"))?
                )
                .await?
                .code,
                wire::StorePurchaseCode::InsufficientBalance
            );
            assert_eq!(receipt_count(&harness).await?, 1);
            assert_eq!(root(&harness).await?, after);
            assert_eq!(ledger.lock().map_err(|_| "ledger")?.debits, 1);
            Ok(())
        }
        .await;
        let clean = harness.cleanup().await;
        result?;
        clean
    })
}

async fn relogin(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    successor_seed: u8,
) -> TestResult<(AdmittedSession, FreshAdmissionCommitRequestV1)> {
    use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
    use crate::gameplay_transport::connection::SessionContinuity;

    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let controller = admitted.controller.as_mut().ok_or("controller")?;
    let account = controller.account_id;
    assert!(matches!(
        store
            .release_logout_session(
                admitted.game_session_id,
                &uuid(&account),
                controller.transport,
            )
            .await?,
        ExpiredLossReleaseV1::Released { .. }
    ));
    let successor = id(successor_seed);
    let session = crate::foundation::GameSessionId::decode(&successor).map_err(debug)?;
    let request = if successor_seed == 110 {
        super::full_world_support::successor_request(
            &harness.pool, &harness.root, id(41), account, successor, None,
        ).await?
    } else {
        next_login(harness, session, account).await?
    };
    assert!(matches!(
        store.commit(&request).await?,
        crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1::Committed(_)
    ));
    let current = store.current_session(session).await?;
    let previous_actor = admitted.runtime_actor.ok_or("previous actor")?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .remove_terminal_session(admitted.game_session_id, previous_actor)
            .map_err(debug)?;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        actor
    };
    controller.transport = current.current_transport().ok_or("successor transport")?;
    admitted.game_session_id = session;
    admitted.runtime_actor = Some(actor);
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.continuity = SessionContinuity {
        selected_capabilities: admitted.continuity.selected_capabilities,
        ..SessionContinuity::FRESH
    };
    Ok((admitted, request))
}

async fn next_login(
    harness: &Harness,
    session: crate::foundation::GameSessionId,
    account: [u8; 16],
) -> TestResult<FreshAdmissionCommitRequestV1> {
    use super::fresh_fixture::fresh::Source;
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::foundation::admission_authority_publication::AdmissionAuthorityGuardStateV1;

    let now = super::chat_world_fixture::clock(harness).await?;
    let mut current = Source::new(now)?.current;
    current.account_id = uuid(&account);
    let mut source = Source::with_current(now, current)?;
    let keys: Vec<_> = source.rows.iter().map(|row| row.key.clone()).collect();
    let guards = AdmissionGuardStore::from_root(harness.root.clone());
    source.rows = guards.load(&keys).await?
        .into_iter().collect::<Option<_>>().ok_or("current admission guards")?;
    source.current.character_lease_generation = source.rows.iter().find_map(|row| match row.state {
        AdmissionAuthorityGuardStateV1::Character { lease_generation, .. } => Some(lease_generation),
        _ => None,
    }).ok_or("current lease generation")?;
    let transport = crate::foundation::AuthenticatedTransportRefV1::decode(&[10; 16]).map_err(debug)?;
    source.published_runtime_request(session, transport, [10; 32])
}

struct LoseFence {
    platform: FakePlatform,
    pool: sqlx::PgPool,
    session: sqlx::types::Uuid,
}

impl StoreTransport for LoseFence {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
    > {
        let pool = &self.pool;
        let session = self.session;
        let answer = self.platform.exchange(operation, body);
        Box::pin(async move {
            let answer = answer.await?;
            if operation == Operation::PurchaseStoreOfferV1 {
                sqlx::query(
                    "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1
                     WHERE game_session_id=$1",
                ).bind(session).execute(pool).await
                    .map_err(|_| TransportFailure::Unavailable)?;
            }
            Ok(answer)
        })
    }
}

fn assert_service_applied(
    rename: bool,
    before: &(String, i16, String),
    after: &(String, i16, String),
) -> TestResult {
    if rename {
        assert_eq!(after.0, "Aldric Vale");
        assert_eq!(after.1, before.1);
    } else {
        assert_eq!(after.0, before.0);
        assert_eq!(after.1, 3 - before.1);
    }
    assert_eq!(after.2.parse::<u64>()?, before.2.parse::<u64>()? + 1);
    Ok(())
}

async fn root(harness: &Harness) -> TestResult<(String, i16, String)> {
    Ok(
        sqlx::query_as("SELECT name,sex,character_revision::text FROM game_character_roots")
            .fetch_one(&harness.pool)
            .await?,
    )
}

async fn receipt_count(harness: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM store_delivery_receipts WHERE entitlement_key='store-character-service'")
        .fetch_one(&harness.pool).await?)
}

async fn reservation(harness: &Harness) -> TestResult<(i16, Option<Vec<u8>>, i64)> {
    Ok(sqlx::query_as(
        "SELECT s.state,p.answer,(SELECT count(*) FROM game_store_purchase_history)
         FROM game_store_character_service_reservations s
         JOIN store_purchase_requests p USING (purchase_request_id)
         WHERE s.purchase_request_id=$1",
    ).bind(sqlx::types::Uuid::from_bytes(id(62)))
        .fetch_one(&harness.pool).await?)
}

async fn stored_receipt(harness: &Harness, purchase_id: [u8; 16]) -> TestResult<Vec<u8>> {
    Ok(sqlx::query_scalar(
        "SELECT receipt FROM store_delivery_receipts WHERE purchase_request_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(purchase_id))
    .fetch_one(&harness.pool)
    .await?)
}
