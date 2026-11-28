use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{FakePlatform, Ledger, purchase, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{CommandStatus, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex};

const OFFER: &str = "store:prey-list-expansion";
// Tibia Wiki, Permanent Prey Slot, revision 711474.
const GLOBAL_PRICE: u64 = 900;

#[test]
fn prey_store_publishes_global_price_and_delivers_permanent_unlock_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("prey-store-purchase", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "prey_store_purchase", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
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
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            deps.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?;
        let account: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(current.character_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(current.item_fence());
        admitted
            .controller
            .as_mut()
            .ok_or("controller binding")?
            .account_id = account.try_into().map_err(|_| "account UUID length")?;
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: GLOBAL_PRICE * 2,
            world: uuid(admitted.world_id.as_bytes()),
            enforce_active_import: true,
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
        .ok_or("Store capability")?;

        let page_request = wire::StoreCatalogueRequest {
            category: "useful-things.prey".into(),
            page_cursor: String::new(),
        };
        let results = serve(
            &owner,
            &mut admitted,
            &[(
                wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
                wire::encode_catalogue_request(&page_request).map_err(debug)?,
            )],
        )
        .await?;
        let [(status, payload)] = results.as_slice() else {
            return Err("expected one Store catalogue result".into());
        };
        assert_eq!(*status, CommandStatus::Accepted);
        let page = wire::decode_catalogue_page(payload).map_err(debug)?;
        let quote = page
            .offers
            .into_iter()
            .find(|offer| offer.offer_key == OFFER)
            .ok_or("native Store did not publish Prey List Expansion")?;
        assert_eq!(quote.price, GLOBAL_PRICE);
        assert_eq!(quote.currency, "TIBIA_COIN");

        let mut request = wire::StorePurchaseRequest {
            purchase_request_id: id(230),
            offer_key: quote.offer_key,
            catalog_revision: page.catalog_revision,
            price: quote.price,
            currency: quote.currency,
        };
        let command = |request: &wire::StorePurchaseRequest| {
            wire::encode_purchase_request(request)
                .map(|bytes| (wire::COMMAND_TYPE_STORE_PURCHASE, bytes))
                .map_err(debug)
        };
        let accepted = purchase(&owner, &mut admitted, command(&request)?).await?;
        assert_eq!(accepted.code, wire::StorePurchaseCode::Accepted);
        let operation_id = accepted.operation_id.ok_or("delivery operation id")?;
        assert!(
            owner
                .root
                .prey_list_expansion_owned(owner.character, current.character_id)
                .await
                .map_err(debug)?
        );
        assert_eq!(
            purchase(&owner, &mut admitted, command(&request)?).await?,
            accepted
        );
        request.purchase_request_id = id(231);
        let duplicate = purchase(&owner, &mut admitted, command(&request)?).await?;
        assert_eq!(duplicate.code, wire::StorePurchaseCode::OfferUnavailable);
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM store_delivery_receipts WHERE operation_id = encode($1,'hex')::uuid AND character_id = encode($2,'hex')::uuid AND entitlement_key = 'prey-list-expansion' AND item_instance_id IS NULL",
        )
        .bind(operation_id.as_slice())
        .bind(current.character_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipts, 1);
        {
            let ledger = ledger.lock().map_err(|_| "Platform ledger poisoned")?;
            assert_eq!(ledger.purchases, 1);
            assert_eq!(ledger.debits, [GLOBAL_PRICE]);
            assert!(ledger.receipts > 0);
        }
        eprintln!("E10-PRICE POSTGRES_CASE_COMPLETED prey-store-purchase");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
