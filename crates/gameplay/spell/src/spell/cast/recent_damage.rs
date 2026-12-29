//! Damage one runtime actor took in the last five minutes, for the PvP share of its death.
//! In memory only: a new runtime actor starts empty, and a respawn clears it.

/// Ten-second buckets; thirty of them are the five-minute window.
const BUCKET_US: u64 = 10_000_000;
const BUCKETS: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecentDamage {
    /// The absolute number of the newest bucket.
    newest: u64,
    buckets: [u32; BUCKETS as usize],
}

impl RecentDamage {
    /// Health and shield mana one hit removed at `now_us`.
    pub(in crate::spell) fn record(&mut self, now_us: u64, amount: u32) {
        if amount == 0 {
            return;
        }
        let bucket = (now_us / BUCKET_US).max(self.newest);
        for step in 0..(bucket - self.newest).min(BUCKETS) {
            self.buckets[((bucket - step) % BUCKETS) as usize] = 0;
        }
        self.newest = bucket;
        let held = &mut self.buckets[(bucket % BUCKETS) as usize];
        *held = held.saturating_add(amount);
    }

    /// A loss whose owner has no clock counts with the latest recorded hit.
    pub(in crate::spell) fn record_with_latest(&mut self, amount: u32) {
        self.record(self.newest.saturating_mul(BUCKET_US), amount);
    }

    /// The window that ends at the latest hit, which for a dead actor is the lethal one.
    pub(in crate::spell) fn total(&self) -> u64 {
        self.buckets.iter().copied().map(u64::from).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spell::Vocation;
    use crate::spell::actor_conditions::stage_agony_hit;
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
    use oteryn_simulation_determinism::SemanticTimeMicros;

    const SECOND: u64 = 1_000_000;

    #[test]
    fn hits_leave_the_window_after_five_minutes() {
        let mut damage = RecentDamage::default();
        damage.record(1_000 * SECOND, 7);
        damage.record(1_005 * SECOND, 3);
        damage.record(1_100 * SECOND, 20);
        assert_eq!(damage.total(), 30);
        damage.record(1_299 * SECOND, 1);
        assert_eq!(damage.total(), 31, "the oldest bucket is still inside");
        damage.record(1_300 * SECOND, 1);
        assert_eq!(damage.total(), 22, "only the oldest bucket ended");
        damage.record(9_000 * SECOND, 5);
        assert_eq!(damage.total(), 5, "a long pause clears every bucket");
    }

    #[test]
    fn a_bucket_saturates_and_an_untimed_loss_joins_the_latest_hit() {
        let mut damage = RecentDamage::default();
        damage.record(50 * SECOND, u32::MAX);
        damage.record(51 * SECOND, 1);
        assert_eq!(damage.total(), u64::from(u32::MAX));
        let mut damage = RecentDamage::default();
        damage.record(50 * SECOND, 4);
        damage.record_with_latest(6);
        assert_eq!(damage.total(), 10);
        damage.record(350 * SECOND, 1);
        assert_eq!(damage.total(), 1);
    }

    #[test]
    fn a_lethal_hit_keeps_the_total_for_the_death_and_the_respawn_clears_it() -> Result<(), String>
    {
        let facts = CharacterCastFacts {
            vocation: Vocation::Knight,
            level: 8,
            magic_level: 0,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        };
        let state = PlayerSpellState::new(facts, 0, 0).ok_or("actor")?;
        let (hurt, _) =
            stage_agony_hit(&state, 85, 60 * SECOND).map_err(|error| format!("{error:?}"))?;
        assert_eq!(hurt.recent_damage_total(), 85);
        let (dead, damage) =
            stage_agony_hit(&hurt, 500, 90 * SECOND).map_err(|error| format!("{error:?}"))?;
        assert_eq!(damage.health_after, 0);
        assert_eq!(dead.recent_damage_total(), 185, "overkill is no damage");
        let alive = dead
            .respawned(SemanticTimeMicros::from_micros(100 * SECOND))
            .ok_or("respawn")?;
        assert_eq!(alive.recent_damage_total(), 0);
        Ok(())
    }
}
