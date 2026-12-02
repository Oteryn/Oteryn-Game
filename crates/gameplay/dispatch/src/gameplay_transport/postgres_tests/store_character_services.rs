//! Paid character services through command 185, the Store client and the migrated database.
use super::fixture::{Harness, debug, id, run};
use super::hireling_store_fixtures::{FakePlatform, Ledger, purchase, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::store::CHARACTER_SEX_CHANGE_OFFER;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};

#[test]
fn store_character_sex_change_commits_once_and_refuses_without_a_receipt() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-character-sex", || {
        scenario(false, false)
    })
}

#[test]
fn store_character_rename_commits_once_and_refuses_invalid_or_reserved_names() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-character-name", || {
        scenario(true, false)
    })
}

#[test]
fn f3s_paid_rename_recovers_after_reconnect_with_fresh_purchase_id() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-rename-reconnect", || {
        scenario(true, true)
    })
}

#[test]
fn f3s_paid_sex_change_recovers_after_reconnect_with_fresh_purchase_id() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-sex-reconnect", || {
        scenario(false, true)
    })
}

fn scenario(rename: bool, reconnect: bool) -> TestResult {
    run(async move |admin| {
        let harness = Harness::create_appearance(admin, "store_char_service").await?;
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
            owner.active_generation = Some(controller.active().ok_or("active generation")?);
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
            let ledger = Arc::new(Mutex::new(Ledger {
                balance: if reconnect { 2 * price } else { price },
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

            // Lose the accepted answer once. A second request cannot claim the in-flight service.
            ledger.lock().map_err(|_| "ledger")?.lose_next_answer = true;
            let name = rename.then_some("Aldric Vale");
            let buyer = request(62, name)?;
            assert_eq!(
                serve(&owner, &mut admitted, buyer.clone()).await?.0,
                CommandStatus::Rejected
            );
            assert_eq!(
                purchase(&owner, &mut admitted, request(63, name)?)
                    .await?
                    .code,
                wire::StorePurchaseCode::OfferUnavailable
            );
            assert_eq!(root(&harness).await?, before);
            assert_eq!(receipt_count(&harness).await?, 0);

            let buyer = if reconnect {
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
                request(66, name)?
            } else {
                buyer
            };
            let accepted = purchase(&owner, &mut admitted, buyer.clone()).await?;
            assert_eq!(accepted.code, wire::StorePurchaseCode::Accepted);
            let after = root(&harness).await?;
            if rename {
                assert_eq!(after.0, "Aldric Vale");
                assert_eq!(after.1, before.1);
            } else {
                assert_eq!(after.0, before.0);
                assert_eq!(after.1, 3 - before.1);
            }
            assert_eq!(after.2.parse::<u64>()?, before.2.parse::<u64>()? + 1);
            let receipt = stored_receipt(&harness, id(62)).await?;
            // A retained receipt must replay even when Platform no longer serves the intent.
            ledger.lock().map_err(|_| "ledger")?.intents.clear();
            assert_eq!(purchase(&owner, &mut admitted, buyer).await?, accepted);
            assert_eq!(stored_receipt(&harness, id(62)).await?, receipt);
            if reconnect {
                assert_eq!(receipt_count(&harness).await?, 1);
                assert_eq!(root(&harness).await?, after);
                let ledger = ledger.lock().map_err(|_| "ledger")?;
                assert_eq!((ledger.debits, ledger.balance), (1, price));
                assert!(!ledger.answers.contains_key(&uuid(&id(66))));
                return Ok(());
            }

            if rename {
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

async fn stored_receipt(harness: &Harness, purchase_id: [u8; 16]) -> TestResult<Vec<u8>> {
    Ok(sqlx::query_scalar(
        "SELECT receipt FROM store_delivery_receipts WHERE purchase_request_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(purchase_id))
    .fetch_one(&harness.pool)
    .await?)
}
