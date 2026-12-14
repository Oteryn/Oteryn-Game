use super::fixture::{Harness, debug, run};
use super::store_fixtures::{FakePlatform, Ledger, purchase, purchase_request, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_loop_move::DepotSearchRetrieval;
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex};

const SWORD: &str = "store:exercise-sword";
const SWORD_CLIENT_ID: u32 = 28552;

#[test]
fn depot_search_leaves_an_unclaimed_store_item_for_its_claim() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-unclaimed-depot-search", || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "store_unclaimed_search", true, false)
                    .await?;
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
            super::item_look_fixtures::seed_main_backpack(&harness, &[]).await?;

            let order = purchase(&owner, &mut admitted, purchase_request(80, SWORD, 25)?).await?;
            assert_eq!(order.code, wire::StorePurchaseCode::Accepted);
            let delivery = order.operation_id.ok_or("delivery")?;
            let unclaimed = "SELECT count(*) FROM game_item_character_inbox_locations x
                 JOIN store_delivery_receipts r USING (item_instance_id)
                 WHERE r.operation_id=encode($1,'hex')::uuid
                   AND NOT EXISTS (SELECT 1 FROM game_store_claim_operations c
                                   WHERE c.delivery_operation_id=r.operation_id)";
            let in_inbox = || {
                sqlx::query_scalar::<_, i64>(unclaimed)
                    .bind(delivery.as_slice())
                    .fetch_one(&harness.pool)
            };
            assert_eq!(in_inbox().await?, 1, "DELIVER mints the item into the Inbox");

            // Depot search must not move the delivery out of the Inbox without its CLAIM.
            let native = owner
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or("native Item content")?;
            let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
                .for_admission(&owner);
            let found = {
                let permit = owner.spell_lane.acquire().await.map_err(|_| "retrieval lane")?;
                let command = crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(100).map_err(debug)?,
                );
                harness
                    .root
                    .commit_depot_search_retrieval(
                        &permit,
                        owner.character,
                        owner.holder,
                        admitted.item_fence.ok_or("item fence")?,
                        command,
                        &weights,
                        SWORD_CLIENT_ID,
                        true,
                    )
                    .await?
                    .map_err(debug)?
            };
            assert_eq!(found, DepotSearchRetrieval::NotFound);
            assert_eq!(in_inbox().await?, 1, "the unclaimed delivery stays in the Inbox");

            let claim = (
                wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
                wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
                    fulfilment_unit_id: uuid(&delivery),
                })
                .map_err(debug)?,
            );
            let claimed = serve(&owner, &mut admitted, &[claim]).await?;
            let [(status, payload)] = claimed.as_slice() else {
                return Err("expected claim receipt".into());
            };
            assert_eq!(*status, CommandStatus::Accepted);
            assert_eq!(
                wire::decode_claim_receipt(payload).map_err(debug)?.result,
                wire::StoreClaimCode::Committed
            );
            assert_eq!(ledger.lock().map_err(debug)?.claims, 1, "the claim receipt is published");
            let inbox: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_item_character_inbox_locations")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(inbox, 0, "the claim moved the delivery out of the Inbox");
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await
        })
    })
}
