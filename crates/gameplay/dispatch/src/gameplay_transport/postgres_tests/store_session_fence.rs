//! A Store purchase writes its reservation, answer and clean-up only under the buyer's
//! current session, and an uncertain v2 Prey reservation settles from its own journal.

use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{
    FakePlatform, Ledger, purchase_request, recover_store_result, serve, sha256, uuid,
};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::store::{PurchaseRequest, StoreDurabilityError};
use crate::foundation::{CommandId, CommandRef, CommandStatus};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::store::{STORE_REDISPATCH_PROBE, StoreRedispatchProbe};
use crate::native_admission_source::descriptor::Operation;
use crate::native_admission_source::store::{
    StoreClient, StoreTransport, TransportFailure, prey_v2,
};
use oteryn_gameplay_economy::store as rules;
use oteryn_protocol_oteryn::store as wire;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as SyncMutex};

const FIELD_SURGEON: &str = "store:outfit:field-surgeon";
const WILDCARD: &str = "store:prey-wildcard";

/// The v2 Prey peer: it accepts every purchase and counts the requests.
#[derive(Clone, Default)]
struct PreyPeer(Arc<AtomicUsize>);

impl StoreTransport for PreyPeer {
    fn exchange<'a>(
        &'a mut self,
        operation: Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
    > {
        let answer = if operation == Operation::StorePreyV2(prey_v2::Route::Purchase) {
            self.0.fetch_add(1, Ordering::SeqCst);
            serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|request| {
                    Some(format!(
                        concat!(
                            r#"{{"contract_version":2,"purchase_request_id":"{}","request_digest":"{}","#,
                            r#""result":"ACCEPTED","order_id":"{}","currency":"COINS","total_price":"{}","#,
                            r#""available_after":"100","units":[{{"unit_kind":"PREY_WILDCARD","#,
                            r#""entitlement_id":"{}","delivery_operation_id":"{}"}}],"decided_at":"1792756802"}}"#,
                        ),
                        request["purchase_request_id"].as_str()?,
                        sha256(body.as_bytes()),
                        uuid(&id(120)),
                        request["unit_price"].as_str()?,
                        uuid(&id(121)),
                        uuid(&id(122)),
                    ))
                })
                .map(String::into_bytes)
                .ok_or(TransportFailure::InvalidResponse)
        } else {
            Err(TransportFailure::Unavailable)
        };
        Box::pin(async move { answer })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Case {
    LostReservation,
    ReplacedReservation,
    ReplacedAnswer,
}

fn case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || scenario(case))
}

/// The COMMIT answer of a v2 Prey reservation is lost. The purchase has no ordinary Store
/// journal; recovery reads the v2 one and finishes it with one Platform request.
#[test]
fn store_prey_v2_lost_reservation_ack_settles_from_its_own_journal() -> TestResult {
    case("store-prey-v2-lost-ack", Case::LostReservation)
}

/// A replaced session neither opens a v2 Prey reservation nor continues an unanswered one.
#[test]
fn store_prey_v2_reservation_is_refused_after_the_session_is_replaced() -> TestResult {
    case("store-prey-v2-fence", Case::ReplacedReservation)
}

/// The session is replaced while Platform answers an ordinary purchase. The old connection
/// keeps no answer or history, opens no further checkout and releases no reservation.
#[test]
fn store_ordinary_answer_is_refused_after_the_session_is_replaced() -> TestResult {
    case("store-answer-fence", Case::ReplacedAnswer)
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let harness = Harness::create_appearance(admin, "store_session_fence").await?;
        let ledger = Arc::new(SyncMutex::new(Ledger {
            balance: 1000,
            world: uuid(&id(42)),
            ..Ledger::default()
        }));
        let peer = PreyPeer::default();
        let platform = StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        )
        .with_prey_v2(Some(prey_v2::Client::new(
            Box::new(peer.clone()),
            "oteryn-game/store-consumer".into(),
            uuid(&id(42)),
            true,
        )));
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (controller, _pin) =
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
        let account: String =
            sqlx::query_scalar("SELECT replace(account_id::text,'-','') FROM game_character_roots")
                .fetch_one(&harness.pool)
                .await?;
        let mut account_id = [0; 16];
        for (index, byte) in account_id.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&account[index * 2..index * 2 + 2], 16)?;
        }
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("fence")?);
        let mut controller_binding = admitted.controller.ok_or("controller")?;
        controller_binding.account_id = account_id;
        admitted.controller = Some(controller_binding);
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(platform)));
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_STORE_V1, 479],
        )
        .ok_or("Store history selection")?;

        let fence = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current character fence")?;

        match case {
            Case::LostReservation => {
                let (_, v2) = crate::gameplay_transport::store::prey_store_price_list_pair(true)
                    .ok_or("v2 price list")?;
                let (kind, bytes) = purchase_request(90, WILDCARD, 10)?;
                let mut request = wire::decode_purchase_request(&bytes).map_err(debug)?;
                request.catalog_revision = sha256(&v2);
                let command = (
                    kind,
                    wire::encode_purchase_request(&request).map_err(debug)?,
                );
                let reference = CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
                );
                let (replies, injected) = crate::durability::with_store_commit_ack_loss(serve(
                    &owner,
                    &mut admitted,
                    std::slice::from_ref(&command),
                ))
                .await;
                assert!(injected, "the fault reached the reservation COMMIT");
                assert!(replies?.is_empty());
                assert_eq!(peer.0.load(Ordering::SeqCst), 0);
                super::maintain_authority_ready(&owner).await;
                let bytes = recover_store_result(&owner, &mut admitted, reference).await?;
                let result = wire::decode_purchase_result(&bytes).map_err(debug)?;
                assert_eq!(result.code, wire::StorePurchaseCode::Accepted);
                assert_eq!(result.operation_id, Some(id(122)));
                assert_eq!(peer.0.load(Ordering::SeqCst), 1);
                let answered: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_store_prey_purchases WHERE answer IS NOT NULL",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(answered, 1);
            }
            Case::ReplacedReservation => {
                let account = uuid(&account_id);
                let reserve = |seed: u8, session| {
                    owner.root.reserve_prey_store_v2_purchase(
                        owner.character,
                        session,
                        account.clone(),
                        uuid(&id(seed)),
                        vec![seed],
                        true,
                    )
                };
                let session = Some((owner.holder, fence));
                // Twice: the current session opens and continues the reservation.
                for _ in 0..2 {
                    assert_eq!(reserve(90, session).await.map_err(debug)?, Some(None));
                }
                super::antidup::relogin(&harness, admitted).await?;
                for (seed, session) in [(90, session), (90, None), (91, session)] {
                    let refused = reserve(seed, session).await;
                    assert!(
                        matches!(refused, Err(StoreDurabilityError::AuthorityRejected)),
                        "{seed}: {refused:?}"
                    );
                }
                let rows: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_store_prey_purchases")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(rows, 1);
            }
            Case::ReplacedAnswer => {
                let pages = serve(
                    &owner,
                    &mut admitted,
                    &[(
                        183,
                        wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                            category: "cosmetics.outfits".into(),
                            page_cursor: String::new(),
                        })
                        .map_err(debug)?,
                    )],
                )
                .await?;
                assert_eq!(pages[0].0, CommandStatus::Accepted);
                let page = wire::decode_catalogue_page(&pages[0].1).map_err(debug)?;
                let offer = page
                    .offers
                    .iter()
                    .find(|o| o.offer_key == FIELD_SURGEON)
                    .ok_or("Field Surgeon")?;
                let request = wire::StorePurchaseRequest {
                    purchase_request_id: id(80),
                    offer_key: offer.offer_key.clone(),
                    catalog_revision: page.catalog_revision.clone(),
                    price: offer.price,
                    currency: "TIBIA_COIN".into(),
                    requested_name: None,
                };
                let command = |request: &wire::StorePurchaseRequest| -> TestResult<_> {
                    Ok((185, wire::encode_purchase_request(request).map_err(debug)?))
                };
                let original = admitted;
                let probe = Arc::new(StoreRedispatchProbe::default());
                probe.continue_fence.notify_one();
                probe.continue_refused.notify_one();
                let purchase = [command(&request)?];
                let (replies, replaced) = tokio::join!(
                    STORE_REDISPATCH_PROBE
                        .scope(probe.clone(), serve(&owner, &mut admitted, &purchase),),
                    async {
                        probe.answer_issued.notified().await;
                        let replaced = super::antidup::relogin(&harness, original).await;
                        probe.continue_answer.notify_one();
                        replaced
                    },
                );
                replaced?;
                assert!(
                    replies?.is_empty(),
                    "the debit is not settled for the old session"
                );
                assert_eq!(ledger.lock().map_err(|_| "ledger")?.debits, [offer.price]);
                let rows: (i64, i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM store_purchase_requests WHERE state=1),
                            (SELECT count(*) FROM store_purchase_requests WHERE state=2),
                            (SELECT count(*) FROM game_store_purchase_history)",
                )
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(rows, (1, 0, 0));

                let journal = |seed: u8| -> TestResult<PurchaseRequest> {
                    let binding = rules::PurchaseStoreOffer {
                        purchase_request_id: rules::PurchaseRequestId::from_bytes(id(seed))
                            .map_err(debug)?,
                        account_id: crate::domain::AccountId::from_bytes(account_id)
                            .map_err(debug)?,
                        character_id: fence.character_id,
                        offer_key: request.offer_key.clone(),
                        catalog_revision: request.catalog_revision.clone(),
                        price: request.price,
                        currency: rules::CurrencyKind::TibiaCoin,
                    };
                    Ok(PurchaseRequest {
                        purchase_request_id: id(seed),
                        account_id,
                        character_id: *fence.character_id.as_bytes(),
                        binding: binding.binding_digest().into(),
                    })
                };
                let checkout = owner
                    .root
                    .record_purchase_checkout(
                        owner.character,
                        owner.holder,
                        fence,
                        journal(81)?,
                        *admitted.world_id.as_bytes(),
                    )
                    .await;
                assert!(
                    matches!(checkout, Err(StoreDurabilityError::AuthorityRejected)),
                    "{checkout:?}"
                );
                let cosmetic = owner
                    .root
                    .release_store_cosmetic(owner.character, owner.holder, fence, journal(80)?)
                    .await;
                assert!(
                    matches!(cosmetic, Err(StoreDurabilityError::AuthorityRejected)),
                    "{cosmetic:?}"
                );
                let service = owner
                    .root
                    .release_refused_store_service(
                        owner.character,
                        owner.holder,
                        fence,
                        journal(80)?,
                    )
                    .await;
                assert!(
                    matches!(service, Err(StoreDurabilityError::AuthorityRejected)),
                    "{service:?}"
                );
                let journals: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM store_purchase_requests")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(journals, 1);
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
