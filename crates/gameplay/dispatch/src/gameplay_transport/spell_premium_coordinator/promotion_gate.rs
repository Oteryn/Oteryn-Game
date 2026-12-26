//! Promotion and Wheel share the native gate's transaction-scoped Premium decision.
use super::*;

impl crate::durability::daily_reward_delivery::DailyRewardPremiumGate for DailyRewardPremium<'_> {
    async fn current(
        &self,
        tx: &mut PremiumGateTx<'_>,
        account: [u8; 16],
    ) -> Result<bool, DurabilityError> {
        match self.0 {
            Some(owner) => {
                owner
                    .transaction_permission(tx, account, |status| status.gate().premium_current())
                    .await
            }
            None => Ok(false),
        }
    }
}
