use super::{CounterError, CounterKind, CounterState};

impl CounterState {
    /// The save day can be 23 or 25 hours. Draw strictly between the two saves.
    /// A closed phase without a deadline is a collapse, not a pending opening.
    pub fn schedule_opening(
        self,
        kind: CounterKind,
        world: &[u8; 16],
        activated: u64,
        next_save: u64,
    ) -> Result<Self, CounterError> {
        if kind != CounterKind::MagesTower || self.stage != 1 {
            return Ok(self);
        }
        let width = next_save.saturating_sub(activated).saturating_sub(1);
        if width == 0 {
            return Ok(self);
        }
        let draw = crate::daily::draw_for_epoch(world, self.epoch, kind.key());
        let mut next = self;
        next.stage = 4;
        next.deadline_ms = Some(activated + 1 + draw % width);
        self.finish(next, kind)
    }
}

#[test]
fn daily_opening_is_stable_until_the_next_save() -> Result<(), CounterError> {
    let kind = CounterKind::MagesTower;
    let schedule =
        |epoch| CounterState::new(kind, epoch, false).schedule_opening(kind, &[3; 16], 100, 100000);
    let pending = schedule(1)?;
    assert_eq!(pending.stage, 4);
    assert_eq!(pending, schedule(1)?);
    assert_ne!(pending.deadline_ms, schedule(2)?.deadline_ms);
    let opens = pending.deadline_ms.ok_or(CounterError::InvalidState)?;
    assert!((101..100000).contains(&opens));
    assert_eq!(pending.tick(kind, opens - 1)?, pending);
    assert_eq!(pending.tick(kind, opens)?.stage, 1);
    Ok(())
}
