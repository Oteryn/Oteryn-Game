//! C18b: ordinary spell cursor casts use the existing spell command, never the rune path.
use crate::combat::CombatCommand;
use crate::spell::SpellFeedback;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    CastOutcome, Session, SessionError, SessionStream, SpellTarget, SpellTargetPosition,
};
use std::num::NonZeroU32;

pub async fn cast_at<S: SessionStream>(
    session: &mut Session<S>,
    feedback: &mut SpellFeedback,
    spell: NonZeroU32,
    position: SpellTargetPosition,
) -> Result<CastOutcome, SessionError> {
    let outcome = session
        .cast_spell(spell, SpellTarget::Position(position), false)
        .await?;
    feedback.record(outcome.disposition);
    Ok(outcome)
}

/// Apply one normalized cursor-selection input, returning whether it armed a digit.
pub fn select(selection: &mut Option<NonZeroU32>, event: &NormalizedInputEvent) -> bool {
    match event {
        NormalizedInputEvent::DeviceLost
        | NormalizedInputEvent::FocusChanged { focused: false }
        | NormalizedInputEvent::CaptureChanged { captured: false }
        | NormalizedInputEvent::Key {
            code: KeyCode::ESCAPE,
            ..
        } => {
            *selection = None;
        }
        NormalizedInputEvent::Key {
            code,
            state: ButtonState::Pressed,
            modifiers,
            repeat: false,
        } if *modifiers == Modifiers::one(Modifier::Shift) => {
            let digit = match code.get() {
                30..=38 => u32::from(code.get() - 29),
                39 => 0,
                _ => return false,
            };
            *selection = selection
                .map_or(0, NonZeroU32::get)
                .checked_mul(10)
                .and_then(|value| value.checked_add(digit))
                .and_then(NonZeroU32::new);
            return true;
        }
        _ => {}
    }
    false
}

/// Resolve a world click against the one-shot selection.
pub fn click(
    selection: &mut Option<NonZeroU32>,
    position: SpellTargetPosition,
) -> Option<CombatCommand> {
    selection
        .take()
        .map(|spell| CombatCommand::CastAt { spell, position })
}
