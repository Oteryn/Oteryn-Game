//! Personal loot uses the frozen contribution census and the original immutable table.
//! The ordinary corpse carries no reward loot.
#[cfg(test)]
use super::*;
#[cfg(test)]
use crate::domain::item_definition::ItemDefinitionFacts;
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::boss_encounter::reward_chest::{BossRewardDeath, scoped_death_id};
#[cfg(test)]
use crate::durability::item_mint::TypedDefinitionRef;
use crate::gameplay_transport::ComposedFreshAdmission;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;
#[cfg(test)]
use oteryn_gameplay_items::loot_plan::LootPlan;
#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::boss_reward_settlement::{
    PlanError, materialize_plan, pity_loot_table, plan_personal_death_with_slots,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::boss_reward_settlement::{personal_death_id};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "bounded owner settlement test fixtures")]
#[path = "boss_reward_settlement_tests.rs"]
mod tests;

#[cfg(test)]
fn plan_personal_death(
    death: [u8; 16],
    boss_key: &str,
    frozen: &boss_reward_contribution::FrozenBossDeath,
    facts: impl Fn(&TypedDefinitionRef) -> Option<ItemDefinitionFacts>,
) -> Result<BossRewardDeath, PlanError> {
    plan_personal_death_with_slots(
        death,
        boss_key,
        frozen,
        facts,
        &[],
        &[],
        (|_: &str| false, None),
    )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A false result terminally refuses the frozen reward plan. Durability errors can retry.
    pub(in crate::gameplay_transport) async fn prepare_boss_rewards(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<bool, DurabilityError> {
        self.monsters().prepare_boss_rewards(entry).await
    }

    pub(super) async fn settle_activity_boss_defeat(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<(), DurabilityError> {
        self.monsters().settle_activity_boss_defeat(entry).await
    }
}
