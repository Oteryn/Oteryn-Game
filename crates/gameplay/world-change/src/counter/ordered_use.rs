//! Ordered native Use transitions. The channel owner commits the returned state
//! and personal deadline together with the command receipt.

use serde::{Deserialize, Serialize};

use super::CounterError;

#[derive(Clone, Copy)]
pub struct Rules {
    pub steps: u8,
    pub chance_denominator: u64,
    pub failed_cooldown_ms: u64,
    pub final_step_guaranteed: bool,
    pub guard_count: u8,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub completed: u8,
    /// Older ordered receipts imply a contiguous prefix.
    #[serde(default)]
    pub completed_mask: u8,
    pub opened_ms: Option<u64>,
    pub boss_defeated: bool,
    pub defeated_guards: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Outcome {
    Advanced,
    Opened,
    Failed,
    Cooldown,
    OutOfOrder,
    PremiumRequired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Death {
    Boss,
    Guard(u8),
}

impl State {
    pub fn broken(self) -> u8 {
        if self.completed_mask == 0 {
            1u8.checked_shl(self.completed.into())
                .unwrap_or(0)
                .wrapping_sub(1)
        } else {
            self.completed_mask
        }
    }

    pub fn validate(self, rules: Rules) -> Result<(), CounterError> {
        if rules.steps == 0
            || rules.steps > 8
            || self.broken().count_ones() != u32::from(self.completed)
            || u16::from(self.broken()) >> rules.steps != 0
            || rules.chance_denominator == 0
            || rules.guard_count >= 64
            || self.completed > rules.steps
            || (self.completed == rules.steps) != self.opened_ms.is_some()
            || (self.boss_defeated && self.opened_ms.is_none())
            || (!self.boss_defeated && self.defeated_guards != 0)
            || self.defeated_guards >> rules.guard_count != 0
        {
            return Err(CounterError::InvalidState);
        }
        Ok(())
    }

    /// Selection is independent of the count. The last remaining member opens the event.
    pub fn attempt_any(
        &mut self,
        rules: Rules,
        step: u8,
        now_ms: u64,
        retry_at_ms: u64,
        draw: impl FnOnce() -> u64,
    ) -> Result<(Outcome, Option<u64>), CounterError> {
        self.validate(rules)?;
        let mask = self.broken();
        if step >= rules.steps || mask & (1 << step) != 0 {
            return Ok((Outcome::OutOfOrder, None));
        }
        let result = self.attempt(rules, self.completed, now_ms, retry_at_ms, draw)?;
        if result.0 == Outcome::Advanced {
            self.completed_mask = mask | (1 << step);
            if self.opened_ms.is_some() {
                return Ok((Outcome::Opened, None));
            }
        }
        Ok(result)
    }

    /// Steps are zero-based and only a guaranteed final step bypasses the draw.
    pub fn attempt(
        &mut self,
        rules: Rules,
        step: u8,
        now_ms: u64,
        retry_at_ms: u64,
        draw: impl FnOnce() -> u64,
    ) -> Result<(Outcome, Option<u64>), CounterError> {
        self.validate(rules)?;
        if step != self.completed || step >= rules.steps {
            return Ok((Outcome::OutOfOrder, None));
        }
        if now_ms < retry_at_ms {
            return Ok((Outcome::Cooldown, None));
        }
        let final_step = step + 1 == rules.steps;
        let guaranteed = final_step && rules.final_step_guaranteed;
        if !guaranteed && !draw().is_multiple_of(rules.chance_denominator) {
            let deadline = now_ms
                .checked_add(rules.failed_cooldown_ms)
                .ok_or(CounterError::Overflow)?;
            return Ok((Outcome::Failed, Some(deadline)));
        }
        self.completed += 1;
        if final_step {
            self.opened_ms = Some(now_ms);
        }
        Ok((Outcome::Advanced, None))
    }

    pub fn record_death(&mut self, rules: Rules, death: Death, at: u64) -> bool {
        if !self.opened_ms.is_some_and(|opened| opened <= at) {
            return false;
        }
        match death {
            Death::Boss if !self.boss_defeated => self.boss_defeated = true,
            Death::Guard(slot)
                if self.boss_defeated
                    && slot < rules.guard_count
                    && slot < 64
                    && self.defeated_guards & (1 << slot) == 0 =>
            {
                self.defeated_guards |= 1 << slot;
            }
            _ => return false,
        }
        true
    }
}

pub mod mummy;
pub use mummy::entry_route;

#[cfg(test)]
mod tests {
    use super::{mummy::*, *};

    #[test]
    fn ordered_use_native_members_use_the_correct_floor_convention() -> Result<(), CounterError> {
        let binding = bindings().ok_or(CounterError::InvalidState)?;
        assert!(binding.jars.iter().all(|jar| jar.cell().2 < 0));
        assert!(binding.walls.iter().all(|wall| wall.cell().2 < 0));
        for (index, (home, creature)) in binding.homes().enumerate() {
            assert!(home.2 > 0);
            let expected = if index == 0 {
                Death::Boss
            } else {
                Death::Guard(u8::try_from(index - 1).map_err(|_| CounterError::InvalidState)?)
            };
            assert_eq!(binding.death(home, creature), Some(expected));
            assert_eq!(binding.death((home.0, home.1, -home.2), creature), None);
        }
        Ok(())
    }

    #[test]
    fn ordered_use_failed_attempt_and_cooldown_do_not_advance() -> Result<(), CounterError> {
        let mut state = State::default();
        assert_eq!(
            state.attempt(RULES, 1, 100, 0, || 0)?,
            (Outcome::OutOfOrder, None)
        );
        let deadline = 100 + RULES.failed_cooldown_ms;
        assert_eq!(
            state.attempt(RULES, 0, 100, 0, || 1)?,
            (Outcome::Failed, Some(deadline))
        );
        assert_eq!(
            state.attempt(RULES, 0, deadline - 1, deadline, || 0)?,
            (Outcome::Cooldown, None)
        );
        assert_eq!(state, State::default());
        assert_eq!(
            state.attempt(RULES, 0, deadline, deadline, || 0)?,
            (Outcome::Advanced, None)
        );
        assert_eq!(state.completed, 1);
        Ok(())
    }

    #[test]
    fn ordered_use_final_jar_opens_once_and_defeats_are_slot_scoped() -> Result<(), CounterError> {
        let mut state = State::default();
        let opened = 100;
        for step in 0..RULES.steps {
            let draw = || u64::from(step + 1 == RULES.steps);
            assert_eq!(
                state
                    .attempt(
                        Rules {
                            final_step_guaranteed: true,
                            ..RULES
                        },
                        step,
                        opened,
                        0,
                        draw
                    )?
                    .0,
                Outcome::Advanced
            );
        }
        assert_eq!(
            state
                .attempt(RULES, RULES.steps - 1, opened + 1, 0, || 0)?
                .0,
            Outcome::OutOfOrder
        );
        assert_eq!(walls(state, opened), (false, false));
        assert_eq!(walls(state, opened + WALL_MS - 1), (false, false));
        assert_eq!(walls(state, opened + WALL_MS), (true, false));
        assert_eq!(walls(state, opened + BARRIER_MS), (true, true));
        assert!(active_spawn(state, Death::Boss));
        assert!(!state.record_death(RULES, Death::Guard(0), opened));
        assert!(!state.record_death(RULES, Death::Boss, opened - 1));
        assert!(state.record_death(RULES, Death::Boss, opened));
        assert!(!state.record_death(RULES, Death::Boss, opened));
        assert!(!active_spawn(state, Death::Boss));
        for slot in 0..RULES.guard_count {
            let guard = Death::Guard(slot);
            assert!(active_spawn(state, guard));
            assert!(state.record_death(RULES, guard, opened));
            assert!(!state.record_death(RULES, guard, opened));
            assert!(!active_spawn(state, guard));
        }
        assert!(!state.record_death(RULES, Death::Guard(RULES.guard_count), opened));
        state.validate(RULES)
    }
}
