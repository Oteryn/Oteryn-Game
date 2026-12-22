use super::store_fixtures::{FakePlatform, Ledger, purchase, serve, sha256, uuid};
use super::*;
use crate::durability::store::{PreyStoreProduct, PurchaseRequest};
use crate::gameplay_transport::StorePurchaseMode;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::native_admission_source::store::{PurchaseResult, PurchaseStoreOffer, StoreClient};
use oteryn_gameplay_economy::store as rules;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};

const SLOT: &str = "store:permanent-prey-slot";
const EXPANSION: &str = "store:prey-list-expansion";
const PLATFORM_AUTHORITY: &str = "oteryn-game/store-consumer";

#[test]
fn prey_store_restart_recovers_permanent_slot_under_a_new_request_id() -> TestResult {
    run_case(SLOT, false)
}

#[test]
fn prey_store_restart_recovers_retired_expansion_under_a_new_request_id() -> TestResult {
    run_case(EXPANSION, false)
}

#[test]
fn prey_store_restart_recovers_on_store_open_after_balance_preflight() -> TestResult {
    run_case(EXPANSION, true)
}

fn run_case(offer: &'static str, browse: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("prey-store-restart", move || {
        scenario(offer, browse)
    })
}

fn scenario(offer: &str, browse: bool) -> TestResult {
    run(async |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "prey_store_restart", true, false).await?;
        prepare_current_session(&h).await?;
        super::daily_reward_fixtures::epoch(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        owner.store_purchases = StorePurchaseMode::Enabled;
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current character fence")?;
        admitted.item_fence = Some(current.item_fence());
        let formula = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;
        let choice = crate::gameplay_transport::vocation_choice::vocation_choice_request(
            crate::durability::character_build::BuildOccurrence::from_bytes(id(94))
                .map_err(debug)?,
            crate::durability::character_build::DurableBuildState::default(),
            "monk",
            formula,
            None,
        )
        .map_err(debug)?;
        owner
            .revision_sequencer
            .acquire(current.character_id)
            .await
            .commit_build(
                owner.root,
                owner.character,
                owner.holder,
                current,
                choice,
                formula,
                None,
            )
            .await
            .map_err(debug)?;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current character fence after vocation choice")?;
        let account = id(40);
        admitted.controller.as_mut().ok_or("controller")?.account_id = account;
        let offered = crate::gameplay_transport::store::with_store_offer(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            true,
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(offered, &[1, 6, wire::CAPABILITY_STORE_V1])
                .ok_or("Store capability")?;

        let (revision, price) = quote(offer)?;
        let mut request = wire::StorePurchaseRequest {
            purchase_request_id: id(230),
            offer_key: offer.into(),
            catalog_revision: revision,
            price,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        };
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: price * 2,
            world: uuid(world.as_bytes()),
            enforce_active_import: offer == SLOT,
            malformed: offer == SLOT,
            ..Ledger::default()
        }));
        let platform = Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            PLATFORM_AUTHORITY.into(),
        )));
        owner.store = Some(platform.clone());

        if offer == SLOT {
            // Platform debits, but Game cannot retain the damaged response.
            let reply = serve(&owner, &mut admitted, &[command(&request)?]).await?;
            assert!(reply.is_empty(),
                "uncertain purchase must withhold its result"
            );
        } else {
            // Use the historical confirmation boundary because the active Store
            // no longer sells the offer. Retain the real reservation, then debit
            // through the Store transport. Store-open recovery also covers
            // a restart after the answer has already been retained.
            let binding = rules::PurchaseStoreOffer {
                purchase_request_id: rules::PurchaseRequestId::from_bytes(id(230))
                    .map_err(debug)?,
                account_id: crate::domain::AccountId::from_bytes(account).map_err(debug)?,
                character_id: current.character_id,
                offer_key: request.offer_key.clone(),
                catalog_revision: request.catalog_revision.clone(),
                price,
                currency: rules::CurrencyKind::TibiaCoin,
            };
            let journal = PurchaseRequest {
                purchase_request_id: id(230),
                account_id: account,
                character_id: *current.character_id.as_bytes(),
                binding: binding.binding_digest().into(),
            };
            owner
                .root
                .record_purchase_request(journal.clone())
                .await
                .map_err(debug)?;
            assert!(
                owner
                    .root
                    .reserve_prey_store_purchase(
                        owner.character,
                        owner.holder,
                        current,
                        journal.clone(),
                        PreyStoreProduct::ListExpansion,
                    )
                    .await
                    .map_err(debug)?
            );
            let PurchaseResult::Accepted {
                order_id,
                operation_ids,
            } = platform
                .lock()
                .await
                .purchase(
                    &PurchaseStoreOffer {
                        purchase_request_id: uuid(&id(230)),
                        account_id: uuid(&account),
                        character_id: uuid(current.character_id.as_bytes()),
                        world_id: uuid(world.as_bytes()),
                        offer_key: offer.into(),
                        catalog_revision: request.catalog_revision.clone(),
                        unit_price: price.to_string(),
                        quantity: 1,
                        currency: "COINS".into(),
                    },
                    // The retired expansion was sold under an older catalogue.
                    if offer == SLOT { "SERVICE" } else { "COSMETIC" },
                )
                .await
                .map_err(debug)?
            else {
                return Err("Platform did not accept the retired offer".into());
            };
            if browse {
                let answer = serde_json::to_vec(&serde_json::json!({
                    "result": "ACCEPTED",
                    "order_id": order_id,
                    "operation_ids": operation_ids,
                }))?;
                owner
                    .root
                    .record_store_answer(journal, answer)
                    .await
                    .map_err(debug)?;
            }
        }
        assert_eq!(
            count(
                &h,
                if browse {
                    "SELECT count(*) FROM store_purchase_requests WHERE state=2"
                } else {
                    "SELECT count(*) FROM store_purchase_requests WHERE state=1"
                }
            )
            .await?,
            1
        );
        assert_eq!(
            count(&h, "SELECT count(*) FROM store_delivery_receipts").await?,
            0
        );
        assert_eq!(
            ledger.lock().map_err(|_| "Platform ledger")?.debits,
            [price]
        );

        let stale = admitted;
        let session = super::antidup::relogin(&h, admitted).await?;
        let replacement = FreshAdmissionStore::from_root(h.root.clone())
            .current_session(session)
            .await?;
        let actor = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .remove_terminal_session(stale.game_session_id, deps.actor)
                .map_err(debug)?;
            let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, session, replacement.current_character_lease())
                .map_err(debug)?;
            actor
        };
        deps.initialize_player(&owner, actor, session).await;
        admitted.game_session_id = session;
        admitted.runtime_actor = Some(actor);
        admitted.item_fence = crate::gameplay_transport::item_fence_of(replacement);
        admitted
            .controller
            .as_mut()
            .ok_or("successor controller")?
            .transport = replacement
            .current_transport()
            .ok_or("successor transport")?;
        admitted.continuity = SessionContinuity {
            selected_capabilities: stale.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        };

        ledger.lock().map_err(|_| "Platform ledger")?.malformed = false;
        request.purchase_request_id = id(231);
        if browse {
            let page = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                category: "useful-things.prey".into(),
                page_cursor: String::new(),
            })
            .map_err(debug)?;
            ledger.lock().map_err(|_| "Platform ledger")?.fail_balance = true;
            let command = [(wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE, page.clone())];
            let reply = serve(&owner, &mut admitted, &command).await?;
            assert_eq!(reply, [(CommandStatus::Rejected, Vec::new())]);
            let delivered: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_prey_expansions",
            ).fetch_one(&h.pool).await?;
            assert_eq!(delivered, 0);
            ledger.lock().map_err(|_| "Platform ledger")?.fail_balance = false;
            for _ in 0..2 {
                let result = serve(
                    &owner,
                    &mut admitted,
                    &[(wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE, page.clone())],
                )
                .await?;
                assert_eq!(result[0].0, CommandStatus::Accepted);
                let page = wire::decode_catalogue_page(&result[0].1).map_err(debug)?;
                assert!(page.offers.iter().all(|offer| offer.offer_key != EXPANSION));
            }
        } else {
            let result = purchase(&owner, &mut admitted, command(&request)?).await?;
            assert_eq!(result.code, wire::StorePurchaseCode::Accepted);
            assert_eq!(result.order_id, Some(id(121)));
            assert_eq!(result.operation_id, Some(id(101)));
            assert_eq!(
                purchase(&owner, &mut admitted, command(&request)?).await?,
                result
            );
        }
        let effect = if offer == SLOT {
            "SELECT count(*) FROM game_account_prey_unlocks WHERE target=3 AND store_operation_id IS NOT NULL"
        } else {
            "SELECT count(*) FROM game_character_prey_expansions"
        };
        assert_eq!(count(&h, effect).await?, 1);
        assert_eq!(
            count(&h, "SELECT count(*) FROM store_purchase_requests").await?,
            if browse { 1 } else { 2 }
        );
        assert_eq!(
            count(
                &h,
                if offer == SLOT {
                    "SELECT count(*) FROM game_store_service_decisions WHERE outcome='COMMITTED'"
                } else {
                    "SELECT count(*) FROM store_delivery_receipts"
                }
            )
            .await?,
            1
        );
        assert_eq!(
            count(
                &h,
                if offer == SLOT {
                    "SELECT count(*) FROM game_store_service_receipts"
                } else {
                    "SELECT count(*) FROM store_receipt_outbox"
                }
            )
            .await?,
            1
        );
        {
            let platform = ledger.lock().map_err(|_| "Platform ledger")?;
            assert_eq!(platform.purchases, if browse { 1 } else { 2 });
            assert_eq!(platform.debits, [price]);
            assert_eq!(platform.balance, price);
            // Replaying a committed delivery uses the local receipt; only the
            // original delivery publishes it to Platform.
            assert_eq!(platform.receipts, 1);
            assert!(platform.answers.contains_key(&uuid(&id(230))));
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn count(h: &Harness, statement: &'static str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(statement).fetch_one(&h.pool).await?)
}

fn command(request: &wire::StorePurchaseRequest) -> TestResult<(u32, Vec<u8>)> {
    Ok((
        wire::COMMAND_TYPE_STORE_PURCHASE,
        wire::encode_purchase_request(request).map_err(debug)?,
    ))
}

fn quote(offer: &str) -> TestResult<(String, u64)> {
    let active = include_str!("../../../../../../rulesets/economy/store/platform-catalogue.json");
    let predecessors: Vec<String> = serde_json::from_str(include_str!(
        "../../../../../../rulesets/economy/store/platform-predecessors.json"
    ))?;
    for snapshot in std::iter::once(active).chain(predecessors.iter().map(String::as_str)) {
        let doc: serde_json::Value = serde_json::from_str(snapshot)?;
        let rows = doc["offers"].as_array().ok_or("Platform offers")?;
        if let Some(row) = rows
            .iter()
            .find(|row| row["offer_key"] == offer && row["purchasable"] == true)
        {
            let price = row["unit_price"]
                .as_str()
                .ok_or("Platform unit price")?
                .parse()?;
            return Ok((sha256(snapshot.as_bytes()), price));
        }
    }
    Err("missing Platform quote".into())
}
