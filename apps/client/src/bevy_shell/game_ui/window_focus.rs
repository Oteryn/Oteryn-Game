//! What has the keyboard inside a window: the answer of a question and a search field that stays
//! under the player's fingers while its window is drawn again.
use bevy::{
    ecs::lifecycle::{Add, Remove},
    input_focus::{FocusCause, InputFocus},
    prelude::*,
};

/// The button that Enter presses as soon as its question is open.
#[derive(Component)]
pub(in crate::bevy_shell) struct DefaultButton;

/// A text field that filters its window while the player types: its new copy under the same
/// name takes the keyboard over from the old one.
#[derive(Component)]
pub(in crate::bevy_shell) struct KeepFocus(pub &'static str);

/// The field that lost its entity in this frame.
#[derive(Resource, Default)]
struct Left(Option<&'static str>);

pub(super) fn install(app: &mut App) {
    app.init_resource::<InputFocus>()
        .init_resource::<Left>()
        .add_observer(answer)
        .add_observer(leave)
        .add_observer(restore)
        .add_systems(First, forget);
}
fn answer(event: On<Add<DefaultButton>>, mut focus: ResMut<InputFocus>, mut left: ResMut<Left>) {
    left.0 = None;
    focus.set(event.entity, FocusCause::Navigated);
}
fn leave(
    event: On<Remove<KeepFocus>>,
    fields: Query<&KeepFocus>,
    focus: Res<InputFocus>,
    mut left: ResMut<Left>,
) {
    if focus.get() == Some(event.entity)
        && let Ok(field) = fields.get(event.entity)
    {
        left.0 = Some(field.0);
    }
}
fn restore(
    event: On<Add<KeepFocus>>,
    fields: Query<&KeepFocus>,
    mut focus: ResMut<InputFocus>,
    mut left: ResMut<Left>,
) {
    if let Ok(field) = fields.get(event.entity)
        && left.0 == Some(field.0)
    {
        left.0 = None;
        focus.set(event.entity, FocusCause::Navigated);
    }
}
fn forget(mut left: ResMut<Left>) {
    if left.0.is_some() {
        left.0 = None;
    }
}
