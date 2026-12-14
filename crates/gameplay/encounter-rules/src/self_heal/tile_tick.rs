//! Periodic creature heals conditioned on a source item at the current position.

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileHealRule {
    pub creature: String,
    pub key: String,
    #[serde(rename = "source")]
    _source: String,
    pub item_id: u16,
    pub interval_us: u64,
    health_below_basis_points: u16,
    pub minimum: u64,
    pub maximum: u64,
    pub speech: String,
}

impl TileHealRule {
    pub fn eligible_health(&self, health: u64, maximum: u64) -> bool {
        health > 0
            && u128::from(health) * 10_000
                < u128::from(maximum) * u128::from(self.health_below_basis_points)
    }

    pub fn sequence(&self, now_us: u64) -> u64 {
        now_us / self.interval_us
    }

    pub fn next_tick(&self, now_us: u64) -> Option<u64> {
        self.sequence(now_us)
            .checked_add(1)?
            .checked_mul(self.interval_us)
    }

    pub fn magnitude(&self, roll: u64) -> u64 {
        self.minimum + roll % (self.maximum - self.minimum + 1)
    }
}

pub fn rules() -> &'static [TileHealRule] {
    static RULES: OnceLock<Vec<TileHealRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut rules: Vec<TileHealRule> = serde_json::from_str(include_str!(
            "../../../../../content/encounters/bosses/creature-tile-heals.json"
        ))
        .unwrap_or_default();
        rules.retain(|rule| {
            rule.item_id > 0
                && rule.interval_us > 0
                && (1..=10_000).contains(&rule.health_below_basis_points)
                && rule.minimum > 0
                && rule.minimum <= rule.maximum
                && rule.maximum <= i64::MAX as u64
        });
        rules
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_tick_retained_rule_uses_strict_threshold_and_inclusive_magnitude() {
        let [rule] = rules() else {
            assert_eq!(rules().len(), 1);
            return;
        };
        assert!(!rule.eligible_health(0, 10_000));
        assert!(!rule.eligible_health(10_000, 10_000));
        assert!(!rule.eligible_health(9_999, 10_000));
        assert!(rule.eligible_health(9_998, 10_000));
        assert_eq!(rule.magnitude(0), rule.minimum);
        assert_eq!(rule.magnitude(rule.maximum - rule.minimum), rule.maximum);
        assert_eq!(rule.sequence(rule.interval_us - 1), 0);
        assert_eq!(rule.next_tick(rule.interval_us), Some(2 * rule.interval_us));
    }
}
