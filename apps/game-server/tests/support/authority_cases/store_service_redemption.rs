//! The Store's Death Redemption: it gives back exactly the stored experience of the last
//! death that is still open, once, and only through the session of its buyer.
use crate::bestiary_postgres_harness::{self as fixture, CHARACTER, Harness, TestResult, debug};
use crate::domain::progression::{
    FiniteProgressionPolicy, LevelThreshold, ProgressionRevisionContext,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::store::{
    ExperienceRedemption, PurchaseRequest, StoreService, StoreServiceEffect, StoreServiceOffer,
    StoreServicePresence, StoreServiceWait,
};
use crate::store_service_delivery::{Case, Decided, QUOTE, Unit, decided, ready, uid};
use oteryn_gameplay_native_admission_source::store::service::ServiceCode;
use oteryn_simulation_determinism::{ExactI64, RoundingMode};
use std::sync::Arc;

const KEY: &str = "store:death-redemption";

#[test]
fn store_death_redemption_gives_back_each_open_death_once_postgres() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "store_death_redemption", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "Store Death Redemption PostgreSQL worker failed")??;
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
    // A death with all regular blessings stores no amount, so there is nothing to redeem.
    assert!(!sales.reserves(170, 1).await?);
    sales.reserve(Unit(60)).await?;
    decided(
        sales.deliver(Unit(60), sales.session(1)?).await?,
        ServiceCode::TargetIneligible,
    )?;

    sales.dies(150, 300, 2 * 60).await?;
    sales.dies(151, 1100, 60).await?;
    sales.dies(152, 50, 24 * 60).await?;
    let unit = Unit(65);
    sales.reserve(unit).await?;
    // Only the session that controls the Character can apply it.
    for presence in [StoreServicePresence::Worker, sales.session(7)?] {
        assert_eq!(
            sales.deliver(unit, presence).await?,
            Err(StoreServiceWait::InSession)
        );
    }
    assert!(sales.stands(1, 50, 1000).await?);
    let first = decided(
        sales.deliver(unit, sales.session(1)?).await?,
        ServiceCode::Ok,
    )?;
    assert!(first.fresh);
    assert!(sales.stands(2, 51, 2100).await?);
    assert!(sales.redeemed(unit, 151).await?);
    let again = decided(
        sales.deliver(unit, sales.session(2)?).await?,
        ServiceCode::Ok,
    )?;
    assert!(!again.fresh);
    assert_eq!(again.receipt, first.receipt);
    assert!(sales.stands(2, 51, 2100).await?);

    // The earlier death is open now.
    let unit = Unit(70);
    sales.reserve(unit).await?;
    decided(
        sales.deliver(unit, sales.session(2)?).await?,
        ServiceCode::Ok,
    )?;
    assert!(sales.stands(3, 51, 2400).await?);
    assert!(sales.redeemed(unit, 150).await?);

    // Two deaths are redeemed and the third is one day old.
    let unit = Unit(75);
    assert!(!sales.reserves(171, 3).await?);
    sales.reserve(unit).await?;
    decided(
        sales.deliver(unit, sales.session(3)?).await?,
        ServiceCode::TargetIneligible,
    )?;
    assert!(sales.stands(3, 51, 2400).await?);

    sales.dies(153, 1, 1).await?;
    assert!(sales.reserves(172, 3).await?);
    eprintln!("STORE_DEATH_REDEMPTION_CASE_COMPLETED");
    Ok(())
}

/// The policy of the stored progression row: level 50 holds up to 2000 experience.
fn policy() -> Arc<dyn ExperienceRedemption> {
    Arc::new(FiniteProgressionPolicy {
        context: ProgressionRevisionContext {
            profile: "profile-1".into(),
            ruleset: "ruleset-1".into(),
            content: "content-1".into(),
            simulation: "simulation-1".into(),
            evidence: "evidence-1".into(),
            declaration: "declaration-1".into(),
        },
        policy_revision: "policy-1".into(),
        reward_revision: "reward-1".into(),
        death_policy_revision: "death-1".into(),
        declared_difference_revision: "declaration-1".into(),
        thresholds: [
            LevelThreshold {
                level: 50,
                minimum_experience: ExactI64::new(0),
            },
            LevelThreshold {
                level: 51,
                minimum_experience: ExactI64::new(2000),
            },
        ],
        terminal_exclusive_experience: ExactI64::new(9000),
        death_loss_numerator: 1,
        death_loss_denominator: 1,
        death_loss_rounding: RoundingMode::Floor,
    })
}

struct Sales<'a, 'b, 'c> {
    case: Case<'a>,
    authority: ReconciledCharacterAuthority<'b, 'c>,
}

impl Sales<'_, '_, '_> {
    fn session(&self, revision: u64) -> TestResult<StoreServicePresence> {
        Ok(StoreServicePresence::Session {
            node: self.case.h.node.clone(),
            fence: fixture::fence(revision)?,
        })
    }

    /// What the death transaction stores for a death this many minutes ago.
    async fn dies(&self, death: u8, experience: i64, minutes: i64) -> TestResult {
        self.case
            .force(
                Unit(60),
                &format!(
                    "INSERT INTO game_character_death_redemptions
                         (death_occurrence_id,character_id,redeemable_experience,died_at_ms)
                     VALUES ('{}','{{c}}',{experience},
                         floor(extract(epoch FROM clock_timestamp())*1000)::bigint
                             -{minutes}*60000)",
                    uid(death)
                ),
            )
            .await
    }

    /// The reservation before the debit.
    async fn reserves(&self, purchase: u8, revision: u64) -> TestResult<bool> {
        ready(&self.case.h.root).await?;
        let state = self
            .case
            .h
            .root
            .reserve_store_service(
                &self.authority,
                &self.case.h.node,
                fixture::fence(revision)?,
                PurchaseRequest {
                    purchase_request_id: fixture::id(purchase),
                    account_id: fixture::id(40),
                    character_id: fixture::id(CHARACTER),
                    binding: QUOTE.into(),
                },
                StoreService::DeathRedemption,
            )
            .await
            .map_err(debug)?;
        Ok(state.is_some())
    }

    async fn reserve(&self, unit: Unit) -> TestResult {
        self.case
            .record(
                unit,
                KEY,
                QUOTE.as_bytes(),
                "INSERT INTO game_store_service_purchases
                     (purchase_id,account_id,world_id,kind,amount,character_id,blessing_keys)
                 VALUES ('{p}','{a}','{w}','DEATH_REDEMPTION',1,'{c}','{}')",
            )
            .await
    }

    async fn deliver(&self, unit: Unit, presence: StoreServicePresence) -> TestResult<Decided> {
        let intent = self.case.intent(unit, &uid(CHARACTER), KEY, KEY)?;
        let offer = StoreServiceOffer {
            effect: StoreServiceEffect::DeathRedemption(Some(policy())),
            quote_binding: QUOTE.into(),
            price: 180,
        };
        self.case
            .decide_as(&self.authority, &intent, Some(offer), presence)
            .await
    }

    async fn stands(&self, revision: u64, level: u32, experience: i64) -> TestResult<bool> {
        self.case
            .check(self.case.fill(
                Unit(60),
                &format!(
                    "SELECT r.character_revision={revision} AND s.character_revision={revision}
                         AND s.level={level} AND s.total_experience={experience}
                     FROM game_character_roots r
                     JOIN game_character_progression_state s USING(character_id)
                     WHERE r.character_id='{{c}}'"
                ),
            ))
            .await
    }

    async fn redeemed(&self, unit: Unit, death: u8) -> TestResult<bool> {
        self.case
            .check(self.case.fill(
                unit,
                &format!(
                    "SELECT count(*)=1 AND bool_and(u.death_occurrence_id='{}')
                     FROM game_store_death_redemption_uses u
                     JOIN game_store_service_purchases p USING(purchase_id)
                     WHERE u.purchase_id='{{p}}' AND p.operation_id IS NOT NULL",
                    uid(death)
                ),
            ))
            .await
    }
}
