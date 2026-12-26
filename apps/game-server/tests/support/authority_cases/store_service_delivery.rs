//! The Store service decision through the durable root: a delivery, its refusal,
//! its refund in every order, a lost purchase answer and a restored store.
use crate::bestiary_postgres_harness::{self as fixture, CHARACTER, Harness, TestResult, debug};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::store::{
    StorePreyPack, StoreServiceDecision, StoreServiceEffect, StoreServiceOffer,
    StoreServiceOperation, StoreServicePresence, StoreServiceWait,
};
use crate::durability::{DurabilityError, DurabilityRoot};
use oteryn_gameplay_native_admission_source::store::service::{ServiceCode, ServiceIntent};
use std::time::Duration;

const SOURCE: &str = "oteryn-game/store-consumer";
pub(crate) const QUOTE: &str = "quote-of-this-buyer";

#[test]
fn store_service_delivery_and_refund_decide_each_unit_once() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(
                        admin,
                        "store_service_delivery",
                        true,
                        false,
                    )
                    .await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "Store service delivery PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let case = Case::new(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    {
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        case.delivery_applies_once(&authority).await?;
        case.contradictions_are_refused(&authority).await?;
        case.refund_follows_the_delivery(&authority).await?;
        case.used_operation_is_a_conflict(&authority).await?;
        case.lost_answer_is_taken_from_the_intent(&authority)
            .await?;
        case.full_balance_is_refused(&authority).await?;
        ready(&case.second).await?;
        let other = case
            .second
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        case.delivery_and_refund_race(&authority, &other).await?;
        case.publication_is_acknowledged_once(&authority).await?;
    }
    let previous = seal.record().recovery_generation;
    let issued_at = seal.record().issued_at + 1;
    drop(seal);
    let transition = h
        .recovery
        .begin_recovery(previous, fixture::id(181), issued_at)
        .map_err(debug)?;
    ready(&h.root).await?;
    h.root
        .reconcile_character_recovery(&transition)
        .await
        .map_err(debug)?;
    drop(transition);
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    case.restored_decision_is_attested_again(&authority, previous + 1)
        .await?;
    eprintln!("STORE_SERVICE_DELIVERY_CASE_COMPLETED");
    Ok(())
}

pub(crate) async fn ready(root: &DurabilityRoot) -> TestResult {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !root.maintain_ready_once().await? {
            tokio::task::yield_now().await;
        }
        Ok::<_, DurabilityError>(())
    })
    .await??;
    Ok(())
}

/// The text form of `fixture::id`.
pub(crate) fn uid(seed: u8) -> String {
    format!("{seed:02x}020304-0506-7008-800a-0b0c0d0e0f{seed:02x}")
}

/// One purchase of one unit. Its ids derive from one seed.
#[derive(Clone, Copy)]
pub(crate) struct Unit(pub(crate) u8);

impl Unit {
    pub(crate) fn purchase(self) -> String {
        uid(self.0)
    }
    pub(crate) fn operation(self) -> String {
        uid(self.0 + 1)
    }
    fn refund(self) -> String {
        uid(self.0 + 2)
    }
    fn entitlement(self) -> String {
        uid(self.0 + 3)
    }
    fn order(self) -> String {
        uid(self.0 + 4)
    }
    fn answer(self) -> String {
        format!(
            r#"{{"result":"ACCEPTED","order_id":"{}","operation_ids":["{}"]}}"#,
            self.order(),
            self.operation()
        )
    }
}

fn offer() -> Option<StoreServiceOffer> {
    Some(StoreServiceOffer {
        effect: StoreServiceEffect::PreyWildcards(StorePreyPack::Twenty),
        quote_binding: QUOTE.into(),
        price: 180,
    })
}

pub(crate) struct Case<'a> {
    pub(crate) h: &'a Harness,
    pub(crate) account: String,
    pub(crate) world: String,
    second: DurabilityRoot,
}

pub(crate) type Decided = Result<StoreServiceDecision, StoreServiceWait>;

impl<'a> Case<'a> {
    pub(crate) async fn new(h: &'a Harness) -> TestResult<Self> {
        let (account, world): (String, String) = sqlx::query_as(
            "SELECT account_id::text, world_id::text FROM game_character_roots
             WHERE character_id = $1::text::uuid",
        )
        .bind(uid(CHARACTER))
        .fetch_one(&h.pool)
        .await?;
        Ok(Self {
            h,
            account,
            world,
            second: DurabilityRoot::connect_test_runtime(&h.database.url)?,
        })
    }

    fn deliver(&self, unit: Unit) -> TestResult<ServiceIntent> {
        self.deliver_to(unit, &uid(CHARACTER))
    }

    fn deliver_to(&self, unit: Unit, character: &str) -> TestResult<ServiceIntent> {
        let key = "store:prey-wildcards-20";
        self.intent(unit, character, key, key)
    }

    pub(crate) fn intent(
        &self,
        unit: Unit,
        character: &str,
        offer_key: &str,
        grant_key: &str,
    ) -> TestResult<ServiceIntent> {
        let raw = format!(
            concat!(
                r#"{{"contract_version":1,"operation_kind":"DELIVER","issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","#,
                r#""source_revision":"203","operation_id":"{}","order_id":"{}","purchase_request_id":"{}","entitlement_id":"{}","#,
                r#""account_id":"{}","character_id":"{}","world_id":"{}","product_id":"oteryn.store.character_service","#,
                r#""product_version":"1","unit_kind":"SERVICE","catalog_revision":"{}","offer_key":"{}","#,
                r#""grant_key":"{}","grant_revision":"1","quantity":1,"issued_at_source":"1792756810","#,
                r#""audience":"OTERYN_GAME_STORE"}}"#,
            ),
            unit.operation(),
            unit.order(),
            unit.purchase(),
            unit.entitlement(),
            self.account,
            character,
            self.world,
            "1".repeat(64),
            offer_key,
            grant_key,
        );
        Ok(ServiceIntent::decode(raw.as_bytes()).map_err(debug)?)
    }

    pub(crate) fn refund(&self, unit: Unit) -> TestResult<ServiceIntent> {
        let raw = format!(
            concat!(
                r#"{{"contract_version":1,"operation_kind":"REVOKE_UNCLAIMED","issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","#,
                r#""source_revision":"205","operation_id":"{}","delivery_operation_id":"{}","entitlement_id":"{}","account_id":"{}","#,
                r#""product_id":"oteryn.store.character_service","product_version":"1","unit_kind":"SERVICE","#,
                r#""reversal_reason":"REFUND","issued_at_source":"1792756810","audience":"OTERYN_GAME_STORE"}}"#,
            ),
            unit.refund(),
            unit.operation(),
            unit.entitlement(),
            self.account,
        );
        Ok(ServiceIntent::decode(raw.as_bytes()).map_err(debug)?)
    }

    /// The purchase journal and reservation, whose own writers are proven elsewhere.
    async fn reserve(&self, unit: Unit, answered: bool) -> TestResult {
        let (state, answer) = if answered {
            (2, format!("convert_to('{}','UTF8')", unit.answer()))
        } else {
            (1, "NULL".into())
        };
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica;
             INSERT INTO store_purchase_requests
                 (purchase_request_id,account_id,character_id,binding_digest,state,answer)
             VALUES ('{0}','{1}','{2}',sha256(convert_to('{QUOTE}','UTF8')),{state},{answer});
             INSERT INTO game_store_service_purchases
                 (purchase_id,account_id,world_id,kind,amount,character_id,blessing_keys)
             VALUES ('{0}','{1}','{3}','PREY_WILDCARDS',20,'{2}','{{}}');",
            unit.purchase(),
            self.account,
            uid(CHARACTER),
            self.world
        )))
        .execute(&mut *tx)
        .await?;
        Ok(tx.commit().await?)
    }

    /// An accepted purchase of any offer with its history row and its reservation.
    pub(crate) async fn record(
        &self,
        unit: Unit,
        offer_key: &str,
        binding: &[u8],
        reservation: &str,
    ) -> TestResult {
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica;
             INSERT INTO store_purchase_requests
                 (purchase_request_id,account_id,character_id,binding_digest,state,answer)
             VALUES ('{p}','{a}','{c}',sha256('\\x{binding}'),2,convert_to('{answer}','UTF8'));
             INSERT INTO game_store_purchase_history
                 (purchase_request_id,account_id,character_id,order_id,offer_key,catalog_revision,
                  price,currency,purchased_at_ms)
             VALUES ('{p}','{a}','{c}','{order}','{offer_key}','{revision}',180,'TIBIA_COIN',1);",
            p = unit.purchase(),
            a = self.account,
            c = uid(CHARACTER),
            binding = binding
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            answer = unit.answer(),
            order = unit.order(),
            revision = "1".repeat(64),
        )))
        .execute(&mut *tx)
        .await?;
        if !reservation.is_empty() {
            sqlx::raw_sql(sqlx::AssertSqlSafe(self.fill(unit, reservation)))
                .execute(&mut *tx)
                .await?;
        }
        Ok(tx.commit().await?)
    }

    /// `{p}` is the purchase, `{c}` the Character, `{a}` its account, `{w}` its World.
    pub(crate) fn fill(&self, unit: Unit, sql: &str) -> String {
        sql.replace("{p}", &unit.purchase())
            .replace("{c}", &uid(CHARACTER))
            .replace("{a}", &self.account)
            .replace("{w}", &self.world)
    }

    /// Change the fixture without the rules that protect the stored rows.
    pub(crate) async fn force(&self, unit: Unit, sql: &str) -> TestResult {
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(self.fill(unit, sql)))
            .execute(&mut *tx)
            .await?;
        Ok(tx.commit().await?)
    }

    pub(crate) async fn check(&self, sql: String) -> TestResult<bool> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .fetch_one(&self.h.pool)
            .await?)
    }

    /// How often a grant told the buyer's running session to read its rows again.
    pub(crate) async fn external_revision(&self) -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT coalesce(max(external_revision),0)::bigint
             FROM game_character_external_revisions WHERE character_id=$1::text::uuid",
        )
        .bind(uid(CHARACTER))
        .fetch_one(&self.h.pool)
        .await?)
    }

    async fn balance(&self) -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT coalesce(sum(balance),0)::bigint FROM game_account_prey_wildcards",
        )
        .fetch_one(&self.h.pool)
        .await?)
    }

    async fn reserved(&self, unit: Unit) -> TestResult<bool> {
        self.check(format!(
            "SELECT EXISTS (SELECT 1 FROM game_store_service_purchases
             WHERE purchase_id='{}' AND operation_id IS NULL)",
            unit.purchase()
        ))
        .await
    }

    pub(crate) async fn decide(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        intent: &ServiceIntent,
        offer: Option<StoreServiceOffer>,
    ) -> TestResult<Decided> {
        self.decide_as(authority, intent, offer, StoreServicePresence::Worker)
            .await
    }

    pub(crate) async fn decide_as(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        intent: &ServiceIntent,
        offer: Option<StoreServiceOffer>,
        presence: StoreServicePresence,
    ) -> TestResult<Decided> {
        ready(&self.h.root).await?;
        Ok(self
            .h
            .root
            .decide_store_service(authority, SOURCE, intent, offer, presence)
            .await
            .map_err(debug)?)
    }

    pub(crate) async fn decide_refund(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        refund: &ServiceIntent,
        delivery: Option<&ServiceIntent>,
    ) -> TestResult<Decided> {
        ready(&self.h.root).await?;
        Ok(self
            .h
            .root
            .decide_store_service_refund(authority, SOURCE, refund, delivery)
            .await
            .map_err(debug)?)
    }

    async fn delivery_applies_once(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        let unit = Unit(60);
        self.reserve(unit, true).await?;
        let intent = self.deliver(unit)?;
        let first = decided(
            self.decide(authority, &intent, offer()).await?,
            ServiceCode::Ok,
        )?;
        assert!(first.fresh);
        assert_eq!(self.balance().await?, 20);
        assert!(!self.reserved(unit).await?);
        // The retry does not even need the offer again.
        let again = decided(
            self.decide(authority, &intent, None).await?,
            ServiceCode::Ok,
        )?;
        assert!(!again.fresh);
        assert_eq!(again.receipt, first.receipt);
        assert_eq!(self.balance().await?, 20);
        let other = self.deliver_to(unit, &uid(201))?;
        assert_eq!(
            self.decide(authority, &other, offer()).await?,
            Err(StoreServiceWait::DifferentIntent)
        );
        // The older worker must not publish its own form of this delivery.
        assert!(
            self.check(format!(
                "SELECT acknowledged_at IS NOT NULL FROM store_receipt_outbox WHERE operation_id='{}'",
                unit.operation()
            ))
            .await?
        );
        // A refund after the effect, and Platform's 409 for an applied unit.
        decided(
            self.decide_refund(authority, &self.refund(unit)?, Some(&intent))
                .await?,
            ServiceCode::LineAlreadyClaimed,
        )?;
        ready(&self.h.root).await?;
        assert_eq!(
            self.h
                .root
                .close_refunded_store_service(
                    authority,
                    StoreServiceOperation::Deliver,
                    &unit.operation()
                )
                .await
                .map_err(debug)?,
            Err(StoreServiceWait::AlreadyApplied)
        );
        assert_eq!(self.balance().await?, 20);
        Ok(())
    }

    async fn contradictions_are_refused(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        // No record of the purchase in this store.
        let unrecorded = self.deliver(Unit(70))?;
        decided(
            self.decide(authority, &unrecorded, offer()).await?,
            ServiceCode::TargetIneligible,
        )?;
        // The known catalogue revision does not sell this grant.
        let unsold = self.deliver(Unit(75))?;
        decided(
            self.decide(authority, &unsold, None).await?,
            ServiceCode::GrantUnknown,
        )?;
        // The record names another quote, so the intent does not describe it.
        let unit = Unit(80);
        self.reserve(unit, true).await?;
        let mut quote = offer();
        if let Some(offer) = quote.as_mut() {
            offer.quote_binding = b"another quote".to_vec();
        }
        decided(
            self.decide(authority, &self.deliver(unit)?, quote).await?,
            ServiceCode::IntentInvalid,
        )?;
        assert!(!self.reserved(unit).await?);
        assert_eq!(self.balance().await?, 20);
        Ok(())
    }

    async fn refund_follows_the_delivery(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        // The refund arrives first and closes the delivery with it.
        let unit = Unit(90);
        self.reserve(unit, true).await?;
        let (delivery, refund) = (self.deliver(unit)?, self.refund(unit)?);
        let first = decided(
            self.decide_refund(authority, &refund, Some(&delivery))
                .await?,
            ServiceCode::Ok,
        )?;
        assert!(!self.reserved(unit).await?);
        let again = decided(
            self.decide_refund(authority, &refund, None).await?,
            ServiceCode::Ok,
        )?;
        assert_eq!((again.fresh, again.receipt), (false, first.receipt));
        decided(
            self.decide(authority, &delivery, offer()).await?,
            ServiceCode::LineRevoked,
        )?;

        // Platform no longer hands the intent out.
        let unit = Unit(100);
        self.reserve(unit, true).await?;
        for _ in 0..2 {
            ready(&self.h.root).await?;
            self.h
                .root
                .close_refunded_store_service(
                    authority,
                    StoreServiceOperation::Deliver,
                    &unit.operation(),
                )
                .await
                .map_err(debug)?
                .map_err(debug)?;
        }
        assert!(!self.reserved(unit).await?);
        decided(
            self.decide_refund(authority, &self.refund(unit)?, None)
                .await?,
            ServiceCode::Ok,
        )?;
        // Nor the intent of the refund, which can be read before the delivery.
        let unit = Unit(105);
        self.reserve(unit, true).await?;
        for (kind, operation) in [
            (StoreServiceOperation::Refund, unit.refund()),
            (StoreServiceOperation::Refund, unit.refund()),
            (StoreServiceOperation::Deliver, unit.operation()),
        ] {
            assert!(self.reserved(unit).await?);
            ready(&self.h.root).await?;
            self.h
                .root
                .close_refunded_store_service(authority, kind, &operation)
                .await
                .map_err(debug)?
                .map_err(debug)?;
        }
        assert!(!self.reserved(unit).await?);
        assert_eq!(self.balance().await?, 20);
        Ok(())
    }

    async fn used_operation_is_a_conflict(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        let unit = Unit(110);
        self.reserve(unit, true).await?;
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica;
             INSERT INTO store_delivery_receipts
                 (operation_id,account_id,character_id,world_id,fulfilment_unit_id,result,
                  recovery_generation,decided_at,receipt,entitlement_key)
             SELECT '{0}','{1}','{2}','{3}','{0}','COMMITTED',max(recovery_generation),1,'\\x7b7d',
                  'store-service'
             FROM game_character_recovery_admissions;",
            unit.operation(),
            self.account,
            uid(CHARACTER),
            self.world
        )))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let (delivery, refund) = (self.deliver(unit)?, self.refund(unit)?);
        // Without the intent there is nothing to publish the conflict with.
        assert_eq!(
            self.decide_refund(authority, &refund, None).await?,
            Err(StoreServiceWait::OperationInUse)
        );
        decided(
            self.decide_refund(authority, &refund, Some(&delivery))
                .await?,
            ServiceCode::OperationConflict,
        )?;
        decided(
            self.decide(authority, &delivery, offer()).await?,
            ServiceCode::OperationConflict,
        )?;
        // A conflict does not prove that nothing was applied.
        assert!(self.reserved(unit).await?);
        assert_eq!(self.balance().await?, 20);
        self.release(unit).await
    }

    /// One pack may be pending for an account and World, so a kept one is removed.
    async fn release(&self, unit: Unit) -> TestResult {
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "SET LOCAL session_replication_role = replica;
             DELETE FROM game_store_service_purchases WHERE purchase_id='{}';",
            unit.purchase()
        )))
        .execute(&mut *tx)
        .await?;
        Ok(tx.commit().await?)
    }

    async fn lost_answer_is_taken_from_the_intent(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        let unit = Unit(120);
        self.reserve(unit, false).await?;
        decided(
            self.decide(authority, &self.deliver(unit)?, offer())
                .await?,
            ServiceCode::Ok,
        )?;
        assert_eq!(self.balance().await?, 40);
        assert!(
            self.check(format!(
                "SELECT p.state=2 AND p.answer=convert_to('{}','UTF8') AND h.price=180
                     AND h.offer_key='store:prey-wildcards-20' AND h.order_id='{}'
                 FROM store_purchase_requests p JOIN game_store_purchase_history h USING(purchase_request_id)
                 WHERE p.purchase_request_id='{}'",
                unit.answer(),
                unit.order(),
                unit.purchase()
            ))
            .await?
        );
        Ok(())
    }

    async fn full_balance_is_refused(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        // 40 + 20 is over the limit of 50. The answer was lost here too, and the
        // refusal still releases the reservation.
        let unit = Unit(130);
        self.reserve(unit, false).await?;
        let intent = self.deliver(unit)?;
        let first = decided(
            self.decide(authority, &intent, offer()).await?,
            ServiceCode::LimitReached,
        )?;
        assert!(!self.reserved(unit).await?);
        assert_eq!(self.balance().await?, 40);
        // Room that appears later does not change a final refusal.
        self.empty_balance().await?;
        let again = decided(
            self.decide(authority, &intent, offer()).await?,
            ServiceCode::LimitReached,
        )?;
        assert_eq!((again.fresh, again.receipt), (false, first.receipt));
        decided(
            self.decide_refund(authority, &self.refund(unit)?, Some(&intent))
                .await?,
            ServiceCode::Ok,
        )?;
        Ok(())
    }

    async fn empty_balance(&self) -> TestResult {
        let mut tx = self.h.pool.begin().await?;
        sqlx::raw_sql(
            "SET LOCAL session_replication_role = replica;
             DELETE FROM game_account_prey_wildcards;
             DELETE FROM game_account_prey_wildcard_entries;",
        )
        .execute(&mut *tx)
        .await?;
        Ok(tx.commit().await?)
    }

    /// Two holders reach the unit together. Whoever queues first decides it.
    async fn delivery_and_refund_race(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        other: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        for (unit, delivery_first) in [(Unit(140), true), (Unit(150), false)] {
            self.reserve(unit, true).await?;
            let before = self.balance().await?;
            let (delivery, refund) = (self.deliver(unit)?, self.refund(unit)?);
            ready(&self.h.root).await?;
            ready(&self.second).await?;
            let mut gate = self.h.pool.begin().await?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
                .bind(format!(
                    "oteryn:store-delivery:{}",
                    unit.operation().replace('-', "")
                ))
                .execute(&mut *gate)
                .await?;
            let apply = async {
                self.waiters(if delivery_first { 0 } else { 1 }).await?;
                self.h
                    .root
                    .decide_store_service(
                        authority,
                        SOURCE,
                        &delivery,
                        offer(),
                        StoreServicePresence::Worker,
                    )
                    .await
                    .map_err(debug)
            };
            let revoke = async {
                self.waiters(if delivery_first { 1 } else { 0 }).await?;
                self.second
                    .decide_store_service_refund(other, SOURCE, &refund, Some(&delivery))
                    .await
                    .map_err(debug)
            };
            let open = async {
                self.waiters(2).await?;
                gate.commit().await.map_err(debug)
            };
            let (applied, revoked, opened) = tokio::join!(apply, revoke, open);
            opened?;
            let (delivered, refunded, credit) = if delivery_first {
                (ServiceCode::Ok, ServiceCode::LineAlreadyClaimed, 20)
            } else {
                (ServiceCode::LineRevoked, ServiceCode::Ok, 0)
            };
            decided(applied?, delivered)?;
            decided(revoked?, refunded)?;
            assert_eq!(self.balance().await?, before + credit);
            assert!(!self.reserved(unit).await?);
        }
        Ok(())
    }

    /// Wait until `count` sessions queue on an advisory lock of this database.
    async fn waiters(&self, count: i64) -> Result<(), String> {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let waiting: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM pg_locks WHERE locktype='advisory' AND NOT granted
                     AND database=(SELECT oid FROM pg_database WHERE datname=current_database())",
                )
                .fetch_one(&self.h.pool)
                .await
                .map_err(debug)?;
                if waiting >= count {
                    return Ok(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(debug)?
    }

    async fn pending(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult<Vec<(String, Vec<u8>)>> {
        let mut found: Vec<(String, Vec<u8>)> = Vec::new();
        loop {
            ready(&self.h.root).await?;
            let after = found.last().map(|(operation, _)| operation.clone());
            let page = self
                .h
                .root
                .pending_store_service_receipts(authority, SOURCE, after.as_deref())
                .await
                .map_err(debug)?;
            if page.is_empty() {
                return Ok(found);
            }
            for row in page {
                let row = row.map_err(|operation| format!("unreadable decision {operation}"))?;
                found.push((row.operation_id, row.receipt));
            }
        }
    }

    async fn publication_is_acknowledged_once(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> TestResult {
        let pending = self.pending(authority).await?;
        // A unit that Platform's 409 closed has nothing to publish.
        for closed in [
            Unit(100).operation(),
            Unit(105).operation(),
            Unit(105).refund(),
        ] {
            assert!(pending.iter().all(|(operation, _)| *operation != closed));
        }
        // An applied delivery, a refusal and a settled refund stay unpublished.
        let kept = [
            Unit(60).operation(),
            Unit(75).operation(),
            Unit(90).refund(),
        ];
        for (operation, receipt) in pending {
            if kept.contains(&operation) {
                continue;
            }
            ready(&self.h.root).await?;
            self.h
                .root
                .acknowledge_store_service_receipt(authority, &operation, receipt)
                .await
                .map_err(debug)?;
        }
        let left = self.pending(authority).await?;
        let left: Vec<_> = left.into_iter().map(|(operation, _)| operation).collect();
        assert_eq!(left, kept);
        // A decision that cannot be decoded does not hold up the ones after it.
        let corrupt = |intent: &str| {
            format!(
                "UPDATE game_store_service_decisions SET intent={intent} WHERE operation_id='{}'",
                kept[0]
            )
        };
        self.force(Unit(60), &corrupt("'\\x00'::bytea || intent"))
            .await?;
        ready(&self.h.root).await?;
        let page: Vec<_> = self
            .h
            .root
            .pending_store_service_receipts(authority, SOURCE, None)
            .await
            .map_err(debug)?
            .into_iter()
            .map(|row| row.map(|row| row.operation_id))
            .collect();
        assert_eq!(
            page,
            [
                Err(kept[0].clone()),
                Ok(kept[1].clone()),
                Ok(kept[2].clone())
            ]
        );
        self.force(Unit(60), &corrupt("substring(intent from 2)"))
            .await?;
        Ok(())
    }

    async fn restored_decision_is_attested_again(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        generation: u64,
    ) -> TestResult {
        let balance = self.balance().await?;
        // Three were still unpublished. One was acknowledged before the restore.
        let unpublished = self.pending(authority).await?;
        assert_eq!(unpublished.len(), 3);
        // Platform refunded two of them, so nothing is published for them again.
        for (kind, operation) in [
            (StoreServiceOperation::Deliver, Unit(75).operation()),
            (StoreServiceOperation::Refund, Unit(90).refund()),
        ] {
            ready(&self.h.root).await?;
            self.h
                .root
                .close_refunded_store_service(authority, kind, &operation)
                .await
                .map_err(debug)?
                .map_err(debug)?;
        }
        let left = self.pending(authority).await?;
        assert_eq!(left, unpublished[..1]);
        let unit = Unit(120);
        let again = decided(
            self.decide(authority, &self.deliver(unit)?, None).await?,
            ServiceCode::Ok,
        )?;
        assert!(!again.fresh);
        for (operation, receipt) in [
            (Unit(60).operation(), unpublished[0].1.clone()),
            (unit.operation(), again.receipt),
        ] {
            let current: serde_json::Value = serde_json::from_slice(&receipt)?;
            assert_eq!(current["recovery_generation"], generation.to_string());
            let first: Vec<u8> = sqlx::query_scalar(
                "SELECT receipt FROM game_store_service_receipts WHERE operation_id=$1::text::uuid
                 ORDER BY recovery_generation LIMIT 1",
            )
            .bind(&operation)
            .fetch_one(&self.h.pool)
            .await?;
            let mut expected: serde_json::Value = serde_json::from_slice(&first)?;
            expected["recovery_generation"] = generation.to_string().into();
            assert_eq!(current, expected);
        }
        assert_eq!(self.pending(authority).await?.len(), 2);
        assert_eq!(self.balance().await?, balance);
        Ok(())
    }
}

pub(crate) fn decided(decision: Decided, code: ServiceCode) -> TestResult<StoreServiceDecision> {
    let decision = decision.map_err(debug)?;
    assert_eq!(decision.code, code);
    let receipt: serde_json::Value = serde_json::from_slice(&decision.receipt)?;
    assert_eq!(receipt["result_code"], code.as_str());
    Ok(decision)
}
