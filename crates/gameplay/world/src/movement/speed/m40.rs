//! Shared source duration for ordinary movement and House custody.
use super::*;
use crate::movement::CardinalStep;
pub fn player_directional_step_duration(
    source: &impl GroundSpeedSource,
    onto: LogicalCell,
    speed: u16,
    direction: CardinalStep,
) -> Option<Duration> {
    // A positive friction can still truncate to zero milliseconds at high speed.
    player_step_duration(source, onto, speed)?
        .max(Duration::from_millis(SERVER_BEAT_MS))
        .checked_mul(direction.duration_multiplier())
}
