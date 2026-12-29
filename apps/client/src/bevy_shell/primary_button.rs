//! How the client's controls are pressed. Bevy's `ButtonPlugin` keeps one `Pressed` for all mouse
//! buttons, so with two of them held the release of one activates the press of the other. In the
//! client only the primary button presses a button; this plugin stands in for Bevy's.
use bevy::{
    ecs::{lifecycle::HookContext, world::DeferredWorld},
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::FocusedInput,
    picking::{
        events::{PointerCancel, PointerClick, PointerDragEnd, PointerPress, PointerRelease},
        pointer::PointerButton,
    },
    prelude::*,
    ui::{InteractionDisabled, Pressed},
    ui_widgets::{Activate, Button, Checkbox},
};

/// A button that takes every mouse button itself, such as an item slot.
#[derive(Component)]
pub(super) struct AnyMouseButton;

/// A control without Bevy's `Button` that Enter and Space activate as they do a button.
#[derive(Component)]
#[component(on_add = answer_keys)]
pub(super) struct KeyActivated;

/// Every control that uses Enter itself while it has the keyboard focus.
pub(super) type TakesEnter = Or<(With<Button>, With<Checkbox>, With<KeyActivated>)>;

type Press = (Has<Pressed>, Has<InteractionDisabled>, Has<AnyMouseButton>);

pub(super) struct PrimaryButtonPlugin;

impl Plugin for PrimaryButtonPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(button_key)
            .add_observer(press)
            .add_observer(click)
            .add_observer(release)
            .add_observer(drag_end)
            .add_observer(cancel);
    }
}

fn answer_keys(mut world: DeferredWorld, context: HookContext) {
    world.commands().queue(move |world: &mut World| {
        if let Ok(mut control) = world.get_entity_mut(context.entity) {
            control.observe(key_activate);
        }
    });
}

fn activates(input: &KeyboardInput) -> bool {
    !input.repeat
        && input.state == ButtonState::Pressed
        && matches!(input.key_code, KeyCode::Enter | KeyCode::Space)
}

fn key_activate(
    mut event: On<FocusedInput<KeyboardInput>>,
    disabled: Query<(), With<InteractionDisabled>>,
    mut commands: Commands,
) {
    if activates(&event.input) && !disabled.contains(event.focused_entity) {
        event.propagate(false);
        commands.trigger(Activate {
            entity: event.focused_entity,
        });
    }
}

fn button_key(
    mut event: On<FocusedInput<KeyboardInput>>,
    buttons: Query<(), (With<Button>, Without<InteractionDisabled>)>,
    mut commands: Commands,
) {
    if activates(&event.input) && buttons.contains(event.focused_entity) {
        event.propagate(false);
        commands.trigger(Activate {
            entity: event.focused_entity,
        });
    }
}

fn press(mut event: On<PointerPress>, buttons: Query<Press, With<Button>>, mut commands: Commands) {
    if let Ok((pressed, disabled, any)) = buttons.get(event.entity) {
        event.propagate(false);
        if (any || event.button == PointerButton::Primary) && !disabled && !pressed {
            commands.entity(event.entity).try_insert(Pressed);
        }
    }
}

/// Runs before the release of the same mouse button.
fn click(mut event: On<PointerClick>, buttons: Query<Press, With<Button>>, mut commands: Commands) {
    if let Ok((pressed, disabled, any)) = buttons.get(event.entity) {
        event.propagate(false);
        if (any || event.button == PointerButton::Primary) && pressed && !disabled {
            commands.trigger(Activate {
                entity: event.entity,
            });
        }
    }
}

fn release(
    mut event: On<PointerRelease>,
    buttons: Query<Press, With<Button>>,
    mut commands: Commands,
) {
    if let Ok((pressed, disabled, any)) = buttons.get(event.entity) {
        event.propagate(false);
        if (any || event.button == PointerButton::Primary) && pressed && !disabled {
            commands.entity(event.entity).try_remove::<Pressed>();
        }
    }
}

fn drag_end(
    mut event: On<PointerDragEnd>,
    buttons: Query<Press, With<Button>>,
    mut commands: Commands,
) {
    if let Ok((pressed, disabled, any)) = buttons.get(event.entity) {
        event.propagate(false);
        if (any || event.button == PointerButton::Primary) && pressed && !disabled {
            commands.entity(event.entity).try_remove::<Pressed>();
        }
    }
}

fn cancel(
    mut event: On<PointerCancel>,
    buttons: Query<Press, With<Button>>,
    mut commands: Commands,
) {
    if let Ok((pressed, disabled, _)) = buttons.get(event.entity) {
        event.propagate(false);
        if pressed && !disabled {
            commands.entity(event.entity).try_remove::<Pressed>();
        }
    }
}
