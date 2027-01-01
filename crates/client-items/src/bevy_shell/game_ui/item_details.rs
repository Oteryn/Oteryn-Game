//! Source-shaped inspection over the retained capability-132 owner.
mod marks;
pub mod portrait;
pub mod widgets;
use super::super::{owner::HostOwner, ui::Skins};
use super::{GameModal, item_facts, modal::ModalGuard};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
use bevy::{clipboard::Clipboard, input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::inspection::{InspectedItem, Panel, Request};
use oteryn_session::EntityRef;
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub generation: u64,
    pub revision: u64,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Inspect,
    Refresh,
    Ask,
    Requests,
    Grant(EntityRef),
    ShareWheel(EntityRef, bool),
    Deny(EntityRef),
    Revoke(EntityRef),
    Copy,
    Cyclopedia,
    Proficiency,
    Close,
    Select(usize),
    ToggleOutfit,
}
#[derive(Component, Clone, Copy)]
pub struct Control {
    pub key: Key,
    pub kind: Kind,
}
#[derive(Component)]
pub struct Overlay;
#[derive(Component)]
struct ClipboardStatus;
#[derive(Resource, Default)]
pub struct State {
    pub widgets: Option<widgets::Widgets>,
    snapshot: Option<(Key, Panel, Option<oteryn_session::ItemHandle>)>,
    pub revision: u64,
    pub clipboard_feedback: String,
    selected_index: usize,
    selection_dirty: bool,
    outfit: bool,
    /// The names of the players in the permission rows, learned while they are in view.
    names: BTreeMap<EntityRef, String>,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<portrait::Cache>()
        .init_resource::<Clipboard>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard,
                project,
                width,
                portrait::project,
                clipboard_status,
            )
                .chain(),
        );
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let model = owner
        .play
        .as_ref()
        .map(|play| (play, play.link.inspection_panel()));
    let Some((play, model)) = model.filter(|(_, model)| model.open) else {
        if let Some(widgets) = state.widgets.take() {
            if inside(focus.get(), widgets.overlay, &parents) {
                focus.clear();
            }
            commands.entity(widgets.overlay).despawn();
        }
        state.snapshot = None;
        state.outfit = false;
        state.names.clear();
        return;
    };
    let selection = play
        .link
        .inventory_panel()
        .selected_item()
        .map(|item| item.handle);
    let mut named = false;
    let looked_at = widgets::player(&model);
    for target in model
        .permission_requests
        .iter()
        .flatten()
        .chain(&model.confirmed_grants)
        .chain(&looked_at)
    {
        if !state.names.contains_key(target)
            && let Some(name) = play.view.inspection_requester_name(*target)
        {
            state.names.insert(*target, name.to_owned());
            named = true;
        }
    }
    if !named
        && !state.selection_dirty
        && state
            .snapshot
            .as_ref()
            .is_some_and(|(key, previous, item)| {
                key.generation == owner.generation() && previous == &model && *item == selection
            })
    {
        return;
    }
    if state
        .snapshot
        .as_ref()
        .is_none_or(|(key, previous, _)| key.generation != owner.generation() || previous != &model)
    {
        state.selected_index = 0;
        state.outfit = false;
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
        .is_some_and(|(old, _, _)| old.generation != key.generation)
        && let Some(widgets) = state.widgets.take()
    {
        if inside(focus.get(), widgets.overlay, &parents) {
            focus.clear();
        }
        commands.entity(widgets.overlay).despawn();
    }
    let selected_index = state.selected_index;
    let outfit = state.outfit;
    let names = state.names.clone();
    let widgets = state
        .widgets
        .get_or_insert_with(|| widgets::build(&mut commands, &skin));
    if widgets
        .content
        .is_some_and(|content| inside(focus.get(), content, &parents))
    {
        focus.set(widgets.panel, bevy::input_focus::FocusCause::Navigated);
    }
    widgets::render(
        &mut commands,
        &skin,
        widgets,
        key,
        (&model, &names),
        selection.is_some(),
        (selected_index, outfit),
    );
    state.snapshot = Some((key, model, selection));
    state.selection_dirty = false;
    state.clipboard_feedback.clear();
}
/// A player's window is wider than an item's; the size a player gave the window stays.
fn width(
    state: Res<State>,
    layouts: Option<ResMut<crate::bevy_shell::ui::window_layout::WindowLayouts>>,
) {
    let Some((_, model, _)) = &state.snapshot else {
        return;
    };
    let wanted = if widgets::player(model).is_some() {
        widgets::PLAYER_WIDTH
    } else {
        widgets::ITEM_WIDTH
    };
    if let Some(mut layouts) = layouts
        && layouts
            .0
            .get("item_details")
            .is_some_and(|layout| layout.geometry.width != wanted)
        && let Some(layout) = layouts.0.get_mut("item_details")
    {
        layout.geometry.width = wanted;
    }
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
pub fn current(owner: &HostOwner, state: &State, key: Key) -> bool {
    !owner.input_locked()
        && key.generation == owner.generation()
        && state
            .snapshot
            .as_ref()
            .is_some_and(|(current, model, item)| {
                *current == key
                    && owner.play.as_ref().is_some_and(|play| {
                        play.link.inspection_panel() == *model
                            && play
                                .link
                                .inventory_panel()
                                .selected_item()
                                .map(|item| item.handle)
                                == *item
                    })
            })
}
fn refresh_request(panel: &Panel) -> Option<Request> {
    match panel.last_request? {
        // Retry the read after requesting consent, never resend the permission mutation.
        Request::Permission { action: 1, target } => target.map(Request::Player),
        Request::Permission { .. } => None,
        request => Some(request),
    }
}
fn ask_target(panel: &Panel) -> Option<EntityRef> {
    if panel.selected
        && !panel.pending
        && panel.reply.as_ref().is_some_and(|reply| reply.status == 6)
        && let Some(Request::Player(target)) = panel.last_request
    {
        Some(target)
    } else {
        None
    }
}
fn perform(owner: &HostOwner, state: &mut State, clipboard: &mut Clipboard, control: Control) {
    if !current(owner, state, control.key) {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.inspection_panel();
    match control.kind {
        Kind::Close => {
            play.link.inspection_set_open(false);
            state.snapshot = None;
        }
        Kind::Inspect => {
            if panel.selected && !panel.pending {
                play.link.discovery_action(132, 1, &[], 0);
            }
        }
        Kind::Refresh => {
            if panel.selected
                && !panel.pending
                && let Some(request) = refresh_request(&panel)
            {
                play.link.inspect(request);
            }
        }
        Kind::Ask => {
            if let Some(target) = ask_target(&panel) {
                play.link.inspect(Request::Permission {
                    action: 1,
                    target: Some(target),
                });
            }
        }
        Kind::Requests => {
            play.link.inspect(Request::Permission {
                action: 6,
                target: None,
            });
        }
        Kind::ShareWheel(target, share) => {
            if !panel.pending
                && panel.confirmed_grants.contains(&target)
                && panel.wheel_grants.contains(&target) != share
            {
                play.link.inspect(Request::Permission {
                    action: if share { 7 } else { 8 },
                    target: Some(target),
                });
            }
        }
        Kind::Grant(target) | Kind::Deny(target) => {
            if !panel.pending
                && panel
                    .permission_requests
                    .as_ref()
                    .is_some_and(|requests| requests.contains(&target))
            {
                play.link.inspect(Request::Permission {
                    action: if matches!(control.kind, Kind::Grant(_)) {
                        2
                    } else {
                        3
                    },
                    target: Some(target),
                });
            }
        }
        Kind::Revoke(target) => {
            play.link.inspect(Request::Permission {
                action: 3,
                target: Some(target),
            });
        }
        Kind::Cyclopedia | Kind::Proficiency => {
            if play.link.inspected_item_related(
                &panel,
                state.selected_index,
                control.kind == Kind::Proficiency,
            ) {
                state.snapshot = None;
            } else {
                state.clipboard_feedback = caption("Not available now", "Teraz niedostępne").into();
            }
        }
        Kind::Copy => {
            if let Some(text) = copy_text(&panel, state.selected_index) {
                state.clipboard_feedback = if clipboard.set_text(text).is_ok() {
                    caption("Copied to clipboard", "Skopiowano do schowka")
                } else {
                    caption("Clipboard unavailable", "Schowek niedostępny")
                }
                .into();
            }
        }
        Kind::ToggleOutfit => {
            if !panel.pending
                && panel.selected
                && panel.reply.as_ref().is_some_and(|reply| reply.status == 1)
                && matches!(panel.last_request, Some(Request::Player(_)))
            {
                state.outfit = !state.outfit;
                state.selection_dirty = true;
            }
        }
        Kind::Select(index) => {
            if panel.selected
                && !panel.pending
                && panel
                    .reply
                    .as_ref()
                    .is_some_and(|reply| reply.status == 1 && index < reply.items.len())
                && state.selected_index != index
            {
                state.selected_index = index;
                state.selection_dirty = true;
            }
        }
    }
}
pub fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut clipboard: ResMut<Clipboard>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(&owner, &mut state, &mut clipboard, *control);
    }
}
// The keys act on the focused control or on the whole window.
#[allow(clippy::too_many_arguments)]
pub fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    focus: Res<InputFocus>,
    controls: Query<(&Control, Has<bevy::ui::InteractionDisabled>)>,
    editors: Query<(), With<bevy::text::EditableText>>,
    parents: Query<&ChildOf>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut clipboard: ResMut<Clipboard>,
) {
    let Some(panel) = state.widgets.as_ref().map(|widgets| widgets.panel) else {
        events.clear();
        return;
    };
    if !guard.allows(panel) || owner.input_locked() {
        events.clear();
        return;
    }
    for event in events.read() {
        if event.repeat || event.state != bevy::input::ButtonState::Pressed {
            continue;
        }
        let focused = focus.get().and_then(|entity| controls.get(entity).ok());
        match (event.key_code, focused) {
            // Bevy's Button activates on Enter and Space only.
            (KeyCode::NumpadEnter, Some((control, false))) => {
                perform(&owner, &mut state, &mut clipboard, *control);
            }
            // Enter in the chat sends the text and leaves the window open.
            (KeyCode::Enter | KeyCode::NumpadEnter, None)
                if focus.get().is_some_and(|entity| {
                    editors.contains(entity)
                        // The description of this window is text to copy; it sends nothing.
                        && !parents.iter_ancestors(entity).any(|parent| parent == panel)
                }) => {}
            (KeyCode::Escape, _) | (KeyCode::Enter | KeyCode::NumpadEnter, None) => {
                if let Some((key, _, _)) = &state.snapshot {
                    let control = Control {
                        key: *key,
                        kind: Kind::Close,
                    };
                    perform(&owner, &mut state, &mut clipboard, control);
                }
            }
            _ => {}
        }
    }
}
fn clipboard_status(state: Res<State>, mut labels: Query<&mut Text, With<ClipboardStatus>>) {
    for mut label in &mut labels {
        if label.0 != state.clipboard_feedback {
            label.0.clone_from(&state.clipboard_feedback);
        }
    }
}
fn item_text(item: &oteryn_client_ui::inspection::InspectedItem) -> String {
    let mut lines = Vec::new();
    if item.count > 1 {
        lines.push(format!("{}: {}", caption("Count", "Liczba"), item.count));
    }
    if item.tier > 0 {
        lines.push(format!("{}: {}", caption("Tier", "Stopień"), item.tier));
    }
    lines.extend(
        item.attributes
            .iter()
            .map(|(key, value)| format!("{key}: {value}")),
    );
    lines.join("\n")
}
/// The item the window shows, as text to paste elsewhere.
pub fn copy_text(panel: &Panel, selected: usize) -> Option<String> {
    panel
        .reply
        .as_ref()
        .filter(|reply| reply.status == 1)?
        .items
        .get(selected)
        .map(|item| format!("{}\n{}", item.name, item_text(item)))
}
