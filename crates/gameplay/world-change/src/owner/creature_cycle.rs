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

// HORSE_STATION is a public Rule passed by value. Its cohorts borrow the
// fixed-size arrays parsed at compile time rather than allocating per wave.
struct Group<const N: usize> {
    from: [u16; 3],
    to: [u16; 3],
    creatures: [(&'static str, u16); N],
}
impl<const N: usize> Group<N> {
    const fn read(r: &mut crate::daily::Facts) -> Self {
        r.token(b'[');
        let from = r.point();
        r.token(b',');
        let to = r.point();
        r.token(b',');
        r.token(b'[');
        let mut creatures = [("", 0); N];
        let mut i = 0;
        while i < N {
            if i > 0 {
                r.token(b',');
            }
            r.token(b'[');
            let key = r.text();
            r.token(b',');
            let count = r.number();
            r.token(b']');
            creatures[i] = (key, count);
            i += 1;
        }
        r.token(b']');
        r.token(b']');
        Self {
            from,
            to,
            creatures,
        }
    }
    const fn pair(r: &mut crate::daily::Facts) -> [Self; 2] {
        r.token(b'[');
        let a = Self::read(r);
        r.token(b',');
        let b = Self::read(r);
        r.token(b']');
        [a, b]
    }
    const fn cohort(&'static self) -> Cohort {
        Cohort {
            from: self.from,
            to: self.to,
            creatures: &self.creatures,
        }
    }
}
struct HorseStation {
    stable: [Group<3>; 2],
    escaped: [Group<4>; 2],
    duration_hours: u16,
    wave_hours: u16,
    start_roll: u16,
    start_outcomes: u16,
    return_roll: u16,
    return_outcomes: u16,
    return_appearance: u16,
}
const STATION: HorseStation = {
    let mut r = crate::daily::Facts::new(include_str!(
        "../../../../../content/encounters/world-changes/horse-station.json"
    ));
    r.start();
    r.field("stable");
    let stable = Group::pair(&mut r);
    r.field("escaped");
    let escaped = Group::pair(&mut r);
    r.field("duration_hours");
    let duration_hours = r.number();
    r.field("wave_hours");
    let wave_hours = r.number();
    r.field("start_roll");
    let start_roll = r.number();
    r.field("start_outcomes");
    let start_outcomes = r.number();
    r.field("return_roll");
    let return_roll = r.number();
    r.field("return_outcomes");
    let return_outcomes = r.number();
    r.field("return_appearance");
    let return_appearance = r.number();
    r.finish();
    HorseStation {
        stable,
        escaped,
        duration_hours,
        wave_hours,
        start_roll,
        start_outcomes,
        return_roll,
        return_outcomes,
        return_appearance,
    }
};
const HOUR_MS: i64 = 3_600_000;

// Crystal 201189f8: horse_station_world_change.lua:1-55,
// horse_station.lua:44-76, and npc/palomino.lua:56-163.
pub const HORSE_STATION: Rule = Rule {
    key: "horse_station",
    duration_ms: STATION.duration_hours as i64 * HOUR_MS,
    wave_ms: STATION.wave_hours as i64 * HOUR_MS,
    start_roll: STATION.start_roll as u64,
    start_outcomes: STATION.start_outcomes as u64,
    return_roll: STATION.return_roll as u64,
    return_outcomes: STATION.return_outcomes as u64,
    fallback_at_reset: true,
    return_appearance: STATION.return_appearance,
    return_creature: STATION.stable[0].creatures[0].0,
    stable: &[STATION.stable[0].cohort(), STATION.stable[1].cohort()],
    escaped: &[STATION.escaped[0].cohort(), STATION.escaped[1].cohort()],
};

pub const HORSE_STATION_STABLED: &str = "horse_station/stabled";

#[cfg(test)]
#[test]
fn horse_station_catalogue_invariants() {
    let rule = HORSE_STATION;
    assert_eq!(rule.stable.len() + rule.escaped.len(), 4);
    for cohort in rule.stable.iter().chain(rule.escaped) {
        assert!(cohort.from.iter().zip(cohort.to).all(|(lo, hi)| *lo <= hi));
        assert_eq!(
            cohort
                .creatures
                .iter()
                .map(|c| c.0)
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            cohort.creatures.len()
        );
    }
}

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
