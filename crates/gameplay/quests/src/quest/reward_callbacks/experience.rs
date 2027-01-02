use super::RewardCallback;

impl RewardCallback {
    /// Resolve the amount once, while the writer holds the progression row.
    pub fn experience_at_level(&self, level: i64) -> Option<i64> {
        let amount = self.experience?;
        let total = if self.experience_per_level {
            amount.checked_mul(level)?
        } else {
            amount
        };
        (1..=super::super::QUESTGATE0_RL_05)
            .contains(&total)
            .then_some(total)
    }
}

#[test]
fn fixed_and_scaled_rewards_have_distinct_plans_and_checked_amounts() -> Result<(), String> {
    let mut row = super::load()?.into_iter().next().ok_or("reward")?;
    row.experience = Some(20);
    row.experience_per_level = false;
    let fixed = super::reward_rule_key(&row)?;
    assert_eq!(row.experience_at_level(8), Some(20));
    row.experience_per_level = true;
    assert_ne!(fixed, super::reward_rule_key(&row)?);
    assert_eq!(row.experience_at_level(8), Some(160));
    assert_eq!(row.experience_at_level(0), None);
    assert_eq!(row.experience_at_level(i64::MAX), None);
    assert_eq!(
        row.experience_at_level(super::super::QUESTGATE0_RL_05),
        None
    );
    Ok(())
}
