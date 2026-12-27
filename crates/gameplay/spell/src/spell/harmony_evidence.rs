//! Qualification evidence of the damage rolls that a Harmony spender multiplied.
//!
//! The roll happens while the cast is planned and its session is not known there, so the last rolls
//! wait here until the committed hit with the same rolled value names its cast.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use super::harmony::HarmonyMultiplier;

const KEPT_ROLLS: usize = 256;

static ROLLS: Mutex<VecDeque<HarmonyRoll>> = Mutex::new(VecDeque::new());

/// One roll between the multiplied bounds of a damage formula.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarmonyRoll {
    /// The formula's bounds before the multiplier.
    pub low: u64,
    pub high: u64,
    /// The multiplier over [`super::harmony::MULTIPLIER_DENOMINATOR`].
    pub numerator: u64,
    pub rolled: u64,
}

pub(super) fn record((low, high): (i64, i64), multiplier: HarmonyMultiplier, rolled: i64) {
    if multiplier == HarmonyMultiplier::ONE {
        return;
    }
    let mut rolls = ROLLS.lock().unwrap_or_else(PoisonError::into_inner);
    if rolls.len() == KEPT_ROLLS {
        rolls.pop_front();
    }
    rolls.push_back(HarmonyRoll {
        low: low.unsigned_abs(),
        high: high.unsigned_abs(),
        numerator: multiplier.numerator(),
        rolled: rolled.unsigned_abs(),
    });
}

/// The newest multiplied roll of exactly this value.
pub(super) fn latest(rolled: i64) -> Option<HarmonyRoll> {
    ROLLS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .rev()
        .find(|roll| roll.rolled == rolled.unsigned_abs())
        .copied()
}

#[cfg(test)]
#[allow(clippy::expect_used)] // a refused fixture value fails the test
mod tests {
    use super::*;

    #[test]
    fn a_multiplied_roll_is_found_by_its_value_and_a_plain_one_is_not_kept() {
        let multiplier = HarmonyMultiplier::new(300, 3, false, false).expect("charges");
        record((23, 29), HarmonyMultiplier::ONE, 7_000_001);
        record((23, 29), multiplier, 7_000_002);
        assert_eq!(latest(7_000_001), None);
        assert_eq!(
            latest(7_000_002),
            Some(HarmonyRoll {
                low: 23,
                high: 29,
                numerator: multiplier.numerator(),
                rolled: 7_000_002,
            })
        );
    }
}
