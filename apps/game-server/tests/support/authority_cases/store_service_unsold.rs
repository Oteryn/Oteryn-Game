//! The Store services that are built but not on sale: what the worker applies without a
//! session, what it refuses, and the Weekly Task Expansion that the Task Board grants first.
use crate::bestiary_postgres_harness::{self as fixture, CHARACTER, Harness, TestResult, debug};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::store::{
    StoreService, StoreServiceEffect, StoreServiceOffer, StoreServicePresence, StoreServiceWait,
};
use crate::store_service_delivery::{Case, Decided, QUOTE, Unit, decided, uid};
use oteryn_gameplay_native_admission_source::store::service::ServiceCode;

const TWIST: &str = "oteryn:blessing.twist_of_fate";
const ALL: &str = "oteryn:blessing.twist_of_fate,oteryn:blessing.the_wisdom_of_solitude,\
oteryn:blessing.the_spark_of_the_phoenix,oteryn:blessing.the_fire_of_the_suns,\
oteryn:blessing.the_spiritual_shielding,oteryn:blessing.the_embrace_of_tibia,\
oteryn:blessing.heart_of_the_mountain,oteryn:blessing.blood_of_the_mountain";

#[test]
fn store_services_without_a_session_settle_once_or_refuse_postgres() -> TestResult {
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
                        "store_service_unsold",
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
        .map_err(|_| "Store service PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let case = Case::new(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let sales = Sales { case, authority };
    sales.blessings_stop_at_five_copies().await?;
    sales.accesses_stop_at_ninety().await?;
    sales.one_teleport_waits().await?;
    sales.the_main_character_changes_once().await?;
    sales.the_task_board_grants_first().await?;
    eprintln!("STORE_SERVICE_UNSOLD_CASE_COMPLETED");
    Ok(())
}

struct Sales<'a, 'b, 'c> {
    case: Case<'a>,
    authority: ReconciledCharacterAuthority<'b, 'c>,
}

impl Sales<'_, '_, '_> {
    async fn reserve(&self, unit: Unit, kind: &str, amount: i16, blessings: &str) -> TestResult {
        self.case
            .record(
                unit,
                "store:unsold",
                QUOTE.as_bytes(),
                &format!(
                    "INSERT INTO game_store_service_purchases
                         (purchase_id,account_id,world_id,kind,amount,character_id,blessing_keys)
                     VALUES ('{{p}}','{{a}}','{{w}}','{kind}',{amount},'{{c}}','{{{blessings}}}')"
                ),
            )
            .await
    }

    async fn decide(
        &self,
        unit: Unit,
        service: StoreService,
        presence: StoreServicePresence,
    ) -> TestResult<Decided> {
        let intent = self
            .case
            .intent(unit, &uid(CHARACTER), "store:unsold", "store:unsold")?;
        let offer = StoreServiceOffer {
            effect: StoreServiceEffect::Service(service),
            quote_binding: QUOTE.into(),
            price: 180,
        };
        self.case
            .decide_as(&self.authority, &intent, Some(offer), presence)
            .await
    }

    /// The worker decides the unit, and a refusal gives up its reservation.
    async fn settles(
        &self,
        unit: Unit,
        service: StoreService,
        expected: ServiceCode,
    ) -> TestResult {
        let worker = StoreServicePresence::Worker;
        decided(self.decide(unit, service, worker).await?, expected)?;
        let (settled, kept): (&str, &str) = match expected {
            ServiceCode::Ok => ("count(operation_id)=1", "count(*)=1"),
            _ => ("count(operation_id)=0", "count(*)=0"),
        };
        assert!(
            self.holds(
                unit,
                &format!(
                    "SELECT {settled} AND {kept} FROM game_store_service_purchases
                     WHERE purchase_id='{{p}}'"
                ),
            )
            .await?
        );
        Ok(())
    }

    async fn holds(&self, unit: Unit, sql: &str) -> TestResult<bool> {
        self.case.check(self.case.fill(unit, sql)).await
    }

    async fn blessings_stop_at_five_copies(&self) -> TestResult {
        let blessings = |blessing_id, count| StoreService::Blessings { blessing_id, count };
        self.reserve(Unit(60), "BLESSINGS", 5, TWIST).await?;
        self.settles(Unit(60), blessings(Some(1), 5), ServiceCode::Ok)
            .await?;
        // One blessing of the eight is full, so the pack of all is refused as a whole.
        self.reserve(Unit(65), "BLESSINGS", 1, ALL).await?;
        self.settles(Unit(65), blessings(None, 1), ServiceCode::LimitReached)
            .await?;
        self.case
            .force(
                Unit(65),
                "DELETE FROM game_character_blessing_extra_charges;
                 DELETE FROM game_character_blessings",
            )
            .await?;
        self.reserve(Unit(70), "BLESSINGS", 5, ALL).await?;
        self.settles(Unit(70), blessings(None, 5), ServiceCode::Ok)
            .await?;
        assert!(
            self.holds(
                Unit(70),
                "SELECT count(*)=8 AND bool_and(e.remaining=4) FROM game_character_blessings b
                 JOIN game_character_blessing_extra_charges e USING(character_id,blessing_key)
                 WHERE b.character_id='{c}'",
            )
            .await?
        );
        Ok(())
    }

    async fn accesses_stop_at_ninety(&self) -> TestResult {
        for (seed, expected) in [
            (75, ServiceCode::Ok),
            (80, ServiceCode::Ok),
            (85, ServiceCode::Ok),
            (90, ServiceCode::LimitReached),
        ] {
            self.reserve(Unit(seed), "INSTANT_REWARD_ACCESS", 30, "")
                .await?;
            let service = StoreService::InstantRewardAccess { count: 30 };
            self.settles(Unit(seed), service, expected).await?;
        }
        Ok(())
    }

    async fn one_teleport_waits(&self) -> TestResult {
        for (seed, expected) in [(95, ServiceCode::Ok), (100, ServiceCode::LimitReached)] {
            self.reserve(Unit(seed), "TEMPLE_TELEPORT", 1, "").await?;
            self.settles(Unit(seed), StoreService::TempleTeleport, expected)
                .await?;
        }
        Ok(())
    }

    async fn the_main_character_changes_once(&self) -> TestResult {
        for (seed, expected) in [(105, ServiceCode::Ok), (110, ServiceCode::AlreadyOwned)] {
            self.reserve(Unit(seed), "MAIN_CHARACTER_CHANGE", 1, "")
                .await?;
            self.settles(Unit(seed), StoreService::MainCharacterChange, expected)
                .await?;
        }
        Ok(())
    }

    /// What the Task Board writer commits for this unit in the session of its buyer.
    async fn granted(&self, unit: Unit) -> TestResult {
        self.case
            .force(
                unit,
                &format!(
                    "UPDATE game_store_service_purchases SET operation_id='{operation}'
                         WHERE purchase_id='{{p}}';
                     INSERT INTO store_delivery_receipts
                         (operation_id,account_id,character_id,world_id,fulfilment_unit_id,result,
                          recovery_generation,decided_at,entitlement_key,receipt)
                     SELECT '{operation}','{{a}}','{{c}}','{{w}}','{entitlement}','COMMITTED',
                         max(recovery_generation),1,'store-service','\\x7b7d'
                     FROM game_character_recovery_admissions;
                     INSERT INTO store_receipt_outbox(operation_id) VALUES ('{operation}');
                     INSERT INTO game_task_board_expansion_deliveries
                         (delivery_reference,character_id,world_id,cause_id,cause_ordinal)
                     VALUES ('store-service:{operation}','{{c}}','{{w}}','{operation}',1)",
                    operation = unit.operation(),
                    entitlement = uid(unit.0 + 3),
                ),
            )
            .await
    }

    async fn the_task_board_grants_first(&self) -> TestResult {
        let service = StoreService::WeeklyTaskExpansion;
        let unpublished = "SELECT EXISTS (SELECT 1 FROM store_receipt_outbox
             WHERE operation_id=(SELECT operation_id FROM game_store_service_purchases
                 WHERE purchase_id='{p}') AND acknowledged_at IS NULL)";
        // The session ended before its grant.
        let unit = Unit(115);
        self.reserve(unit, "WEEKLY_TASK_EXPANSION", 1, "").await?;
        assert_eq!(
            self.decide(unit, service, StoreServicePresence::Worker)
                .await?,
            Err(StoreServiceWait::InSession)
        );
        // The session ended between its grant and its decision.
        self.granted(unit).await?;
        assert!(self.holds(unit, unpublished).await?);
        self.settles(unit, service, ServiceCode::Ok).await?;
        assert!(!self.holds(unit, unpublished).await?);
        // The Character already has the expansion, and no purchase of it is stored.
        self.case
            .force(
                unit,
                "DELETE FROM game_store_service_purchases WHERE kind='WEEKLY_TASK_EXPANSION'",
            )
            .await?;
        self.reserve(Unit(120), "WEEKLY_TASK_EXPANSION", 1, "")
            .await?;
        self.settles(Unit(120), service, ServiceCode::AlreadyOwned)
            .await?;
        // A refund that finds the grant before its decision does not take the unit back.
        let unit = Unit(125);
        self.reserve(unit, "WEEKLY_TASK_EXPANSION", 1, "").await?;
        self.granted(unit).await?;
        let intent = self
            .case
            .intent(unit, &uid(CHARACTER), "store:unsold", "store:unsold")?;
        let refund = self
            .case
            .decide_refund(&self.authority, &self.case.refund(unit)?, Some(&intent))
            .await?;
        decided(refund, ServiceCode::LineAlreadyClaimed)?;
        self.settles(unit, service, ServiceCode::Ok).await?;
        Ok(())
    }
}
