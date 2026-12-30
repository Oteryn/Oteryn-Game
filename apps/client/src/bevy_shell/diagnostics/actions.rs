//! The window's part of the action traces: input edges and the end of a frame.
use crate::play_trace::actions;
use bevy::prelude::*;

pub(super) fn install(app: &mut App) {
    app.add_systems(
        PreUpdate,
        input
            .after(bevy::input::InputSystems)
            .before(super::super::poll_owner),
    )
    .add_systems(Last, actions::complete);
}
fn input(keys: Option<Res<ButtonInput<KeyCode>>>, mouse: Option<Res<ButtonInput<MouseButton>>>) {
    if keys.is_some_and(|k| {
        k.get_just_pressed().next().is_some() || k.get_just_released().next().is_some()
    }) || mouse.is_some_and(|m| {
        m.get_just_pressed().next().is_some() || m.get_just_released().next().is_some()
    }) {
        actions::input_edge();
    }
}
