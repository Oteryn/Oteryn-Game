//! Reset-scoped shared barriers. Physical hits and personal claims are committed
//! by the quest writer under its current Character, map, and World fences.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Breach {
    pub interval: u64,
    pub hits: u64,
}

pub const NIMMERSATT_KEY: &str = crate::counter::CounterKind::Nimmersatt.key();

// EN 1082105: approximately six months. The retained authored recipe uses
// twenty snowballs; use that same budget for the entire World.
pub(crate) const NIMMERSATT: Breach = Breach {
    interval: 182,
    hits: 20,
};

impl Breach {
    pub const fn stage_at_reset(self, epoch: u64) -> u8 {
        (epoch != 0 && epoch.is_multiple_of(self.interval)) as u8
    }

    pub fn valid(self, stage: u8, hits: u64) -> bool {
        match stage {
            0 => hits == 0,
            1 => hits < self.hits,
            2 => hits == self.hits,
            _ => false,
        }
    }

    pub fn hit(self, stage: u8, hits: u64) -> Option<(u8, u64)> {
        if stage != 1 || !self.valid(stage, hits) {
            return None;
        }
        let hits = hits + 1;
        Some((if hits == self.hits { 2 } else { 1 }, hits))
    }
}

/// Retained raid bulletin (EN 1107807), published through the World-event reader.
pub fn announcement(day: &crate::daily::DailyWorldChanges) -> Option<&'static str> {
    crate::owner::is_active(day, "nimmersatts_lair@1").then_some(
        "The dragon Nimmersatt is distracted! Help to breach its lair! Join the heist at the coast north of Carlin!",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counter::{CounterError, CounterKind, CounterState, Credit, Parameters};

    #[test]
    fn nimmersatt_counter_opens_once_at_threshold_and_clears_on_save() -> Result<(), CounterError> {
        let kind = CounterKind::Nimmersatt;
        let parameters = Parameters::default();
        let before = CounterState::new(kind, NIMMERSATT.interval - 1, false);
        assert_eq!(
            before.credit(kind, Credit::BreachHit, &parameters, 0),
            Err(CounterError::InvalidCredit)
        );
        let mut active = before.at_save(kind, NIMMERSATT.interval, false, &parameters, 0)?;
        assert_eq!(active.stage, 1);
        for hits in 1..=NIMMERSATT.hits {
            assert_eq!(active.stage, 1);
            active = active.credit(kind, Credit::BreachHit, &parameters, 0)?;
            assert_eq!(active.counts[0], hits);
        }
        assert_eq!(active.stage, 2);
        assert_eq!(
            active.credit(kind, Credit::BreachHit, &parameters, 0),
            Err(CounterError::InvalidCredit)
        );
        let expired = active.at_save(kind, NIMMERSATT.interval + 1, false, &parameters, 0)?;
        assert_eq!((expired.stage, expired.counts), (0, [0; 3]));
        assert!(expired.credit_generation > active.credit_generation);
        Ok(())
    }
}
