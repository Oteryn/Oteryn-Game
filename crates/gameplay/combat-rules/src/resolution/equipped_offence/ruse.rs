//! Crystal 201189f8: configmanager.cpp:207-209,250-252, player.cpp:12185 and game.cpp:7226.

use super::EquippedOffence;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

impl EquippedOffence {
    /// Roll the equipped armor's chance once under the incoming hit's occurrence.
    #[must_use]
    pub fn dodges_with_ruse(
        &self,
        root: &GameplayDecisionRoot,
        occurrence: DecisionOccurrenceId,
    ) -> bool {
        if self.armor_tier == 0 {
            return false;
        }
        let tier = u64::from(self.armor_tier);
        // Keep the donor's seven fractional percent digits through Amplification.
        let base = 307_576 * tier * tier + 4_406_970 * tier + 260_000;
        let chance = base * (10_000 + self.boot_amplification()) / 1_000_000_000;
        // The donor truncates the threshold to hundredths of a percent and draws 0..=10000.
        deterministic_decision_u64(root, occurrence, "tier_ruse", 0)
            .is_ok_and(|draw| draw % 10_001 < chance)
    }
}
