//! A drag that the player has not finished yet, and the tooltip beside the resting pointer.
use super::{Client, TestResult};
use bevy::{input::ButtonState, prelude::*};

impl Client {
    /// Presses on one control and moves over another with the button still down.
    pub fn hold_drag(
        &mut self,
        (what, find): (&str, impl Fn(&mut App) -> Option<Entity>),
        (onto, target): (&str, impl Fn(&mut App) -> Option<Entity>),
    ) -> TestResult<Vec2> {
        let (_, end) = self.shown(onto, &target)?;
        self.hold_drag_to((what, find), end.center())
    }

    /// Presses on a control and moves to a window pixel with the button still down.
    pub fn hold_drag_to(
        &mut self,
        (what, find): (&str, impl Fn(&mut App) -> Option<Entity>),
        to: Vec2,
    ) -> TestResult<Vec2> {
        let from = self.reach(what, find)?;
        let to = to.round();
        self.button(ButtonState::Pressed)?;
        for step in 1..=4_u8 {
            self.move_to(from.lerp(to, f32::from(step) / 4.).round())?;
        }
        Ok(to)
    }

    /// Presses on a control and keeps the button down there.
    pub fn hold_down(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.reach(what, find)?;
        self.button(ButtonState::Pressed)
    }

    /// Lets the button of `hold` or `hold_drag` go where the pointer is.
    pub fn drop_held(&mut self) -> TestResult {
        self.button(ButtonState::Released)
    }

    /// Rests the pointer on a control until the player reads a tooltip, and returns its text.
    pub fn tooltip_of(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult<String> {
        self.reach(what, find)?;
        let mut seen = None;
        self.wait("the tooltip", |app| {
            seen = crate::bevy_shell::hints::shown_text(app);
            seen.is_some()
        })?;
        seen.ok_or_else(|| "the tooltip".into())
    }
}
