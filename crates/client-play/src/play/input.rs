//! Chronological native play input queue.
use super::{PlayView, StepDir};
use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

/// A hotkey or click waiting for the session task. Steps do not wait here: see [`StepInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    Cast(NonZeroU32),
    CastAt(NonZeroU32, oteryn_session::SpellTargetPosition),
    TargetWalk(oteryn_session::ActorPosition),
}

const MAX_QUEUED_INPUTS: usize = 16;

/// The held direction keys and the one step they ask for, as OTClient's game_walk keeps them.
#[derive(Debug, Clone, Default)]
pub(super) struct StepInput {
    pub held: oteryn_client_ui::diagonal_movement::ArrowChord,
    /// The step to send when the last one has ended; a newer key press replaces it.
    pub wanted: Option<StepDir>,
    /// `wanted` repeats a key or joystick that is still held, so it never outlives the hold.
    pub repeated: bool,
    locked_until: Option<Instant>,
    /// How long after the last step the next one may go. A diagonal step waits longer than it
    /// is drawn.
    pub wait: Duration,
    /// How late the answers of this walk come, and what that adds to the step now drawn.
    pub pace: oteryn_client_simulation::pace::WalkPace,
    pub stretch: Duration,
    /// The moment the picture now being made shows.
    pub drawn_at: Option<Instant>,
    /// When the last turn was sent, and the key that is held for it.
    pub turned_at: Option<Instant>,
    pub turn_key: Option<oteryn_input_actions::KeyCode>,
    /// A turn answered while a step was drawn; it shows when the step ends.
    pub turn: Option<StepDir>,
    /// A click walk that takes more than one walk command.
    pub long_walk: Option<super::feature_0064_target_move::state::LongWalk>,
    /// A new world was entered and its first own position has not arrived.
    pub entering: bool,
    /// Where stairs led, and until when the player waits for the map of that floor.
    pub arriving: Option<(oteryn_session::ActorPosition, Instant)>,
}

impl StepInput {
    /// Sends no step for `wait`; a longer lock stays.
    pub fn lock(&mut self, now: Instant, wait: Duration) {
        self.locked_until = self.locked_until.max(now.checked_add(wait));
    }

    pub fn locked(&self, now: Instant) -> bool {
        self.arriving.is_some() || self.locked_until.is_some_and(|until| now < until)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn unlock(&mut self) {
        self.locked_until = None;
    }
}

impl PlayView {
    /// Coalesces consecutive repeats and reports saturation.
    pub(super) fn queue(&mut self, input: Input) {
        if self.death.dead || super::feature_0450_server_modal::view::active() {
            return;
        }
        if self.inputs.back() == Some(&input) {
            return;
        }
        // Only the last walk target counts.
        if matches!(input, Input::TargetWalk(_)) {
            self.inputs
                .retain(|waiting| !matches!(waiting, Input::TargetWalk(_)));
        }
        if self.inputs.len() >= MAX_QUEUED_INPUTS {
            self.action_line = Some(tr!(
                "Resolve the pending operation before starting another."
            ));
            return;
        }
        self.inputs.push_back(input);
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_step_holds_no_action_back_and_the_newest_step_wins()
    -> Result<(), oteryn_renderer::BatchError> {
        let mut view = super::super::tests::view()?;
        view.in_flight = true;
        view.arrow(StepDir::North);
        view.cast(NonZeroU32::MIN);
        view.arrow(StepDir::East);
        view.cast(NonZeroU32::MIN.saturating_add(1));
        view.arrow(StepDir::North);
        assert_eq!(
            view.inputs.iter().copied().collect::<Vec<_>>(),
            [
                Input::Cast(NonZeroU32::MIN),
                Input::Cast(NonZeroU32::MIN.saturating_add(1)),
            ]
        );
        assert_eq!(view.steps.wanted, Some(StepDir::North));
        Ok(())
    }

    #[test]
    fn the_newest_walk_target_replaces_a_waiting_one() -> Result<(), oteryn_renderer::BatchError> {
        let mut view = super::super::tests::view()?;
        let target = |x| oteryn_session::ActorPosition {
            x,
            y: 200,
            floor: 0,
        };
        view.queue(Input::TargetWalk(target(101)));
        view.cast(NonZeroU32::MIN);
        view.queue(Input::TargetWalk(target(102)));
        assert_eq!(
            view.inputs.iter().copied().collect::<Vec<_>>(),
            [Input::Cast(NonZeroU32::MIN), Input::TargetWalk(target(102))]
        );
        Ok(())
    }

    #[test]
    fn saturation_reports_rejection_and_preserves_logout() -> Result<(), oteryn_renderer::BatchError>
    {
        let mut view = super::super::tests::view()?;
        for slot in 0..MAX_QUEUED_INPUTS as u32 {
            view.queue(Input::Cast(NonZeroU32::MIN.saturating_add(slot)));
        }
        assert_eq!(view.inputs.len(), MAX_QUEUED_INPUTS);
        view.arrow(StepDir::South);
        assert_eq!(view.steps.wanted, Some(StepDir::South));
        assert!(view.action_line.is_none());
        view.queue(Input::Cast(NonZeroU32::MAX));
        assert!(view.action_line.is_some());
        let (link, mut commands, _) = super::super::play_channel();
        view.logout(&link);
        assert!(view.inputs.is_empty());
        assert_eq!(view.steps.wanted, None);
        assert_eq!(
            commands.try_recv(),
            Ok(crate::combat_input::PlayCommand::Logout)
        );
        Ok(())
    }
}
