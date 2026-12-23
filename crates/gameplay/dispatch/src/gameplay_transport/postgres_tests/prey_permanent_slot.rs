use super::store_fixtures::{FakePlatform, Ledger, purchase, serve, uuid};
use super::*;
use crate::gameplay_transport::StorePurchaseMode;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{CommandStatus, prey, store};
use std::sync::{Arc, Mutex};

#[test]
fn permanent_prey_slot_store_purchase_unlocks_real_third_slot_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("permanent-prey-slot", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "permanent_prey_slot", true, false).await?;
        prepare_current_session(&h).await?;
        super::daily_reward_fixtures::epoch(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin, room, crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        deps.initialize(&owner).await;
        owner.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner, admitted.game_session_id, false,
        ).await.ok_or("current character fence")?;
        admitted.item_fence = Some(current.item_fence());
        let formula = owner.active_generation.and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula()).ok_or("training formula")?;
        let choice = crate::gameplay_transport::vocation_choice::vocation_choice_request(
            crate::durability::character_build::BuildOccurrence::from_bytes(id(94)).map_err(debug)?,
            crate::durability::character_build::DurableBuildState::default(),
            "monk", formula, None,
        ).map_err(debug)?;
        owner.revision_sequencer.acquire(current.character_id).await.commit_build(
            owner.root, owner.character, owner.holder, current, choice, formula, None,
        ).await.map_err(debug)?;

        let account: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        ).bind(current.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        let account: [u8; 16] = account.try_into().map_err(|_| "account UUID length")?;
        admitted.controller.as_mut().ok_or("controller")?.account_id = account;
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 1_800,
            world: uuid(world.as_bytes()),
            enforce_active_import: true,
            ..Ledger::default()
        }));
        owner.store_purchases = StorePurchaseMode::Enabled;
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        ))));
        let store_offered = crate::gameplay_transport::store::with_store_offer(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES, true,
        );
        let base = crate::gameplay_transport::daily_reward::offered(store_offered, true);
        let offered = crate::gameplay_transport::prey::offered(&base, true);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &offered, &[1, 6, prey::CAPABILITY_PREY_V1, store::CAPABILITY_STORE_V1, 182],
        ).ok_or("Store and Prey capabilities")?;
        assert!(owner.admit_prey(admitted).await);

        let prey_command = |request: &prey::Request| {
            prey::encode_request(request)
                .map(|bytes| (prey::COMMAND_TYPE_PREY, bytes)).map_err(debug)
        };
        let select = prey_command(&prey::Request::Select { slot: 3, index: 1 })?;
        let before = serve(&owner, &mut admitted, std::slice::from_ref(&select)).await?;
        assert_eq!(before[0].0, CommandStatus::Rejected);
        let page = store::encode_catalogue_request(&store::StoreCatalogueRequest {
            category: "useful-things.prey".into(),
            page_cursor: String::new(),
        }).map_err(debug)?;
        let rows = serve(&owner, &mut admitted, &[(store::COMMAND_TYPE_STORE_CATALOGUE_PAGE, page)]).await?;
        assert_eq!(rows[0].0, CommandStatus::Accepted);
        let page = store::decode_catalogue_page(&rows[0].1).map_err(debug)?;
        let offer = page.offers.into_iter().find(|row| row.offer_key == "store:permanent-prey-slot")
            .ok_or("Permanent Prey Slot catalogue quote")?;
        assert_eq!(offer.price, 900);
        let mut request = store::StorePurchaseRequest {
            purchase_request_id: id(230),
            offer_key: offer.offer_key,
            catalog_revision: page.catalog_revision,
            price: offer.price,
            currency: offer.currency,
            requested_name: None,
        };
        let store_command = |request: &store::StorePurchaseRequest| {
            store::encode_purchase_request(request)
                .map(|bytes| (store::COMMAND_TYPE_STORE_PURCHASE, bytes)).map_err(debug)
        };
        let bought = purchase(&owner, &mut admitted, store_command(&request)?).await?;
        assert_eq!(bought.code, store::StorePurchaseCode::Accepted);
        assert_eq!(ledger.lock().map_err(|_| "Platform ledger")?.receipts, 1);

        let selected = serve(&owner, &mut admitted, &[select]).await?;
        assert_eq!(selected[0].0, CommandStatus::Accepted);
        let active = prey::decode_reply(&selected[0].1).map_err(debug)?;
        assert_eq!(active.slots[2].state, 2);
        assert!(!active.slots[2].selected.is_empty());
        assert!(!active.expansion_owned);

        assert_eq!(purchase(&owner, &mut admitted, store_command(&request)?).await?, bought);
        request.purchase_request_id = id(231);
        let duplicate = purchase(&owner, &mut admitted, store_command(&request)?).await?;
        assert_eq!(duplicate.code, store::StorePurchaseCode::OfferUnavailable);
        {
            let ledger = ledger.lock().map_err(|_| "Platform ledger")?;
            assert_eq!(ledger.purchases, 1);
            assert_eq!(ledger.debits, [900]);
            assert_eq!(
                ledger.receipts, 1,
                "request replay returns the retained result without republishing delivery"
            );
        }
        let operation = bought.operation_id.ok_or("accepted Store operation")?;
        let proof: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_account_prey_unlocks u
              JOIN game_store_service_decisions s ON s.operation_id = u.store_operation_id
              JOIN game_store_service_receipts o USING (operation_id)
              WHERE s.outcome='COMMITTED' AND u.account_id=encode($1,'hex')::uuid AND u.world_id=encode($2,'hex')::uuid
                AND u.unlock_kind='PREY_SLOT_PERMANENT' AND u.target=3
                AND s.operation_id=encode($3,'hex')::uuid AND s.purchase_request_id=encode($4,'hex')::uuid)"
        ).bind(account.as_slice()).bind(world.as_bytes().as_slice()).bind(operation.as_slice())
            .bind(id(230).as_slice()).fetch_one(&h.pool).await?;
        assert!(proof);

        // The slot belongs to the account in this World. Move its claimer out of the
        // World (as a World transfer does); the account's character here keeps it.
        let query = prey_command(&prey::Request::Query)?;
        let kept = serve(&owner, &mut admitted, std::slice::from_ref(&query)).await?;
        assert_eq!(kept[0].0, CommandStatus::Accepted);
        let kept = prey::decode_reply(&kept[0].1).map_err(debug)?;
        let columns: String = sqlx::query_scalar(
            "SELECT string_agg(quote_ident(column_name), ',' ORDER BY ordinal_position)
             FROM information_schema.columns
             WHERE table_schema=current_schema() AND table_name='game_character_roots'
               AND is_generated='NEVER' AND column_name NOT IN ('character_id','world_id','name')",
        ).fetch_one(&h.pool).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
        // Column names come from the catalogue, not from input.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "WITH moved AS (
                 INSERT INTO game_character_roots (character_id,world_id,name,{columns})
                 SELECT uuidv7(),uuidv7(),'Moved Claimer',{columns}
                 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
                 RETURNING character_id
             )
             UPDATE game_account_prey_unlocks SET claiming_character_id=(SELECT character_id FROM moved)
             WHERE account_id=encode($2,'hex')::uuid AND world_id=encode($3,'hex')::uuid
               AND unlock_kind='PREY_SLOT_PERMANENT'",
        ))).bind(current.character_id.as_bytes().as_slice()).bind(account.as_slice())
            .bind(world.as_bytes().as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let after = serve(&owner, &mut admitted, std::slice::from_ref(&query)).await?;
        assert_eq!(after[0].0, CommandStatus::Accepted);
        let after = prey::decode_reply(&after[0].1).map_err(debug)?;
        assert_eq!(format!("{:?}", after.slots), format!("{:?}", kept.slots));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
