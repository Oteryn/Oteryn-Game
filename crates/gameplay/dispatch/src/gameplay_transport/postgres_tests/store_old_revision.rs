//! Orders paid under the catalogue before the services. The session that repeats one
//! after a restart of Game delivers it once: the buyer gets no stale quote and pays once.
#![allow(clippy::expect_used)]

use super::fixture::{Harness, debug, id};
use super::store_fixtures::{FakePlatform, Ledger, purchase, serve, sha256, uuid};
use super::store_service_fixtures::{CHARACTER, buyer, case};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::store::StoreCharacterService;
use crate::gameplay_transport::StorePurchaseMode;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::store::platform_document;
use crate::native_admission_source::store::{PurchaseResult, PurchaseStoreOffer, StoreClient};
use oteryn_gameplay_economy::store as rules;
use oteryn_protocol_oteryn::{CommandStatus, prey, store as wire};
use serde_json::json;
use std::sync::{Arc, Mutex};

const CAPABILITIES: [u32; 3] = [
    wire::CAPABILITY_STORE_V1,
    wire::CAPABILITY_NAME_INPUT_V1,
    prey::CAPABILITY_PREY_V1,
];
const NAME: &str = "Aldric Vale";

/// One order. `{c}`, `{a}`, `{w}` and `{p}` are the Character, the account, the World
/// and the purchase.
struct Order {
    offer: &'static str,
    /// Game kept the answer of Platform before it stopped.
    answered: bool,
    reservation: &'static str,
    /// The value that the delivery changes.
    state: &'static str,
    before: &'static str,
    after: &'static str,
}

const SPARK: &str = "SELECT coalesce(sum(copies),0)::text FROM game_character_store_blessing_copies
     WHERE character_id='{c}' AND blessing_key='oteryn:blessing.the_spark_of_the_phoenix'";

/// The services of the Character come last: they change its revision.
const ORDERS: [Order; 7] = [
    Order {
        offer: "store:blessing:the_spark_of_the_phoenix",
        answered: false,
        reservation: "",
        state: SPARK,
        before: "0",
        after: "1",
    },
    Order {
        offer: "store:blessing:the_spark_of_the_phoenix",
        answered: true,
        reservation: "",
        state: SPARK,
        before: "1",
        after: "2",
    },
    Order {
        offer: "store:blessing:twist_of_fate",
        answered: false,
        reservation: "",
        state: "SELECT coalesce(sum(copies),0)::text FROM game_character_store_blessing_copies
                WHERE character_id='{c}' AND blessing_key='oteryn:blessing.twist_of_fate'",
        before: "0",
        after: "1",
    },
    Order {
        offer: "store:charm-expansion",
        answered: false,
        reservation: "INSERT INTO game_charm_expansion_purchases
                          (character_id,purchase_id,world_id) VALUES ('{c}','{p}','{w}')",
        state: "SELECT count(*)::text FROM game_character_charm_expansions
                WHERE character_id='{c}'",
        before: "0",
        after: "1",
    },
    Order {
        offer: "store:permanent-prey-slot",
        answered: false,
        reservation: "INSERT INTO game_prey_expansion_purchases
                          (character_id,purchase_id,world_id,slot_account_id)
                      VALUES ('{c}','{p}','{w}','{a}')",
        state: "SELECT count(*)::text FROM game_account_prey_unlocks
                WHERE account_id='{a}' AND world_id='{w}' AND target=3
                  AND unlock_kind='PREY_SLOT_PERMANENT'",
        before: "0",
        after: "1",
    },
    Order {
        offer: "store:character-sex-change",
        answered: false,
        reservation: "INSERT INTO game_store_character_service_reservations
                          (purchase_request_id,character_id,world_id,old_sex,new_sex)
                      VALUES ('{p}','{c}','{w}',2,1)",
        state: "SELECT sex::text FROM game_character_roots WHERE character_id='{c}'",
        before: "2",
        after: "1",
    },
    Order {
        offer: wire::CHARACTER_NAME_CHANGE_OFFER,
        answered: false,
        reservation: "INSERT INTO game_store_character_service_reservations
                          (purchase_request_id,character_id,world_id,requested_name)
                      VALUES ('{p}','{c}','{w}','Aldric Vale')",
        state: "SELECT (name='Aldric Vale')::text FROM game_character_roots
                WHERE character_id='{c}'",
        before: "false",
        after: "true",
    },
];

/// The last catalogue that sold the services as COSMETIC units.
fn old_revision() -> TestResult<String> {
    let documents: Vec<String> = serde_json::from_str(include_str!(
        "../../../../../../rulesets/economy/store/platform-predecessors.json"
    ))?;
    for document in documents.iter().rev() {
        let catalogue: serde_json::Value = serde_json::from_str(document)?;
        let spark = catalogue["offers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|offer| offer["offer_key"] == ORDERS[0].offer)
            .ok_or("blessing offer")?;
        if spark["units"][0]["unit_kind"] == "COSMETIC" {
            return Ok(sha256(document.as_bytes()));
        }
    }
    Err("no catalogue before the services".into())
}

/// What the journal binds of a plain purchase.
fn quote_digest(
    seed: u8,
    account: [u8; 16],
    offer: &str,
    revision: &str,
    price: u64,
) -> TestResult<[u8; 32]> {
    Ok(rules::PurchaseStoreOffer {
        purchase_request_id: rules::PurchaseRequestId::from_bytes(id(seed)).map_err(debug)?,
        account_id: crate::domain::AccountId::from_bytes(account).map_err(debug)?,
        character_id: crate::domain::CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
        offer_key: offer.into(),
        catalog_revision: revision.into(),
        price,
        currency: rules::CurrencyKind::TibiaCoin,
    }
    .binding_digest())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    super::daily_reward_fixtures::epoch(h, 1).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    // The historical fixture root has no sex; the sex change order needs one. The authority
    // opens first: its creation check binds the stored sex to the creation receipt.
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("UPDATE game_character_roots SET sex=2 WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(CHARACTER).as_slice())
        .execute(&mut *seed)
        .await?;
    seed.commit().await?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let room = pin.qualified_room().clone();
    let (channel_pin, _, _, _) = pin.into_channel_parts();
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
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
    let (account, world) = buyer(h).await?;
    admitted.controller.as_mut().ok_or("controller")?.account_id = account;
    let offered = CAPABILITIES.map(|id| OfferedCapability { id, requires: &[] });
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &CAPABILITIES).ok_or("Store capabilities")?;
    let ledger = Arc::new(Mutex::new(Ledger {
        balance: 5_000,
        world: uuid(&world),
        service_grants: true,
        ..Ledger::default()
    }));
    let platform = Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(FakePlatform(ledger.clone())),
        "oteryn-game/store-consumer".into(),
    )));
    owner.store = Some(platform.clone());
    assert!(owner.admit_prey(admitted).await);

    let revision = old_revision()?;
    let document = platform_document(&revision).ok_or("old catalogue")?;
    let offers = document["offers"].as_array().ok_or("offers")?;

    // Wildcards without a reservation: Platform refused them and it was released, or
    // the answer is still unknown.
    let offer = "store:prey-wildcards-5";
    let price = offers
        .iter()
        .find(|row| row["offer_key"] == offer)
        .and_then(|row| row["unit_price"].as_str())
        .ok_or("old wildcards")?
        .parse()?;
    for (seed, state, answer) in [
        (
            190,
            2,
            r#"convert_to('{"result":"INSUFFICIENT_BALANCE","order_id":null,"operation_ids":[]}','UTF8')"#,
        ),
        (191, 1, "NULL"),
    ] {
        let binding = sha256(&quote_digest(seed, account, offer, &revision, price)?);
        let mut tx = h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica;
             INSERT INTO store_purchase_requests
                 (purchase_request_id,account_id,character_id,binding_digest,state,answer,
                  created_at,checkout_world_id)
             VALUES ('{}','{}','{}','\\x{binding}',{state},{answer},
                     statement_timestamp()-interval '1 hour','{}');",
            uuid(&id(seed)),
            uuid(&account),
            uuid(&id(CHARACTER)),
            uuid(&world)
        )))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let payload = wire::encode_purchase_request(&wire::StorePurchaseRequest {
            purchase_request_id: id(seed),
            offer_key: offer.into(),
            catalog_revision: revision.clone(),
            price,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        })
        .map_err(debug)?;
        for _ in 0..2 {
            let command = (wire::COMMAND_TYPE_STORE_PURCHASE, payload.clone());
            if state == 2 {
                let result = purchase(&owner, &mut admitted, command).await?;
                assert_eq!(result.code, wire::StorePurchaseCode::InsufficientBalance);
            } else {
                let reply = serve(&owner, &mut admitted, &[command]).await?;
                assert!(
                    reply
                        .iter()
                        .all(|(status, _)| *status == CommandStatus::Rejected),
                    "an open purchase got a final answer: {reply:?}"
                );
            }
        }
    }
    assert_eq!(ledger.lock().map_err(|_| "ledger")?.purchases, 0);

    let mut prices = Vec::new();
    for (seed, order) in (200_u8..).zip(&ORDERS) {
        let label = format!("{} answered={}", order.offer, order.answered);
        let row = offers
            .iter()
            .find(|row| row["offer_key"] == order.offer)
            .ok_or("old offer")?;
        assert_eq!(row["units"][0]["unit_kind"], "COSMETIC", "{label}");
        let price: u64 = row["unit_price"].as_str().ok_or("price")?.parse()?;
        prices.push(price);
        let (p, a, c, w) = (
            uuid(&id(seed)),
            uuid(&account),
            uuid(&id(CHARACTER)),
            uuid(&world),
        );
        let fill = |sql: &str| {
            sql.replace("{p}", &p)
                .replace("{a}", &a)
                .replace("{c}", &c)
                .replace("{w}", &w)
        };

        // Platform took the price, then Game stopped.
        let paid = platform
            .lock()
            .await
            .purchase(
                &PurchaseStoreOffer {
                    purchase_request_id: p.clone(),
                    account_id: a.clone(),
                    character_id: c.clone(),
                    world_id: w.clone(),
                    offer_key: order.offer.into(),
                    catalog_revision: revision.clone(),
                    unit_price: price.to_string(),
                    quantity: 1,
                    currency: "COINS".into(),
                },
                "COSMETIC",
            )
            .await
            .map_err(debug)?;
        let PurchaseResult::Accepted {
            order_id,
            operation_ids,
        } = paid
        else {
            return Err(format!("Platform refused {label}").into());
        };
        let [operation] = operation_ids.as_slice() else {
            return Err(format!("operations of {label}").into());
        };
        let quote = quote_digest(seed, account, order.offer, &revision, price)?;
        let service = match order.offer {
            wire::CHARACTER_NAME_CHANGE_OFFER => Some(StoreCharacterService::Rename(NAME.into())),
            crate::durability::store::CHARACTER_SEX_CHANGE_OFFER => {
                Some(StoreCharacterService::SexChange)
            }
            _ => None,
        };
        let binding = sha256(&match service {
            Some(service) => service.purchase_binding(&quote).ok_or("binding")?,
            None => quote.to_vec(),
        });
        let (state, answer, history) = if order.answered {
            let answer = json!({
                "result": "ACCEPTED", "order_id": order_id, "operation_ids": operation_ids,
            });
            let history = format!(
                "INSERT INTO game_store_purchase_history
                     (purchase_request_id,account_id,character_id,order_id,offer_key,
                      catalog_revision,price,currency,purchased_at_ms)
                 VALUES ('{p}','{a}','{c}','{order_id}','{}','{revision}',{price},'TIBIA_COIN',1);",
                order.offer
            );
            (2, format!("convert_to('{answer}','UTF8')"), history)
        } else {
            (1, "NULL".into(), String::new())
        };
        let mut tx = h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica;
             INSERT INTO store_purchase_requests
                 (purchase_request_id,account_id,character_id,binding_digest,state,answer,
                  created_at,checkout_world_id)
             VALUES ('{p}','{a}','{c}','\\x{binding}',{state},{answer},
                     statement_timestamp()-interval '1 hour','{w}');
             {history}
             {}",
            fill(order.reservation)
        )))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        let text = async |sql: &str| -> TestResult<String> {
            Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(fill(sql)))
                .fetch_one(&h.pool)
                .await?)
        };
        assert_eq!(text(order.state).await?, order.before, "{label}");
        let payload = wire::encode_purchase_request(&wire::StorePurchaseRequest {
            purchase_request_id: id(seed),
            offer_key: order.offer.into(),
            catalog_revision: revision.clone(),
            price,
            currency: "TIBIA_COIN".into(),
            requested_name: (order.offer == wire::CHARACTER_NAME_CHANGE_OFFER)
                .then(|| NAME.to_owned()),
        })
        .map_err(debug)?;
        for _ in 0..2 {
            let command = (wire::COMMAND_TYPE_STORE_PURCHASE, payload.clone());
            let result = purchase(&owner, &mut admitted, command).await?;
            assert_eq!(result.code, wire::StorePurchaseCode::Accepted, "{label}");
            assert_eq!(
                (
                    result.order_id.as_ref().map(uuid),
                    result.operation_id.as_ref().map(uuid),
                ),
                (Some(order_id.clone()), Some(operation.clone())),
                "{label}"
            );
            assert_eq!(text(order.state).await?, order.after, "{label}");
            let receipts = format!(
                "SELECT count(*)::text FROM store_delivery_receipts WHERE operation_id='{operation}'"
            );
            assert_eq!(text(&receipts).await?, "1", "{label}");
        }
        let ledger = ledger.lock().map_err(|_| "ledger")?;
        assert_eq!(ledger.debits, prices, "{label}");
        assert_eq!(ledger.receipts, prices.len(), "{label}");
    }
    let decisions: i64 = sqlx::query_scalar("SELECT count(*) FROM game_store_service_decisions")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(decisions, 0);
    eprintln!("STORE_OLD_REVISION_CASE_COMPLETED");
    Ok(())
}

#[test]
fn store_old_revision_orders_are_delivered_after_a_restart() -> TestResult {
    case("store_old_revision", exercise)
}
