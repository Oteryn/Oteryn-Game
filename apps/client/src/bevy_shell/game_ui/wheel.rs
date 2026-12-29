//! Wheel of Destiny allocation and point presets over the retained model and intents.
mod atelier;
mod inspect;
mod presets;
#[cfg(test)]
mod tests;
mod widgets;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
};
use crate::play::WheelControl as Kind;
use bevy::{
    input_focus::{FocusCause, InputFocus},
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::*,
    ui_widgets::Activate,
};
use oteryn_client_ui::wheel_allocation::{WheelPanel, diagram};
pub(super) use presets::editing;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    generation: u64,
    revision: u64,
}
#[derive(Clone, Component)]
struct Control {
    key: Key,
    kind: Kind,
}
#[derive(Component)]
struct Overlay;
#[derive(Resource, Default)]
struct State {
    snapshot: Option<(Key, WheelPanel)>,
    revision: u64,
    level: Option<u32>,
    widgets: Option<widgets::Widgets>,
}
pub(super) fn install(app: &mut App) {
    atelier::install(app);
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project).chain());
}
fn inside(mut entity: Option<Entity>, ancestor: Entity, parents: &Query<&ChildOf>) -> bool {
    while let Some(current) = entity {
        if current == ancestor {
            return true;
        }
        entity = parents.get(current).ok().map(ChildOf::parent);
    }
    false
}
type ProjectQueries<'w, 's> = (
    Query<'w, 's, &'static ChildOf>,
    Query<'w, 's, (&'static presets::Field, &'static bevy::text::EditableText)>,
    Query<'w, 's, &'static bevy::text::EditableText, With<inspect::Field>>,
);

/// Returns the keyboard to the rebuilt copy of the field the player was typing in.
fn refocus<F: Component>(commands: &mut Commands, matches: impl Fn(&F) -> bool + Send + 'static) {
    commands.queue(move |world: &mut World| {
        let mut fields = world.query::<(Entity, &F, &mut bevy::text::EditableText)>();
        let found = fields
            .iter_mut(world)
            .find(|(_, field, _)| matches(field))
            .map(|(entity, _, mut text)| {
                text.queue_edit(bevy::text::TextEdit::TextEnd(false));
                entity
            });
        if let Some(entity) = found
            && let Some(mut focus) = world.get_resource_mut::<InputFocus>()
        {
            focus.set(entity, FocusCause::Navigated);
        }
    });
}

fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    guard: ModalGuard,
    queries: ProjectQueries,
) {
    let (parents, fields, inspect_field) = queries;
    let panel = owner.play.as_ref().map(|play| {
        if !owner.modal_active()
            && guard.allows_focus(state.widgets.as_ref().map(|widgets| widgets.overlay))
        {
            play.link.wheel_poll_preview();
        }
        play.link.wheel_panel()
    });
    let Some(panel) = panel.filter(|p| p.open) else {
        if let Some(widgets) = state.widgets.take() {
            if inside(focus.get(), widgets.overlay, &parents) {
                focus.clear();
            }
            commands.entity(widgets.overlay).despawn();
        }
        state.snapshot = None;
        return;
    };
    let level = owner
        .play
        .as_ref()
        .and_then(|p| p.link.weapon_filter_character().0);
    if state.snapshot.as_ref().is_some_and(|(key, old)| {
        key.generation == owner.generation() && old == &panel && state.level == level
    }) {
        return;
    }
    let Some(revision) = state.revision.checked_add(1) else {
        return;
    };
    state.revision = revision;
    let key = Key {
        generation: owner.generation(),
        revision,
    };
    if state
        .snapshot
        .as_ref()
        .is_some_and(|(old, _)| old.generation != key.generation)
        && let Some(widgets) = state.widgets.take()
    {
        if inside(focus.get(), widgets.overlay, &parents) {
            focus.clear();
        }
        commands.entity(widgets.overlay).despawn();
    }
    state.level = level;
    let inspect_id = state
        .snapshot
        .as_ref()
        .filter(|(old, _)| old.generation == key.generation)
        .and_then(|_| inspect_field.single().ok())
        .map_or_else(String::new, |text| text.value().to_string());
    let mut values = panel.preset_fields.clone();
    if state.snapshot.as_ref().is_some_and(|(old_key, old)| {
        old_key.generation == key.generation && old.preset_fields == panel.preset_fields
    }) {
        for (field, text) in &fields {
            values[field.0] = text.value().to_string();
        }
    }
    let typing = focus.get();
    let typed_preset = typing
        .and_then(|entity| fields.get(entity).ok())
        .map(|(field, _)| field.0);
    let typed_character = typing.is_some_and(|entity| inspect_field.contains(entity));
    let widgets = state
        .widgets
        .get_or_insert_with(|| widgets::build(&mut commands, &skins));
    if widgets
        .content
        .is_some_and(|content| inside(focus.get(), content, &parents))
    {
        focus.set(widgets.panel, FocusCause::Navigated);
    }
    widgets::render(
        &mut commands,
        &skins,
        widgets,
        key,
        &panel,
        &values,
        (level, &inspect_id),
    );
    if let Some(index) = typed_preset {
        refocus(&mut commands, move |field: &presets::Field| {
            field.0 == index
        });
    } else if typed_character {
        refocus(&mut commands, |_: &inspect::Field| true);
    }
    state.snapshot = Some((key, panel));
}
fn perform(owner: &HostOwner, state: &State, control: &Control, remove: Option<bool>) {
    let Some((key, expected)) = &state.snapshot else {
        return;
    };
    if control.key != *key || key.generation != owner.generation() || owner.modal_active() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if control.kind != Kind::Close && play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let _ = play
        .link
        .wheel_control_bound(expected, control.kind.clone(), remove.unwrap_or(false));
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(&owner, &state, control, None);
    }
}
fn node_click(
    event: On<PointerClick>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let remove = match event.button {
        PointerButton::Primary => false,
        PointerButton::Secondary => true,
        _ => return,
    };
    if let Ok(control) = controls.get(event.entity) {
        perform(&owner, &state, control, Some(remove));
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    let Some(widgets) = &state.widgets else {
        events.clear();
        return;
    };
    if !guard.allows(widgets.panel) {
        events.clear();
        return;
    }
    if events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    }) && let Some((key, _)) = &state.snapshot
    {
        perform(
            &owner,
            &state,
            &Control {
                key: *key,
                kind: Kind::Close,
            },
            None,
        );
    }
}
