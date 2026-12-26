//! The effect and the refusals of each Store service, in the order a buyer meets them.
use crate::bestiary_postgres_harness::{self as fixture, CHARACTER, Harness, TestResult, debug};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::store::{StoreServiceEffect, StoreServiceOffer};
use crate::store_service_delivery::{Case, QUOTE, Unit, decided, uid};
use oteryn_gameplay_native_admission_source::store::service::ServiceCode;

const CHARM: &str = "INSERT INTO game_charm_expansion_purchases (character_id,purchase_id,world_id)
     VALUES ('{c}','{p}','{w}')";
const SLOT: &str = "INSERT INTO game_prey_expansion_purchases
         (character_id,purchase_id,world_id,slot_account_id)
     VALUES ('{c}','{p}','{w}','{a}')";

#[test]
fn store_service_effects_and_refusals_of_each_group_postgres() -> TestResult {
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
                        "store_service_effects",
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
        .map_err(|_| "Store service effects PostgreSQL worker failed")??;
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
    sales.blessings_add_up().await?;
    sales.charm_expansion_is_owned_once().await?;
    sales.prey_slot_is_owned_once().await?;
    sales.boost_waits_for_no_other_boost().await?;
    eprintln!("STORE_SERVICE_EFFECTS_CASE_COMPLETED");
    Ok(())
}

struct Sales<'a, 'b, 'c> {
    case: Case<'a>,
    authority: ReconciledCharacterAuthority<'b, 'c>,
}

impl Sales<'_, '_, '_> {
    async fn sell(
        &self,
        unit: Unit,
        (offer_key, grant_key): (&str, &str),
        effect: StoreServiceEffect,
        reservation: &str,
        expected: ServiceCode,
    ) -> TestResult {
        self.case
            .record(unit, offer_key, QUOTE.as_bytes(), reservation)
            .await?;
        self.deliver(unit, (offer_key, grant_key), effect, expected)
            .await
    }

    async fn deliver(
        &self,
        unit: Unit,
        (offer_key, grant_key): (&str, &str),
        effect: StoreServiceEffect,
        expected: ServiceCode,
    ) -> TestResult {
        let intent = self
            .case
            .intent(unit, &uid(CHARACTER), offer_key, grant_key)?;
        let offer = StoreServiceOffer {
            effect,
            quote_binding: QUOTE.into(),
            price: 180,
        };
        let raised = self.case.external_revision().await?;
        decided(
            self.case
                .decide(&self.authority, &intent, Some(offer))
                .await?,
            expected,
        )?;
        assert_eq!(
            self.case.external_revision().await?,
            raised + i64::from(matches!(expected, ServiceCode::Ok)),
            "only an applied grant tells the running session"
        );
        // The older delivery path never publishes this unit.
        assert!(
            !self
                .holds(
                    unit,
                    "SELECT EXISTS (SELECT 1 FROM store_receipt_outbox o
                         JOIN store_delivery_receipts r USING(operation_id)
                         WHERE r.purchase_request_id='{p}' AND o.acknowledged_at IS NULL)",
                )
                .await?
        );
        Ok(())
    }

    async fn holds(&self, unit: Unit, sql: &str) -> TestResult<bool> {
        self.case.check(self.case.fill(unit, sql)).await
    }

    async fn blessings_add_up(&self) -> TestResult {
        let keys = (
            "store:blessing:spiritual_shielding",
            "store-blessing:oteryn:blessing.spiritual_shielding",
        );
        let blessing =
            || StoreServiceEffect::Blessing("oteryn:blessing.spiritual_shielding".into());
        for unit in [Unit(60), Unit(65)] {
            self.sell(unit, keys, blessing(), "", ServiceCode::Ok)
                .await?;
        }
        // Nothing here records the purchase.
        self.deliver(Unit(70), keys, blessing(), ServiceCode::TargetIneligible)
            .await?;
        assert!(
            self.holds(
                Unit(60),
                "SELECT copies=2 FROM game_character_store_blessing_copies
                 WHERE character_id='{c}' AND blessing_key='oteryn:blessing.spiritual_shielding'",
            )
            .await?
        );
        Ok(())
    }

    async fn charm_expansion_is_owned_once(&self) -> TestResult {
        let keys = ("store:charm-expansion", "charm-expansion");
        let reserved = "SELECT EXISTS (SELECT 1 FROM game_charm_expansion_purchases
             WHERE purchase_id='{p}')";
        // The Character got the expansion after the purchase was reserved.
        let unit = Unit(80);
        self.case
            .force(
                unit,
                "INSERT INTO game_character_charm_expansions(character_id) VALUES ('{c}')",
            )
            .await?;
        self.sell(
            unit,
            keys,
            StoreServiceEffect::CharmExpansion,
            CHARM,
            ServiceCode::AlreadyOwned,
        )
        .await?;
        assert!(!self.holds(unit, reserved).await?);
        self.case
            .force(unit, "DELETE FROM game_character_charm_expansions")
            .await?;
        let unit = Unit(85);
        self.sell(
            unit,
            keys,
            StoreServiceEffect::CharmExpansion,
            CHARM,
            ServiceCode::Ok,
        )
        .await?;
        assert!(
            self.holds(
                unit,
                "SELECT EXISTS (SELECT 1 FROM game_character_charm_expansions
                     WHERE character_id='{c}')",
            )
            .await?
        );
        self.sell(
            Unit(90),
            keys,
            StoreServiceEffect::CharmExpansion,
            "",
            ServiceCode::AlreadyOwned,
        )
        .await
    }

    async fn prey_slot_is_owned_once(&self) -> TestResult {
        let keys = ("store:permanent-prey-slot", "permanent-prey-slot");
        let reserved = "SELECT EXISTS (SELECT 1 FROM game_prey_expansion_purchases
             WHERE purchase_id='{p}')";
        let unit = Unit(100);
        self.case
            .force(
                unit,
                "INSERT INTO game_account_prey_unlocks
                     (account_id,world_id,unlock_kind,target,source,claiming_character_id)
                 VALUES ('{a}','{w}','PREY_SLOT_PERMANENT',3,'STORE_CLAIM','{c}')",
            )
            .await?;
        self.sell(
            unit,
            keys,
            StoreServiceEffect::PermanentPreySlot,
            SLOT,
            ServiceCode::AlreadyOwned,
        )
        .await?;
        assert!(!self.holds(unit, reserved).await?);
        self.case
            .force(unit, "DELETE FROM game_account_prey_unlocks")
            .await?;
        let unit = Unit(105);
        self.sell(
            unit,
            keys,
            StoreServiceEffect::PermanentPreySlot,
            SLOT,
            ServiceCode::Ok,
        )
        .await?;
        assert!(
            self.holds(
                unit,
                "SELECT EXISTS (SELECT 1 FROM game_account_prey_unlocks
                     WHERE account_id='{a}' AND world_id='{w}'
                       AND unlock_kind='PREY_SLOT_PERMANENT' AND target=3)",
            )
            .await?
        );
        self.sell(
            Unit(110),
            keys,
            StoreServiceEffect::PermanentPreySlot,
            "",
            ServiceCode::AlreadyOwned,
        )
        .await
    }

    async fn boost_waits_for_no_other_boost(&self) -> TestResult {
        let reserved = "SELECT EXISTS (SELECT 1 FROM game_store_service_purchases
             WHERE purchase_id='{p}' AND operation_id IS NULL)";
        let unit = Unit(120);
        self.case.force(unit, &world_day(1)).await?;
        self.boost(unit, 1, ServiceCode::Ok).await?;
        assert!(
            self.holds(
                unit,
                "SELECT remaining_minutes=60 FROM game_store_hunting_xp_boosts
                 WHERE character_id='{c}'",
            )
            .await?
        );
        // One boost runs.
        let unit = Unit(125);
        self.boost(unit, 2, ServiceCode::AlreadyOwned).await?;
        assert!(!self.holds(unit, reserved).await?);
        // It ended, and all five tiers were delivered on the next day, before this
        // older reservation is decided.
        let unit = Unit(130);
        let mut spent = "UPDATE game_store_hunting_xp_boosts SET remaining_minutes=0;".to_owned();
        spent += &world_day(2);
        for tier in 1..=5 {
            spent += &format!(
                "INSERT INTO game_store_service_purchases
                     (purchase_id,account_id,world_id,kind,amount,character_id,reset_epoch,
                      blessing_keys,operation_id)
                 VALUES ('{}','{{a}}','{{w}}','XP_BOOST',{tier},'{{c}}',2,'{{}}','{}');",
                uid(200 + tier),
                uid(210 + tier),
            );
        }
        self.case.force(unit, &spent).await?;
        self.boost(unit, 3, ServiceCode::LimitReached).await?;
        assert!(!self.holds(unit, reserved).await?);
        Ok(())
    }

    /// One Character reserves each tier at most once a day.
    async fn boost(&self, unit: Unit, tier: u8, expected: ServiceCode) -> TestResult {
        let key = format!("store:xp-boost-{tier}");
        self.sell(
            unit,
            (&key, &key),
            StoreServiceEffect::XpBoost(tier.into()),
            &format!(
                "INSERT INTO game_store_service_purchases
                     (purchase_id,account_id,world_id,kind,amount,character_id,reset_epoch,
                      blessing_keys)
                 VALUES ('{{p}}','{{a}}','{{w}}','XP_BOOST',{tier},'{{c}}',1,'{{}}')"
            ),
            expected,
        )
        .await
    }
}

/// The server save that opens day `epoch` of the World.
fn world_day(epoch: i64) -> String {
    let at_ms = 1_792_756_800_000 + (epoch - 1) * 86_400_000;
    format!(
        "INSERT INTO game_world_reset_history
             (world_id,reset_epoch,reset_day,reset_at_unix_ms,committed_at_unix_ms)
         SELECT '{{w}}',{epoch},
             game_server_save_day(to_timestamp(ms/1000.0),false)-DATE '1970-01-01',ms,ms
         FROM (VALUES ({at_ms}::bigint)) reset(ms);"
    )
}
