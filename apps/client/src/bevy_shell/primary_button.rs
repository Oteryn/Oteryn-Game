//! Bevy's button activates after a press of any mouse button. In the client only the primary
//! button presses a button.
use bevy::{
    ecs::lifecycle::Add,
    picking::{events::PointerPress, pointer::PointerButton},
    prelude::*,
    ui::Pressed,
    ui_widgets::Button,
};

/// A button that takes every mouse button itself, such as an item slot.
#[derive(Component)]
pub(super) struct AnyMouseButton;

pub(super) fn install(app: &mut App) {
    app.add_observer(guard);
}

/// Global observers of one event run in no fixed order, but all of them run before the entity's
/// own. So each button gets its own observer: it always follows the press Bevy handles.
fn guard(added: On<Add<Button>>, mut commands: Commands) {
    let button = added.entity;
    commands.queue(move |world: &mut World| {
        if let Ok(mut button) = world.get_entity_mut(button) {
            button.observe(take_back);
        }
    });
}

/// Takes back the press of another mouse button, so its release activates nothing.
fn take_back(
    press: On<PointerPress>,
    buttons: Query<(), (With<Button>, Without<AnyMouseButton>)>,
    mut commands: Commands,
) {
    if press.button != PointerButton::Primary && buttons.contains(press.entity) {
        commands.entity(press.entity).try_remove::<Pressed>();
    }
}
