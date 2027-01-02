//! Every service offer of the packaged catalogue: the worker takes one unit back,
//! refuses one, delivers one and keeps the delivered one from a refund. The next one
//! meets the own rule of its offer. Platform refunds exactly what was not delivered.
#![allow(clippy::expect_used)]

use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::store_fixtures::{sha256, uuid};
use super::store_service_fixtures::{CHARACTER, Platform, buyer, case, revision};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::store::{HirelingStoreAction, StoreCharacterService};
use crate::gameplay_transport::run_store_receipt_outbox;
use crate::gameplay_transport::store::platform_document;
use oteryn_gameplay_economy::store as rules;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const HIRELING: u8 = 130;

/// What the purchase of one unit leaves behind next to its journal and history.
struct Purchase {
    custom: Custom,
    /// `{e}` is a number of this sale alone.
    reservation: String,
}

enum Custom {
    None,
    Hireling(HirelingStoreAction),
    Character(StoreCharacterService),
}

/// The value of `Offer::state` after a delivery.
enum After {
    Is(&'static str),
    More(i64),
}

/// A refusal by the own rule of the offer. The one that every offer has is an
/// account that closes between the purchase and the delivery.
struct OwnRule {
    purchase: Purchase,
    /// `{s}` in `restore` is the state before `prepare`.
    prepare: &'static str,
    restore: &'static str,
    code: &'static str,
}

struct Offer {
    key: String,
    grant: String,
    price: u64,
    /// The value that a delivery changes in the tables of the game.
    state: String,
    after: After,
    purchase: Purchase,
    /// `None`: the offer has no such rule and every further unit is delivered.
    own_rule: Option<OwnRule>,
}

fn plain(reservation: &str) -> Purchase {
    Purchase {
        custom: Custom::None,
        reservation: reservation.into(),
    }
}

fn service(kind: &str, amount: i64, epoch: &str) -> Purchase {
    plain(&format!(
        "INSERT INTO game_store_service_purchases
             (purchase_id,account_id,world_id,kind,amount,character_id,reset_epoch,blessing_keys)
         VALUES ('{{p}}','{{a}}','{{w}}','{kind}',{amount},'{{c}}',{epoch},'{{}}')"
    ))
}

fn hireling(action: HirelingStoreAction) -> TestResult<Purchase> {
    let bytes: String = serde_json::to_vec(&action)?
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let columns = match &action {
        HirelingStoreAction::Unlock { entitlement_id } => {
            format!("2,{entitlement_id},NULL,NULL")
        }
        HirelingStoreAction::Rename { hireling_id, name } => {
            format!("3,NULL,'{}','{name}'", uuid(hireling_id))
        }
        HirelingStoreAction::SexChange { hireling_id } => {
            format!("4,NULL,'{}',NULL", uuid(hireling_id))
        }
        HirelingStoreAction::Hire { .. } => return Err("a hire is an item".into()),
    };
    Ok(Purchase {
        custom: Custom::Hireling(action),
        reservation: format!(
            "INSERT INTO game_hireling_store_reservations
                 (purchase_request_id,character_id,action,kind,entitlement_id,hireling_id,
                  reserved_name,state)
             VALUES ('{{p}}','{{c}}','\\x{bytes}',{columns},1)"
        ),
    })
}

fn character(service: StoreCharacterService) -> Purchase {
    let values = match &service {
        StoreCharacterService::Rename(name) => format!("'{name}',NULL,NULL"),
        // The Character of the fixture has the sex 2.
        StoreCharacterService::SexChange => "NULL,2,1".into(),
    };
    Purchase {
        custom: Custom::Character(service),
        reservation: format!(
            "INSERT INTO game_store_character_service_reservations
                 (purchase_request_id,character_id,world_id,requested_name,old_sex,new_sex)
             VALUES ('{{p}}','{{c}}','{{w}}',{values})"
        ),
    }
}

/// The buyer already has what the offer sells.
fn owned(purchase: Purchase, restore: &'static str) -> OwnRule {
    OwnRule {
        purchase,
        prepare: "",
        restore,
        code: "STORE_SERVICE_ALREADY_OWNED",
    }
}

/// A hireling that stands in a house keeps its name and look.
fn placed(purchase: Purchase) -> OwnRule {
    OwnRule {
        purchase,
        prepare: "UPDATE game_house_hirelings SET active=true,house_key='store-offers'",
        restore: "UPDATE game_house_hirelings SET active=false,house_key=NULL",
        code: "STORE_SERVICE_TARGET_INELIGIBLE",
    }
}

type Effect = (String, After, Purchase, Option<OwnRule>);

fn hireling_offer(source: u16) -> TestResult<Effect> {
    let hireling_id = id(HIRELING);
    Ok(match source {
        1001..=1004 | 2001..=2009 => {
            let unlock = || {
                hireling(HirelingStoreAction::Unlock {
                    entitlement_id: source,
                })
            };
            (
                format!(
                    "SELECT count(*)::text FROM game_hireling_entitlements
                     WHERE character_id='{{c}}' AND entitlement_id={source}"
                ),
                After::More(1),
                unlock()?,
                Some(owned(unlock()?, "")),
            )
        }
        25437 => (
            "SELECT sex||':'||look_type FROM game_house_hirelings".into(),
            After::Is("2:1107"),
            hireling(HirelingStoreAction::SexChange { hireling_id })?,
            Some(placed(hireling(HirelingStoreAction::SexChange {
                hireling_id,
            })?)),
        ),
        25438 => {
            let rename = |name: &str| {
                hireling(HirelingStoreAction::Rename {
                    hireling_id,
                    name: name.into(),
                })
            };
            (
                "SELECT name FROM game_house_hirelings".into(),
                After::Is("Alex"),
                rename("Alex")?,
                Some(placed(rename("Morgan")?)),
            )
        }
        _ => return Err(format!("no case for the hireling offer {source}").into()),
    })
}

/// How to buy an offer and where its effect shows. An offer without a case here
/// fails the test.
fn effect(key: &str, grant: &str) -> TestResult<Effect> {
    if let Some(blessing) = grant.strip_prefix("store-blessing:") {
        return Ok((
            format!(
                "SELECT coalesce(sum(copies),0)::text FROM game_character_store_blessing_copies
                 WHERE character_id='{{c}}' AND blessing_key='{blessing}'"
            ),
            After::More(1),
            plain(""),
            // A Character may hold any number of copies.
            None,
        ));
    }
    if let Some(count) = key.strip_prefix("store:prey-wildcards-") {
        let count = count.parse()?;
        let pack = || service("PREY_WILDCARDS", count, "NULL");
        return Ok((
            "SELECT coalesce(sum(balance),0)::text FROM game_account_prey_wildcards
             WHERE account_id='{a}' AND world_id='{w}'"
                .into(),
            After::More(count),
            pack(),
            Some(OwnRule {
                purchase: pack(),
                prepare: "UPDATE game_account_prey_wildcards SET balance=50",
                restore: "UPDATE game_account_prey_wildcards SET balance={s}",
                code: "STORE_SERVICE_LIMIT_REACHED",
            }),
        ));
    }
    if let Some(tier) = key.strip_prefix("store:xp-boost-") {
        let boost = || TestResult::Ok(service("XP_BOOST", tier.parse()?, "{e}"));
        return Ok((
            format!(
                "SELECT count(*)::text FROM game_store_hunting_xp_boosts b
                 JOIN game_store_service_purchases p USING (operation_id)
                 WHERE b.character_id='{{c}}' AND b.remaining_minutes=60 AND p.amount={tier}"
            ),
            After::More(1),
            boost()?,
            Some(owned(
                boost()?,
                "UPDATE game_store_hunting_xp_boosts SET remaining_minutes=0",
            )),
        ));
    }
    if let Some(source) = key.strip_prefix("store:hireling:") {
        return hireling_offer(source.parse()?);
    }
    Ok(match key {
        "store:charm-expansion" => (
            "SELECT count(*)::text FROM game_character_charm_expansions WHERE character_id='{c}'"
                .into(),
            After::More(1),
            plain(
                "INSERT INTO game_charm_expansion_purchases (character_id,purchase_id,world_id)
                 VALUES ('{c}','{p}','{w}')",
            ),
            // The one row of the Character belongs to the delivered purchase.
            Some(owned(plain(""), "")),
        ),
        "store:permanent-prey-slot" => (
            "SELECT count(*)::text FROM game_account_prey_unlocks
             WHERE account_id='{a}' AND world_id='{w}' AND unlock_kind='PREY_SLOT_PERMANENT'
               AND target=3"
                .into(),
            After::More(1),
            plain(
                "INSERT INTO game_prey_expansion_purchases
                     (character_id,purchase_id,world_id,slot_account_id)
                 VALUES ('{c}','{p}','{w}','{a}')",
            ),
            Some(owned(plain(""), "")),
        ),
        "store:character-name-change" => (
            "SELECT name FROM game_character_roots WHERE character_id='{c}'".into(),
            After::Is("Decided Hero"),
            character(StoreCharacterService::Rename("Decided Hero".into())),
            Some(OwnRule {
                purchase: character(StoreCharacterService::Rename("Taken Name".into())),
                prepare: "INSERT INTO game_character_name_reservations
                              (name_key,naming_policy_revision,character_id,reserved_at)
                          VALUES ('takenname',1,'{c}',0)",
                restore: "DELETE FROM game_character_name_reservations WHERE name_key='takenname'",
                code: "STORE_SERVICE_NAME_UNAVAILABLE",
            }),
        ),
        "store:character-sex-change" => (
            "SELECT sex::text FROM game_character_roots WHERE character_id='{c}'".into(),
            After::Is("1"),
            character(StoreCharacterService::SexChange),
            // This purchase was confirmed before the delivered one changed the sex.
            Some(OwnRule {
                purchase: character(StoreCharacterService::SexChange),
                prepare: "",
                restore: "",
                code: "STORE_SERVICE_TARGET_INELIGIBLE",
            }),
        ),
        _ => return Err(format!("no case for the service offer {key}").into()),
    })
}

/// The newest replaced catalogue. Orders bought under it are still open after the switch.
fn replaced_revision() -> TestResult<String> {
    let documents: Vec<String> = serde_json::from_str(include_str!(
        "../../../../../../rulesets/economy/store/platform-predecessors.json"
    ))?;
    Ok(sha256(documents.last().ok_or("predecessor")?.as_bytes()))
}

/// The service offers of one catalogue.
fn offers(revision: &str) -> TestResult<Vec<Offer>> {
    let document = platform_document(revision).ok_or("known catalogue")?;
    let mut offers = Vec::new();
    for offer in document["offers"].as_array().ok_or("offers")? {
        let units = offer["units"].as_array().ok_or("units")?;
        if units.iter().all(|unit| unit["unit_kind"] != "SERVICE") {
            continue;
        }
        let [unit] = units.as_slice() else {
            return Err(format!("{} is not one service", offer["offer_key"]).into());
        };
        let key = offer["offer_key"].as_str().ok_or("offer key")?;
        let grant = unit["grant_key"].as_str().ok_or("grant key")?;
        let (state, after, purchase, own_rule) = effect(key, grant)?;
        offers.push(Offer {
            key: key.into(),
            grant: grant.into(),
            price: offer["unit_price"].as_str().ok_or("price")?.parse()?,
            state,
            after,
            purchase,
            own_rule,
        });
    }
    Ok(offers)
}

#[test]
fn store_service_offers_all_have_a_case() -> TestResult {
    for revision in [revision().to_owned(), replaced_revision()?] {
        let offers = offers(&revision)?;
        assert!(!offers.is_empty());
        let keys: BTreeSet<_> = offers.iter().map(|offer| &offer.key).collect();
        assert_eq!(keys.len(), offers.len());
    }
    Ok(())
}

struct Shop<'a, 'f, 's> {
    h: &'a Harness,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
    platform: Platform,
    /// The catalogue that the orders were bought under.
    revision: String,
    account: [u8; 16],
    world: [u8; 16],
    /// The result code of every operation that the worker had to settle.
    settled: BTreeMap<String, &'static str>,
}

/// One bought unit. Its ids derive from its number.
struct Sale<'a> {
    offer: &'a Offer,
    number: u16,
}

impl Sale<'_> {
    fn id(&self, role: u8) -> [u8; 16] {
        let mut id = id(140 + role);
        id[9..11].copy_from_slice(&self.number.to_be_bytes());
        id
    }

    fn purchase(&self) -> String {
        uuid(&self.id(0))
    }

    fn operation(&self) -> String {
        uuid(&self.id(1))
    }

    fn refund(&self) -> String {
        uuid(&self.id(4))
    }
}

impl Shop<'_, '_, '_> {
    fn intent(&self, sale: &Sale<'_>) -> Value {
        json!({
            "contract_version": 1, "operation_kind": "DELIVER",
            "issuer_authority": "OTERYN_PLATFORM_STORE_AUTHORITY",
            "source_revision": (u32::from(sale.number) * 2).to_string(),
            "operation_id": sale.operation(), "order_id": uuid(&sale.id(2)),
            "purchase_request_id": sale.purchase(), "entitlement_id": uuid(&sale.id(3)),
            "account_id": uuid(&self.account), "character_id": uuid(&id(CHARACTER)),
            "world_id": uuid(&self.world), "product_id": "oteryn.store.character_service",
            "product_version": "1", "unit_kind": "SERVICE", "catalog_revision": self.revision,
            "offer_key": sale.offer.key, "grant_key": sale.offer.grant, "grant_revision": "1",
            "quantity": 1, "issued_at_source": "1792756810", "audience": "OTERYN_GAME_STORE",
        })
    }

    fn refund_intent(&self, sale: &Sale<'_>) -> Value {
        json!({
            "contract_version": 1, "operation_kind": "REVOKE_UNCLAIMED",
            "issuer_authority": "OTERYN_PLATFORM_STORE_AUTHORITY",
            "source_revision": (u32::from(sale.number) * 2 + 1).to_string(),
            "operation_id": sale.refund(), "delivery_operation_id": sale.operation(),
            "entitlement_id": uuid(&sale.id(3)), "account_id": uuid(&self.account),
            "product_id": "oteryn.store.character_service", "product_version": "1",
            "unit_kind": "SERVICE", "reversal_reason": "REFUND",
            "issued_at_source": "1792756811", "audience": "OTERYN_GAME_STORE",
        })
    }

    fn fill(&self, sql: &str) -> String {
        sql.replace("{c}", &uuid(&id(CHARACTER)))
            .replace("{a}", &uuid(&self.account))
            .replace("{w}", &uuid(&self.world))
    }

    async fn text(&self, sql: &str) -> TestResult<String> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(self.fill(sql)))
            .fetch_one(&self.h.pool)
            .await?)
    }

    /// Write rows whose own writers are proven elsewhere.
    async fn force(&self, sql: &str) -> TestResult {
        if sql.is_empty() {
            return Ok(());
        }
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(self.fill(sql)))
            .execute(&mut *tx)
            .await?;
        Ok(tx.commit().await?)
    }

    /// The journal, history and reservation of a confirmed purchase.
    async fn buy(&self, sale: &Sale<'_>, purchase: &Purchase) -> TestResult {
        let quote: Vec<u8> = rules::PurchaseStoreOffer {
            purchase_request_id: rules::PurchaseRequestId::from_bytes(sale.id(0)).map_err(debug)?,
            account_id: crate::domain::AccountId::from_bytes(self.account).map_err(debug)?,
            character_id: crate::domain::CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
            offer_key: sale.offer.key.clone(),
            catalog_revision: self.revision.clone(),
            price: sale.offer.price,
            currency: rules::CurrencyKind::TibiaCoin,
        }
        .binding_digest()
        .into();
        let binding = match &purchase.custom {
            Custom::None => Some(quote),
            Custom::Hireling(action) => action.purchase_binding(&quote),
            Custom::Character(service) => service.purchase_binding(&quote),
        };
        let binding = sha256(&binding.ok_or("purchase binding")?);
        let order = uuid(&sale.id(2));
        let answer = json!({
            "result": "ACCEPTED", "order_id": order, "operation_ids": [sale.operation()],
        });
        let Offer { key, price, .. } = sale.offer;
        self.force(
            &format!(
                "INSERT INTO store_purchase_requests
                     (purchase_request_id,account_id,character_id,binding_digest,state,answer,
                      created_at)
                 VALUES ('{{p}}','{{a}}','{{c}}','\\x{binding}',2,
                         convert_to('{answer}','UTF8'),statement_timestamp()-interval '1 hour');
                 INSERT INTO game_store_purchase_history
                     (purchase_request_id,account_id,character_id,order_id,offer_key,
                      catalog_revision,price,currency,purchased_at_ms)
                 VALUES ('{{p}}','{{a}}','{{c}}','{order}','{key}','{revision}',{price},
                         'TIBIA_COIN',1);
                 {reservation}",
                revision = self.revision,
                reservation = purchase.reservation,
            )
            .replace("{p}", &sale.purchase())
            .replace("{e}", &sale.number.to_string()),
        )
        .await
    }

    /// Whether the purchase still holds anything back.
    async fn reserved(&self, sale: &Sale<'_>) -> TestResult<bool> {
        let p = sale.purchase();
        let rows = self
            .text(&format!(
                "SELECT ((SELECT count(*) FROM game_store_service_purchases
                              WHERE purchase_id='{p}' AND operation_id IS NULL)
                       + (SELECT count(*) FROM game_charm_expansion_purchases
                              WHERE purchase_id='{p}')
                       + (SELECT count(*) FROM game_prey_expansion_purchases
                              WHERE purchase_id='{p}')
                       + (SELECT count(*) FROM game_hireling_store_reservations
                              WHERE purchase_request_id='{p}' AND state=1)
                       + (SELECT count(*) FROM game_store_character_service_reservations
                              WHERE purchase_request_id='{p}' AND state=1))::text"
            ))
            .await?;
        Ok(rows != "0")
    }

    /// Whether the game has a delivery row of this sale.
    async fn delivered(&self, sale: &Sale<'_>) -> TestResult<bool> {
        let rows = self
            .text(&format!(
                "SELECT count(*)::text FROM store_delivery_receipts WHERE operation_id='{}'",
                sale.operation()
            ))
            .await?;
        Ok(rows != "0")
    }

    /// Whether Platform holds the receipts of these operations and the worker knows.
    async fn acknowledged(&self, operations: &BTreeSet<String>) -> TestResult<bool> {
        let held = self.platform.receipts();
        if !operations
            .iter()
            .all(|operation| held.iter().any(|(id, _)| id == operation))
        {
            return Ok(false);
        }
        let ids: Vec<_> = operations.iter().map(|id| format!("'{id}'")).collect();
        let rows = self
            .text(&format!(
                "SELECT count(*)::text FROM game_store_service_receipts
                 WHERE acknowledged_at IS NOT NULL AND operation_id IN ({})",
                ids.join(",")
            ))
            .await?;
        Ok(rows == operations.len().to_string())
    }

    /// Run the production worker until it settled `results` and nothing else.
    async fn work(&mut self, listed: Vec<Value>, results: &[(String, &'static str)]) -> TestResult {
        self.platform.0.lock().expect("script").listed = listed;
        let operations = results.iter().map(|(id, _)| id.clone()).collect();
        let settled = async {
            while !self.acknowledged(&operations).await? {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            TestResult::Ok(())
        };
        tokio::select! {
            () = run_store_receipt_outbox(&self.h.root, self.authority, self.platform.client()) => {
                return Err("Store worker exited".into());
            }
            result = tokio::time::timeout(Duration::from_secs(20), settled) => {
                result.map_err(|_| {
                    format!("not settled: {results:?}, held: {:?}", self.platform.receipts())
                })??;
            }
        }
        self.settled.extend(results.iter().cloned());
        let held = self.platform.receipts();
        assert_eq!(held.len(), self.settled.len());
        for (operation, code) in held {
            let operation = operation.as_str().ok_or("operation")?;
            assert_eq!(
                self.settled.get(operation),
                Some(&code.as_str().ok_or("code")?)
            );
        }
        Ok(())
    }

    /// Four units of one offer: taken back, refused, delivered and refused by its own
    /// rule, or delivered again without one.
    async fn sell(&mut self, offer: &Offer, first: u16) -> TestResult {
        let [returned, closed, kept, last] = [0, 1, 2, 3].map(|sale| Sale {
            offer,
            number: first + sale,
        });
        self.platform.0.lock().expect("script").unlisted = [&returned, &closed, &kept, &last]
            .map(|sale| self.intent(sale))
            .into();
        let reserves = !offer.purchase.reservation.is_empty();
        let before = self.text(&offer.state).await?;

        // Platform takes back a unit that was not delivered.
        self.buy(&returned, &offer.purchase).await?;
        assert_eq!(self.reserved(&returned).await?, reserves);
        self.work(
            vec![self.refund_intent(&returned)],
            &[(returned.refund(), "STORE_OK")],
        )
        .await?;
        assert!(!self.reserved(&returned).await?);

        // The account closes before the delivery. Nothing holds the closure back
        // for an undelivered service.
        self.buy(&closed, &offer.purchase).await?;
        assert_eq!(self.reserved(&closed).await?, reserves);
        self.force(&format!(
            "INSERT INTO game_account_closures
                 (account_id,termination_id,close_operation_id,lifecycle_generation,
                  close_generation,state,recovery_generation,closed_at)
             VALUES ('{{a}}','{}','{}',1,1,'CLOSING',1,1)",
            uuid(&closed.id(5)),
            uuid(&closed.id(6))
        ))
        .await?;
        self.work(
            vec![self.intent(&closed)],
            &[
                (returned.operation(), "STORE_LINE_REVOKED"),
                (closed.operation(), "STORE_SERVICE_TARGET_INELIGIBLE"),
            ],
        )
        .await?;
        self.force("DELETE FROM game_account_closures").await?;
        for sale in [&returned, &closed] {
            assert!(!self.reserved(sale).await?);
            assert!(!self.delivered(sale).await?);
        }
        assert_eq!(self.text(&offer.state).await?, before);

        // The refused unit is refunded and the next one delivered.
        self.buy(&kept, &offer.purchase).await?;
        self.work(
            vec![self.refund_intent(&closed), self.intent(&kept)],
            &[
                (closed.refund(), "STORE_OK"),
                (kept.operation(), "STORE_OK"),
            ],
        )
        .await?;
        assert!(self.delivered(&kept).await?);
        let after = self.text(&offer.state).await?;
        assert_ne!(after, before);
        match offer.after {
            After::Is(state) => assert_eq!(after, state),
            After::More(count) => {
                assert_eq!(after.parse::<i64>()?, before.parse::<i64>()? + count);
            }
        }

        // The buyer keeps the delivered unit. A last one meets the rule of its offer.
        let rule = offer.own_rule.as_ref();
        if let Some(rule) = rule {
            self.force(rule.prepare).await?;
        }
        self.buy(&last, rule.map_or(&offer.purchase, |rule| &rule.purchase))
            .await?;
        let state = self.text(&offer.state).await?;
        self.work(
            vec![self.refund_intent(&kept), self.intent(&last)],
            &[
                (kept.refund(), "STORE_LINE_ALREADY_CLAIMED"),
                (last.operation(), rule.map_or("STORE_OK", |rule| rule.code)),
            ],
        )
        .await?;
        let end = self.text(&offer.state).await?;
        assert!(self.delivered(&kept).await?);
        assert_eq!(self.delivered(&last).await?, rule.is_none());
        assert!(!self.reserved(&last).await?);
        if let Some(rule) = rule {
            assert_eq!(end, state);
            self.force(&rule.restore.replace("{s}", &after)).await?;
        } else {
            let After::More(count) = offer.after else {
                return Err("a further unit adds nothing".into());
            };
            assert_eq!(end.parse::<i64>()?, state.parse::<i64>()? + count);
        }

        // Every unit is either delivered or refunded, and never both.
        for (sale, code) in [
            (&returned, Some("STORE_OK")),
            (&closed, Some("STORE_SERVICE_TARGET_INELIGIBLE")),
            (&kept, None),
            (&last, rule.map(|rule| rule.code)),
        ] {
            assert_eq!(self.delivered(sale).await?, code.is_none());
            let script = self.platform.0.lock().expect("script");
            let refund = script.refunds.get(&sale.operation());
            assert_eq!(refund.map(String::as_str), code);
        }
        Ok(())
    }
}

async fn every_offer(h: &Harness) -> TestResult {
    let revision = revision();
    sell_all(h, revision, offers(revision)?).await
}

/// One offer of each way to reserve, under the catalogue before the active one.
async fn replaced_catalogue(h: &Harness) -> TestResult {
    let revision = replaced_revision()?;
    let mut offers = offers(&revision)?;
    let keys = [
        "store:blessing:the_spark_of_the_phoenix",
        "store:character-name-change",
        "store:permanent-prey-slot",
        "store:prey-wildcards-5",
    ];
    offers.retain(|offer| keys.contains(&offer.key.as_str()));
    assert_eq!(offers.len(), keys.len());
    sell_all(h, &revision, offers).await
}

async fn sell_all(h: &Harness, revision: &str, offers: Vec<Offer>) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (account, world) = buyer(h).await?;
    let mut shop = Shop {
        h,
        authority: &authority,
        platform: Platform::default(),
        revision: revision.into(),
        account,
        world,
        settled: BTreeMap::new(),
    };
    // The hireling that the hireling offers change waits in its lamp.
    shop.force(&format!(
        "INSERT INTO game_house_hirelings
             (hireling_id,world_id,owner_character_id,name,sex,look_type,active,house_key,
              x,y,floor,lamp_item_instance_id)
         VALUES ('{}','{{w}}','{{c}}','Old Name',1,1108,false,NULL,100,100,-7,'{}')",
        uuid(&id(HIRELING)),
        uuid(&id(HIRELING + 1))
    ))
    .await?;
    // The sex change offer starts from the sex that its reservation names.
    shop.force("UPDATE game_character_roots SET sex=2 WHERE character_id='{c}'")
        .await?;
    for (offer, first) in offers.iter().zip((1..).step_by(4)) {
        shop.sell(offer, first)
            .await
            .map_err(|error| format!("{}: {error}", offer.key))?;
        eprintln!("STORE_SERVICE_OFFER_COMPLETED {}", offer.key);
    }
    Ok(())
}

#[test]
fn store_service_offers_deliver_refuse_and_refund() -> TestResult {
    case("store_service_offers", every_offer)
}

#[test]
fn store_service_orders_of_the_replaced_catalogue_are_settled() -> TestResult {
    case("store_replaced_catalogue", replaced_catalogue)
}
