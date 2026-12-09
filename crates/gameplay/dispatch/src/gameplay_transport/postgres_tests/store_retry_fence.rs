//! The ordinary Store retry link commits only under the buyer's current session generation.

use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{FakePlatform, Ledger, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex as SyncMutex};

const FIELD_SURGEON: &str = "store:outfit:field-surgeon";

/// An abandoned coin cosmetic confirmation is linked to a new request id under the
/// fence the retry path read; the session is replaced before the link commits. The
/// link is refused and writes no retry journal or link row.
#[test]
fn store_cosmetic_retry_link_is_refused_after_the_session_is_replaced() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-retry-fence", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness = Harness::create_appearance(admin, "store_retry_fence").await?;
        let ledger = Arc::new(SyncMutex::new(Ledger {
            balance: 1000,
            world: uuid(&id(42)),
            ..Ledger::default()
        }));
        let platform = StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        );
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

        // Abandon the first confirmation before Platform debits it.
        ledger.lock().map_err(|_| "ledger")?.fail_before_debit = true;
        let first = serve(&owner, &mut admitted, &[command(&request)?]).await?;
        assert!(first.is_empty(),
            "uncertain purchase must withhold its result"
        );
        ledger.lock().map_err(|_| "ledger")?.fail_before_debit = false;

        // The retry path holds the gameplay fence it read before linking; the buyer's
        // session is replaced before the link commits.
        let fence = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current character fence")?;
        let binding = oteryn_gameplay_economy::store::PurchaseStoreOffer {
            purchase_request_id: oteryn_gameplay_economy::store::PurchaseRequestId::from_bytes(
                id(81,
            ))
            .map_err(debug)?,
            account_id: crate::domain::AccountId::from_bytes(account_id).map_err(debug)?,
            character_id: fence.character_id,
            offer_key: request.offer_key.clone(),
            catalog_revision: request.catalog_revision.clone(),
            price: request.price,
            currency: oteryn_gameplay_economy::store::CurrencyKind::TibiaCoin,
        };
        let retry = crate::durability::store::PurchaseRequest {
            purchase_request_id: id(81),
            account_id,
            character_id: *fence.character_id.as_bytes(),
            binding: binding.binding_digest().into(),
        };
        let original: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM store_purchase_requests WHERE purchase_request_id=encode($1,'hex')::uuid AND state=1",
        )
        .bind(request.purchase_request_id.as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(original, 1, "the abandoned confirmation stays retained");
        super::antidup::relogin(&harness, admitted).await?;
        let linked = owner
            .root
            .record_store_purchase_retry(
                owner.character,
                owner.holder,
                fence,
                retry,
                request.purchase_request_id,
                *admitted.world_id.as_bytes(),
            )
            .await;
        assert!(
            matches!(
                linked,
                Err(crate::durability::store::StoreDurabilityError::AuthorityRejected)
            ),
            "stale session linked a retry: {linked:?}"
        );
        let links: i64 = sqlx::query_scalar("SELECT count(*) FROM game_store_purchase_retries")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(links, 0);
        let journals: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM store_purchase_requests WHERE purchase_request_id=encode($1,'hex')::uuid",
        )
        .bind(id(81).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(journals, 0);
        assert!(ledger.lock().map_err(|_| "ledger")?.debits.is_empty());
        eprintln!("store_retry_fence: stale link refused, no rows");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
