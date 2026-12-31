//! How long to draw each step of a long walk.
//!
//! The server counts the wait for the next step from the moment the last one was stored, so its
//! steps come a little later than their nominal duration says, each time by another amount. A
//! client that draws every step in the nominal time runs into that delay on each tile: the
//! player stands, walks, stands. Drawn at the pace the answers really come, the same walk flows.

use std::time::Duration;

/// The most a step is drawn longer, in percent of its nominal duration.
const MOST: u32 = 35;
/// The part of the step, in percent, by which its answer should be here.
const ANSWERED_BY: u32 = 50;
/// How much of the delay beyond that the next step makes up, in percent.
const CORRECTION: u32 = 70;

/// The delay the walk carries from one step to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WalkPace {
    behind: Duration,
}

impl WalkPace {
    /// The answer of a step drawn over `drawn` came `after` its start.
    pub fn answered(&mut self, after: Duration, drawn: Duration) {
        self.behind = after.saturating_sub(drawn * ANSWERED_BY / 100);
    }

    /// The player stood or jumped: the next step starts a new walk.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// What to add to the `nominal` duration of the next step.
    #[must_use]
    pub fn stretch(&self, nominal: Duration) -> Duration {
        (self.behind * CORRECTION / 100).min(nominal * MOST / 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: u32 = 550;
    /// How late the server ran each step of a walk measured in the live world, in ms.
    const LATE: [u32; 16] = [
        10, 190, 80, 245, 125, 0, 50, 40, 120, 90, 60, 210, 30, 150, 70, 100,
    ];

    /// Walks over `LATE` a few times and returns how long the player stood between the steps
    /// and how long it walked, in ms.
    fn walk(paced: bool) -> (u32, u32) {
        const WIRE: u32 = 30;
        let mut pace = WalkPace::default();
        let (mut start, mut due, mut stood) = (0, 0, 0);
        for late in LATE.into_iter().cycle().take(64) {
            let nominal = Duration::from_millis(u64::from(STEP));
            let stretch = if paced {
                pace.stretch(nominal)
            } else {
                Duration::ZERO
            };
            let drawn = STEP + u32::try_from(stretch.as_millis()).unwrap_or(u32::MAX);
            let ran = due.max(start + WIRE) + late;
            due = ran + STEP;
            let answer = ran + WIRE;
            pace.answered(
                Duration::from_millis(u64::from(answer - start)),
                nominal + stretch,
            );
            let end = start + drawn;
            stood += answer.saturating_sub(end);
            start = answer.max(end);
        }
        (stood, start)
    }

    #[test]
    fn a_walk_whose_answers_come_late_hardly_stops_and_takes_no_longer() {
        let (stood_before, before) = walk(false);
        let (stood, took) = walk(true);
        assert!(
            stood_before > 4_000,
            "the server is late: {stood_before} ms"
        );
        assert!(
            stood < stood_before / 10,
            "the player still stood {stood} ms"
        );
        assert!(
            took < before + u32::try_from(STEP).unwrap_or(STEP),
            "{took} ms, not {before}"
        );
    }

    #[test]
    fn a_step_answered_in_time_is_drawn_in_its_own_time() {
        let mut pace = WalkPace::default();
        let step = Duration::from_millis(u64::from(STEP));
        pace.answered(Duration::from_millis(120), step);
        assert_eq!(pace.stretch(step), Duration::ZERO);
        pace.answered(Duration::from_secs(9), step);
        assert_eq!(pace.stretch(step), step * MOST / 100);
        pace.reset();
        assert_eq!(pace.stretch(step), Duration::ZERO);
    }
}
