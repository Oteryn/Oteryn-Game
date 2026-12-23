//! S4: Platform purchase -> durable Inbox -> backpack -> depot -> successor admission.
use super::super::store_fixtures::{FakePlatform, Ledger as StoreLedger, uuid};
use super::*;
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store as wire;
use std::sync::Mutex;

#[test]
fn s4_store_inbox_inventory_depot_replay_and_relogin() -> TestResult {
    timed("s4-store", scenario)
}

fn scenario() -> TestResult {
    world_scenario!("xmech_s4", |h,
                                 request,
                                 seal,
                                 authority,
                                 world_id,
                                 native,
                                 world,
                                 cells,
                                 room,
                                 pin,
                                 deps,
                                 actor,
                                 session,
                                 owner,
                                 fence,
                                 admitted| {
        let platform = Arc::new(Mutex::new(StoreLedger {
            balance: 60,
            world: uuid(admitted.world_id.as_bytes()),
            advertise_claims: true,
            ..StoreLedger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(platform.clone())),
            "oteryn-game/store-consumer".into(),
        ))));
        let account: Vec<u8> = sqlx::query_scalar("SELECT decode(replace(account_id::text,'-',''),'hex') FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        let mut controller = admitted.controller.ok_or("controller")?;
        controller.account_id = account.as_slice().try_into()?;
        admitted.controller = Some(controller);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &[crate::gameplay_transport::capabilities::OfferedCapability {
                id: wire::CAPABILITY_STORE_V1,
                requires: &[],
            }],
            &[wire::CAPABILITY_STORE_V1],
        )
        .ok_or("Store capability")?;
        let purchase = wire::encode_purchase_request(&wire::StorePurchaseRequest {
            purchase_request_id: id(62),
            offer_key: "store:exercise-sword".into(),
            catalog_revision: crate::gameplay_transport::store::active_catalogue_revision()
                .into(),
            price: 25,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        })
        .map_err(debug)?;
        let result = exchange(
            &owner,
            &mut admitted,
            wire::COMMAND_TYPE_STORE_PURCHASE,
            &purchase,
        )
        .await?;
        assert_eq!(result.0, oteryn_protocol_oteryn::CommandStatus::Accepted);
        assert_eq!(
            wire::decode_purchase_result(&result.1).map_err(debug)?.code,
            wire::StorePurchaseCode::Accepted
        );
        assert_eq!(
            count(&h, "SELECT count(*) FROM store_delivery_receipts").await?,
            1
        );
        let item: Vec<u8> = sqlx::query_scalar("SELECT decode(replace(item_instance_id::text,'-',''),'hex') FROM game_item_character_inbox_locations").fetch_one(&h.pool).await?;
        let item: [u8; 16] = item.as_slice().try_into()?;
        assert_eq!(count(&h,"SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i28552' AND quantity=1 AND lifecycle=1").await?,1);
        let bought = snapshot(&h).await?;
        {
            let p = platform.lock().map_err(|_| "Platform ledger")?;
            assert_eq!((p.purchases, p.balance, p.receipts), (1, 35, 1));
        }
        assert_eq!(
            exchange(
                &owner,
                &mut admitted,
                wire::COMMAND_TYPE_STORE_PURCHASE,
                &purchase
            )
            .await?,
            result
        );
        assert_eq!(snapshot(&h).await?, bought);
        {
            let p = platform.lock().map_err(|_| "Platform ledger")?;
            assert_eq!(
                (p.purchases, p.balance, p.receipts),
                (1, 35, 1),
                "a retained delivery must not charge or publish again"
            );
        }
        publish_pvp_field_policy(&h, fence.runtime_scope).await?;
        at_locker(&mut owner, admitted).await?;
        let retrieve = oteryn_protocol_oteryn::depot_search::Request::Retrieve {
            client_id: 28552,
            all: true,
        };
        // An unclaimed Store delivery leaves the Inbox only through its CLAIM.
        let unclaimed = owner
            .depot_search_command(actor, admitted, 70, retrieve)
            .await;
        assert_eq!(
            (unclaimed.outcome, unclaimed.retrieved),
            (oteryn_protocol_oteryn::depot_search::Outcome::NotFound, 0)
        );
        let claim = wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
            fulfilment_unit_id: uuid(&id(101)),
        })
        .map_err(debug)?;
        let claimed = exchange(
            &owner,
            &mut admitted,
            wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
            &claim,
        )
        .await?;
        assert_eq!(claimed.0, oteryn_protocol_oteryn::CommandStatus::Accepted);
        assert_eq!(
            wire::decode_claim_receipt(&claimed.1)
                .map_err(debug)?
                .result,
            wire::StoreClaimCode::Committed
        );
        assert_eq!(
            count(
                &h,
                "SELECT count(*) FROM game_item_character_inbox_locations"
            )
            .await?,
            0
        );
        let inventory = ledger(&h).await?;
        assert!(
            inventory
                .backpack
                .iter()
                .any(|(_, q, i)| *i == item && *q == 1)
        );
        let moved_state = snapshot(&h).await?;
        assert_eq!(
            exchange(
                &owner,
                &mut admitted,
                wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
                &claim
            )
            .await?,
            claimed
        );
        assert_eq!(snapshot(&h).await?, moved_state);
        // XMECH-E2E-1 GAP: all enabled Store item products have UNKNOWN equipment
        // semantics (rulesets/economy/store/catalogue.json and native Item policies).
        // Delivery and retrieval above are exercised; only equip/hotkey lacks a valid input.
        let policy = native
            .item_policy("oteryn:item.tibia.i28552", "definition-r1")
            .ok_or("exercise sword policy")?;
        assert!(!matches!(
            policy.record().semantics.equipment,
            crate::content::ReferenceItemField::Known(_)
        ));
        deposit(&h, &owner, admitted, item, 71).await?;
        let next = logout_relogin(&h, &mut owner, admitted).await?;
        let page = owner
            .depot(
                next.runtime_actor.ok_or("next actor")?,
                command(next, 1),
                DepotIntent {
                    town: Some(0),
                    box_number: DEPOT_BOX,
                    page: 0,
                    action: DepotAction::Browse,
                },
                None,
            )
            .await
            .ok_or("depot reload")?;
        assert_eq!(page.reply.entries.len(), 1);
        assert_eq!(page.reply.entries[0].count, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        drop(request);
        h.cleanup().await
    })
}
