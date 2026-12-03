//! Winter 2026 Elite Bounty damage modifiers. Callers qualify the task owner and race.

/// Apply the owner's 25% damage penalty to a signed damage component.
pub fn outgoing_component(amount: i64) -> i64 {
    amount / 4 * 3 + amount % 4 * 3 / 4
}

/// Apply the same penalty to an unsigned magnitude or damage percentage.
pub fn outgoing(amount: u32) -> u32 {
    amount - amount.div_ceil(4)
}

/// Elite creatures deal 75% additional damage to their task owner.
pub fn incoming(amount: u32) -> u32 {
    amount.saturating_add(outgoing(amount))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_round_per_component_and_saturate_only_the_final_result() {
        assert_eq!([0, 1, 2, 3, 4, 10].map(outgoing), [0, 0, 1, 2, 3, 7]);
        assert_eq!([0, 1, 2, 3, 4, 10].map(incoming), [0, 1, 3, 5, 7, 17]);
        assert_eq!(incoming(u32::MAX), u32::MAX);
        assert_eq!(outgoing_component(i64::MAX), (i64::MAX / 4) * 3 + 2);
        assert_eq!(outgoing_component(i64::MIN), (i64::MIN / 4) * 3);
    }
}
