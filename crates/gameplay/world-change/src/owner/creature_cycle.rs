//! Timed World phases with Channel-local creature cohorts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cycle {
    pub generation: i64,
    pub started_ms: Option<i64>,
}

#[derive(Clone, Copy)]
pub struct Rule {
    pub key: &'static str,
    pub duration_ms: i64,
    pub wave_ms: i64,
    pub start_roll: u64,
    pub start_outcomes: u64,
    pub return_roll: u64,
    pub return_outcomes: u64,
    pub fallback_at_reset: bool,
    pub return_appearance: u16,
    pub return_creature: &'static str,
    pub stable: &'static [Cohort],
    pub escaped: &'static [Cohort],
}

#[derive(Clone, Copy)]
pub struct Cohort {
    pub from: [u16; 3],
    pub to: [u16; 3],
    pub creatures: &'static [(&'static str, u16)],
}

impl Cycle {
    pub fn start(self, now: i64) -> Self {
        Self {
            generation: self.generation.saturating_add(1),
            started_ms: Some(now),
        }
    }

    pub fn close(self) -> Self {
        Self {
            generation: self.generation.saturating_add(1),
            started_ms: None,
        }
    }

    pub fn wave(self, rule: Rule, now: i64) -> Option<u16> {
        let elapsed = now.checked_sub(self.started_ms?)?;
        if !(0..rule.duration_ms).contains(&elapsed) {
            return None;
        }
        u16::try_from(elapsed / rule.wave_ms).ok()
    }

    /// When the next wave starts or the cycle ends.
    pub fn next_change_ms(self, rule: Rule, now: i64) -> Option<i64> {
        let wave = i64::from(self.wave(rule, now)?);
        let next = rule.wave_ms.checked_mul(wave.checked_add(1)?)?;
        self.started_ms?.checked_add(next.min(rule.duration_ms))
    }

    pub fn expire(self, rule: Rule, now: i64) -> Self {
        if self
            .started_ms
            .is_some_and(|start| now >= start.saturating_add(rule.duration_ms))
        {
            self.close()
        } else {
            self
        }
    }

    pub fn paid_start(self, rule: Rule, now: i64, draw: u64) -> Self {
        if self.started_ms.is_none() && draw % rule.start_outcomes < rule.start_roll {
            self.start(now)
        } else {
            self
        }
    }

    pub fn stable_entry(self, rule: Rule, now: i64, draw: u64) -> Self {
        if self.wave(rule, now).is_some() && draw % rule.return_outcomes < rule.return_roll {
            self.close()
        } else {
            self
        }
    }
}

const HORSE: &str = "oteryn:creature.horse";
const GREY: &str = "oteryn:creature.grey_horse";
const BROWN: &str = "oteryn:creature.brown_horse";
const WILD: &str = "oteryn:creature.wild_horse";
const HOUR_MS: i64 = 3_600_000;

// Crystal 201189f8: horse_station_world_change.lua:1-55,
// horse_station.lua:44-76, and npc/palomino.lua:56-163.
pub const HORSE_STATION: Rule = Rule {
    key: "horse_station",
    duration_ms: 24 * HOUR_MS,
    wave_ms: 3 * HOUR_MS,
    start_roll: 3,
    start_outcomes: 10,
    return_roll: 1,
    return_outcomes: 30,
    fallback_at_reset: true,
    return_appearance: 31159,
    return_creature: HORSE,
    stable: &[
        Cohort {
            from: [32438, 32231, 7],
            to: [32442, 32238, 7],
            creatures: &[(HORSE, 3), (GREY, 1), (BROWN, 2)],
        },
        Cohort {
            from: [32846, 32114, 7],
            to: [32850, 32120, 7],
            creatures: &[(HORSE, 1), (GREY, 1), (BROWN, 1)],
        },
    ],
    escaped: &[
        Cohort {
            from: [32456, 32193, 7],
            to: [32491, 32261, 7],
            creatures: &[(WILD, 3), (HORSE, 3), (GREY, 3), (BROWN, 3)],
        },
        Cohort {
            from: [32431, 32240, 7],
            to: [32464, 32280, 7],
            creatures: &[(WILD, 3), (HORSE, 3), (GREY, 3), (BROWN, 3)],
        },
    ],
};

pub const HORSE_STATION_STABLED: &str = "horse_station/stabled";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_cycle_next_changes_at_its_wave_or_its_end() {
        let rule = HORSE_STATION;
        assert_eq!(Cycle::default().next_change_ms(rule, 5), None);
        let cycle = Cycle::default().start(1_000);
        let wave = Some(1_000 + rule.wave_ms);
        assert_eq!(cycle.next_change_ms(rule, 1_000), wave);
        assert_eq!(cycle.next_change_ms(rule, 999 + rule.wave_ms), wave);
        let end = 1_000 + rule.duration_ms;
        assert_eq!(cycle.next_change_ms(rule, end - 1), Some(end));
        assert_eq!(cycle.next_change_ms(rule, end), None);
    }
}
