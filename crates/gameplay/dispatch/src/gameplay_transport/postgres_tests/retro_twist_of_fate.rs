use super::fixture::{Harness, debug, id, run};
use super::hireling_store_fixtures::{FakePlatform, Ledger, purchase, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::npc_purchase::{PurchaseOutcome, PurchaseRefusal, PurchaseService};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};

const OFFER: &str = "store:blessing:twist_of_fate";

#[test]
fn f3s_retro_worlds_refuse_twist_of_fate_in_store() -> TestResult {
    retro_scenarios(false)
}

#[test]
fn f3s_retro_worlds_refuse_twist_of_fate_at_npc() -> TestResult {
    retro_scenarios(true)
}

fn retro_scenarios(npc: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("retro-twist-of-fate", move || {
        for world_type in [4_i16, 5] {
            scenario(world_type, npc)?;
        }
        Ok(())
    })
}

fn scenario(world_type: i16, npc: bool) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "retro_twist", true, false).await?;
        let result: TestResult = async {
            prepare_current_session(&h).await?;
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
                .bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'retro-twist-fixture')")
                .bind(id(42).as_slice()).bind(world_type).execute(&h.pool).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let mut owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            owner.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let account: sqlx::types::Uuid = sqlx::query_scalar("SELECT account_id FROM game_character_roots")
                .fetch_one(&h.pool).await?;
            admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();

            if npc {
                use super::atelier_fixtures::fixture as atelier;
                atelier::eligible(&h.pool).await?;
                let mut request = atelier::prepare(&h).await?;
                // A previously held blessing satisfies Twist's ordinary prerequisite.
                let mut seed = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
                sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES(encode($1,'hex')::uuid,'oteryn:blessing.the_spiritual_shielding','fixture')")
                    .bind(id(41).as_slice()).execute(&mut *seed).await?;
                seed.commit().await?;
                let fence = owner.current_quest_fence(admitted.game_session_id).await
                    .map_err(|()| "quest fence")?.ok_or("active session")?;
                request.command = CommandRef::new(admitted.game_session_id, CommandId::new(99).map_err(debug)?);
                request.account = *account.as_bytes();
                request.npc_key = "oteryn:npc.quentin".into();
                request.service = PurchaseService::Blessing("oteryn:service.blessing.twist_of_fate".into());
                let gate = SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone()));
                let outcome = owner.revision_sequencer.acquire(fence.character_id).await
                    .commit_npc_purchase(&h.root, &authority, &h.node, fence, request, &gate).await
                    .map_err(debug)?;
                assert!(matches!(outcome, PurchaseOutcome::Refused(PurchaseRefusal::NotEligible)), "{outcome:?}");
                assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns").fetch_one(&h.pool).await?, 0);
            } else {
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(admitted.game_session_id).await?;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    &[OfferedCapability { id: wire::CAPABILITY_STORE_V1, requires: &[] }],
                    &[wire::CAPABILITY_STORE_V1],
                ).ok_or("Store capability")?;
                let ledger = Arc::new(Mutex::new(Ledger {
                    balance: 25,
                    world: uuid(admitted.world_id.as_bytes()),
                    ..Ledger::default()
                }));
                owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
                    Box::new(FakePlatform(ledger.clone())),
                    "oteryn-game/store-consumer".into(),
                ))));
                let page = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                    category: "consumables.blessings".into(),
                    page_cursor: String::new(),
                }).map_err(debug)?;
                let (status, bytes) = serve(&owner, &mut admitted, (wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE, page)).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let page = wire::decode_catalogue_page(&bytes).map_err(debug)?;
                let result = purchase(&owner, &mut admitted, (wire::COMMAND_TYPE_STORE_PURCHASE,
                    wire::encode_purchase_request(&wire::StorePurchaseRequest {
                        purchase_request_id: id(79),
                        offer_key: OFFER.into(),
                        catalog_revision: page.catalog_revision,
                        price: 8,
                        currency: "TIBIA_COIN".into(),
                        requested_name: None,
                    }).map_err(debug)?,
                )).await?;
                assert_eq!(result.code, wire::StorePurchaseCode::OfferUnavailable);
                assert!(page.offers.iter().all(|offer| offer.offer_key != OFFER));
                assert_eq!(ledger.lock().map_err(|_| "ledger")?.calls, 0);
                assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM store_delivery_receipts").fetch_one(&h.pool).await?, 0);
            }
            Ok(())
        }.await;
        let clean = h.cleanup().await;
        result?;
        clean
    })
}
