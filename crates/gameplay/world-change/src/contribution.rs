//! Save-bound phases driven by committed, World-wide item contributions.
type Key = &'static str;
crate::content_constants! {
    "../../../../content/encounters/world-changes/twisted-waters.json",
    corpse_pollution: u64,
    corpse: Key,
    catch_ms: i64,
    x: (u16,u16),
    y: (u16,u16),
    floor: i8,
    clean: u16,
    dirty: u16,
    stinking: u16,
}

use serde::{Deserialize, Serialize};

pub const CORPSE_POLLUTION: u64 = FACTS.corpse_pollution;
pub const CORPSE: &str = FACTS.corpse;
pub const PERSONAL_CATCH_INTERVAL_MS: i64 = FACTS.catch_ms;

/// One step toward the upper or lower bound per World save.
pub fn threshold_stage(stage: u8, maximum: u8, tally: u64, threshold: u64) -> u8 {
    if tally >= threshold {
        stage.saturating_add(1).min(maximum)
    } else {
        stage.saturating_sub(1)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LakeState {
    #[default]
    Clean,
    Dirty,
    Stinking,
}

impl LakeState {
    pub fn at_save(self, corpses: u64) -> Self {
        match threshold_stage(self as u8, Self::Stinking as u8, corpses, CORPSE_POLLUTION) {
            0 => Self::Clean,
            1 => Self::Dirty,
            _ => Self::Stinking,
        }
    }

    /// Exact bounds of the B3 lake component selected in WORLDCHG-Q.
    pub fn contains(x: u16, y: u16, floor: i8) -> bool {
        floor == FACTS.floor
            && (FACTS.x.0..=FACTS.x.1).contains(&x)
            && (FACTS.y.0..=FACTS.y.1).contains(&y)
    }

    pub const fn water(self) -> u16 {
        match self {
            Self::Clean => FACTS.clean,
            Self::Dirty => FACTS.dirty,
            Self::Stinking => FACTS.stinking,
        }
    }
}

pub fn can_catch_shimmer(now_ms: i64, last_catch_ms: Option<i64>) -> bool {
    last_catch_ms.is_none_or(|last| {
        now_ms
            .checked_sub(last)
            .is_some_and(|elapsed| elapsed >= PERSONAL_CATCH_INTERVAL_MS)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twisted_waters_save_threshold_recovery_and_cooldown() {
        assert_eq!(
            LakeState::Clean.at_save(CORPSE_POLLUTION - 1),
            LakeState::Clean
        );
        let dirty = LakeState::Clean.at_save(CORPSE_POLLUTION);
        assert_eq!(dirty, LakeState::Dirty);
        let stinking = dirty.at_save(CORPSE_POLLUTION);
        assert_eq!(stinking, LakeState::Stinking);
        assert_eq!(stinking.at_save(0).at_save(0), LakeState::Clean);
        assert!(!can_catch_shimmer(PERSONAL_CATCH_INTERVAL_MS - 1, Some(0)));
        assert!(can_catch_shimmer(PERSONAL_CATCH_INTERVAL_MS, Some(0)));
    }
}
