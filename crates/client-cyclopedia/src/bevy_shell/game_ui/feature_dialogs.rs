//! Real session-owned server dialogs; Bevy owns only focus and transient selection.
pub mod banner_queue;
pub mod build;
pub mod guide;
#[path = "houses.rs"]
pub mod houses;
pub mod notices;
mod submission;
use super::modal::ModalGuard;
use crate::bevy_shell::ui::sheet;

use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
};
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui::{Checked, InteractionDisabled},
    ui_widgets::{Activate, ScrollIntoView, ValueChange},
};
use oteryn_client_ui::{
    server_modal::Answer,
    server_modal_input::{self, Entry},
};

#[derive(Component)]
pub struct Overlay;
#[derive(Component)]
pub struct ValueField;
#[derive(Component)]
struct Feedback;
#[derive(Component)]
struct RememberIndicator;
#[derive(Component, Clone, Copy)]
pub struct Action {
    pub key: Key,
    pub kind: ActionKind,
}
#[derive(Clone, Copy)]
pub enum ActionKind {
    Choice(u8),
    Button(u8),
    Remember,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub generation: u64,
    pub revision: u64,
}
#[derive(Resource, Default)]
pub struct State {
    pub key: Option<Key>,
    pub selected: Option<u8>,
    pub remember: bool,
    pub feedback: String,
    pub panel: Option<Entity>,
    pub pending: Option<submission::Pending>,
    /// When the dialog popped up.
    pub opened: Option<std::time::Instant>,
}
impl State {
    /// As in OTClient, Enter and Escape meant for the game answer no dialog that has only just
    /// popped up.
    fn takes_keys(&self) -> bool {
        self.opened
            .is_none_or(|opened| opened.elapsed() >= std::time::Duration::from_millis(180))
    }
}

pub fn install(app: &mut App) {
    houses::install(app);
    notices::install(app);
    banner_queue::install(app);
    app.init_resource::<guide::State>();
    app.init_resource::<State>()
        .add_systems(Startup, (setup, notices::setup).after(super::setup))
        .add_systems(
            Update,
            (
                keyboard,
                project,
                refresh,
                notices::keyboard,
                notices::project,
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            submission::finish.after(bevy::text::EditableTextSystems),
        );
}
pub fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        GlobalZIndex(180),
        sheet::styled(
            "feature_dialog.overlay",
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                display: Display::None,
                ..default()
            },
        ),
        BackgroundColor(Color::srgba(0., 0., 0., 0.55)),
    ));
}
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<State>,
    mut images: ResMut<Assets<Image>>,
    mut overlay: Query<(Entity, &mut Node), With<Overlay>>,
    mut focus: ResMut<InputFocus>,
) {
    let projected = owner
        .play
        .as_ref()
        .and_then(|play| play.link.server_modal_panel());
    let key = projected.as_ref().map(|panel| Key {
        generation: owner.generation(),
        revision: panel.revision,
    });
    let Ok((overlay, mut node)) = overlay.single_mut() else {
        return;
    };
    let display = if key.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    if node.display != display {
        node.display = display;
    }
    if state.key == key {
        return;
    }
    if let Some(panel) = state.panel.take() {
        if focus.get().is_some() {
            focus.clear();
        }
        commands.entity(panel).despawn();
    }
    state.key = key;
    state.pending = None;
    state.selected = None;
    state.remember = false;
    state.feedback.clear();
    let (Some(key), Some(projected)) = (key, projected) else {
        return;
    };
    state.selected = projected
        .panel
        .active
        .as_ref()
        .and_then(|dialog| dialog.choices.first().map(|(id, _)| *id));
    let (panel, initial_focus) = build::panel(
        &mut commands,
        &skin,
        overlay,
        key,
        &projected.panel,
        &mut images,
    );
    state.panel = Some(panel);
    state.opened = Some(std::time::Instant::now());
    if let Some(entity) = initial_focus {
        focus.set(entity, FocusCause::Navigated);
    }
}
pub fn current(owner: &HostOwner, state: &State, key: Key) -> bool {
    state.key == Some(key)
        && owner.generation() == key.generation
        && owner
            .play
            .as_ref()
            .and_then(|p| p.link.server_modal_panel())
            .is_some_and(|p| p.revision == key.revision)
}
pub fn submit(owner: &HostOwner, state: &mut State, key: Key, button: u8, text: &str) -> bool {
    if !current(owner, state, key) {
        return false;
    }
    let Some(play) = &owner.play else {
        return false;
    };
    let Some(projected) = play.link.server_modal_panel() else {
        return false;
    };
    if projected.queued {
        return false;
    }
    let Some(dialog) = &projected.panel.active else {
        return false;
    };
    let answer = Answer {
        dialog_id: dialog.id,
        button_id: button,
        choice_id: state.selected,
    };
    let cancel = dialog.cancel_button == Some(button);
    let value = if cancel {
        None
    } else {
        projected
            .panel
            .active_input
            .as_ref()
            .and_then(|input| server_modal_input::parse_value(input, text))
    };
    let accepted = play.link.server_modal_submit(
        key.revision,
        answer,
        Entry {
            value,
            dont_show_again: state.remember,
        },
    );
    state.feedback = if accepted {
        tr!("Waiting for server…")
    } else {
        tr!("Select an option and enter a value within the limits.")
    }
    .into();
    accepted
}
fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    actions: Query<&Action>,
    input: Query<(Entity, &EditableText), With<ValueField>>,
    owner: NonSend<HostOwner>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut state: ResMut<State>,
) {
    // Capability 505 owns Enter, regardless of which button has focus.
    let defaults = owner
        .play
        .as_ref()
        .and_then(|play| play.link.server_modal_panel())
        .is_some_and(|panel| panel.panel.defaults);
    let plain = crate::bevy_shell::input::plain_keys(keys.as_deref());
    if (defaults || !plain || !state.takes_keys())
        && keys.is_some_and(|keys| {
            keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter)
        })
    {
        return;
    }
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if !current(&owner, &state, action.key) {
        return;
    }
    match action.kind {
        ActionKind::Choice(id) => {
            state.pending = None;
            state.selected = Some(id);
        }
        ActionKind::Remember => {}
        ActionKind::Button(id) => {
            submission::request(&owner, &mut state, action.key, id, event.entity, &input);
        }
    }
}
pub fn remember(
    event: On<ValueChange<bool>>,
    guard: ModalGuard,
    actions: Query<&Action>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source)
        && let Ok(action) = actions.get(event.source)
        && current(&owner, &state, action.key)
    {
        state.pending = None;
        state.remember = event.value;
    }
}
/// The only button of a dialog that asks nothing.
fn read_only_button(panel: &oteryn_client_ui::server_modal::Panel) -> Option<u8> {
    let dialog = panel.active.as_ref()?;
    match dialog.buttons.as_slice() {
        [(id, _)] if panel.active_input.is_none() && dialog.choices.is_empty() => Some(*id),
        _ => None,
    }
}
/// The focus, the controls that take their own keys and the held modifiers.
pub type Focused<'w, 's> = (
    Res<'w, InputFocus>,
    Query<'w, 's, (), With<bevy::ui_widgets::Checkbox>>,
    Query<'w, 's, (Entity, &'static Action)>,
    Option<Res<'w, ButtonInput<KeyCode>>>,
    Commands<'w, 's>,
);
pub fn keyboard(
    guard: ModalGuard,
    overlays: Query<Entity, With<Overlay>>,
    focused: Focused<'_, '_>,
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    input: Query<(Entity, &EditableText), With<ValueField>>,
) {
    let (focus, checkboxes, buttons, held, mut commands) = focused;
    if !overlays.single().is_ok_and(|overlay| guard.allows(overlay)) {
        keys.clear();
        return;
    }
    let Some(key) = state.key else {
        keys.clear();
        return;
    };
    // A key with Ctrl, Shift or Alt belongs to the game and answers no dialog.
    if !crate::bevy_shell::input::plain_keys(held.as_deref()) {
        keys.clear();
        return;
    }
    for event in keys.read() {
        if event.state != bevy::input::ButtonState::Pressed || event.repeat {
            continue;
        }
        if matches!(event.key_code, KeyCode::ArrowUp | KeyCode::ArrowDown)
            && let Some(dialog) = owner
                .play
                .as_ref()
                .and_then(|play| play.link.server_modal_panel())
                // The answer that waits for the server keeps the choice it was sent with.
                .filter(|panel| !panel.queued)
                .and_then(|panel| panel.panel.active)
            && !dialog.choices.is_empty()
        {
            let index = dialog
                .choices
                .iter()
                .position(|(id, _)| Some(*id) == state.selected)
                .unwrap_or(0);
            let next = if event.key_code == KeyCode::ArrowUp {
                index.saturating_sub(1)
            } else {
                (index + 1).min(dialog.choices.len() - 1)
            };
            let chosen = dialog.choices[next].0;
            state.selected = Some(chosen);
            state.pending = None;
            // A long list follows the choice.
            if let Some((entity, _)) = buttons
                .iter()
                .find(|(_, action)| matches!(action.kind, ActionKind::Choice(id) if id == chosen))
            {
                commands.trigger(ScrollIntoView { entity });
            }
        }
        if matches!(event.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
            && focus
                .get()
                .is_some_and(|entity| checkboxes.contains(entity))
        {
            continue;
        }
        if matches!(
            event.key_code,
            KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter
        ) && state.takes_keys()
        {
            let escape = event.key_code == KeyCode::Escape;
            // Enter in a letter is a new line; only its Ok button sends the text.
            if !escape
                && focus
                    .get()
                    .and_then(|entity| input.get(entity).ok())
                    .is_some_and(|(_, text)| text.allow_newlines)
            {
                continue;
            }
            let button = owner
                .play
                .as_ref()
                .and_then(|p| p.link.server_modal_panel())
                .and_then(|p| {
                    oteryn_client_ui::server_modal_defaults::keyboard_button(&p.panel, escape)
                        .or_else(|| {
                            // A text to read closes on both keys. A focused button takes Enter
                            // itself.
                            let on_button =
                                focus.get().is_some_and(|entity| buttons.contains(entity));
                            let numpad = event.key_code == KeyCode::NumpadEnter;
                            read_only_button(&p.panel).filter(|_| escape || numpad || !on_button)
                        })
                });
            if let Some(button) = button
                && let Ok(overlay) = overlays.single()
            {
                submission::request(&owner, &mut state, key, button, overlay, &input);
            }
        }
    }
}
fn refresh(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut texts: Query<&mut Text, With<Feedback>>,
    buttons: Query<(Entity, &Action, Has<InteractionDisabled>, Has<Checked>)>,
    skin: Res<Skins>,
    mut indicators: Query<&mut ImageNode, With<RememberIndicator>>,
) {
    let projected = owner
        .play
        .as_ref()
        .and_then(|p| p.link.server_modal_panel());
    for mut text in &mut texts {
        let value = projected
            .as_ref()
            .and_then(|p| p.panel.feedback)
            .map_or_else(|| state.feedback.clone(), str::to_owned);
        if text.0 != value {
            text.0 = value;
        }
    }
    let queued = projected.is_some_and(|p| p.queued);
    for mut indicator in &mut indicators {
        indicator.image = if state.remember {
            skin.checked.clone()
        } else {
            skin.unchecked.clone()
        };
    }
    for (entity, action, disabled, checked) in &buttons {
        let selected = match action.kind {
            ActionKind::Remember => state.remember,
            ActionKind::Choice(id) => state.selected == Some(id),
            ActionKind::Button(_) => false,
        };
        if selected && !checked {
            commands.entity(entity).try_insert(Checked);
        }
        if !selected && checked {
            commands.entity(entity).remove::<Checked>();
        }
        if queued && !disabled {
            commands.entity(entity).try_insert(InteractionDisabled);
        }
        if !queued && disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoticeInputForTest;
#[cfg(any(test, feature = "test-support"))]
pub fn install_notice_input_for_test(app: &mut App) {
    app.init_resource::<guide::State>();
    notices::install(app);
    app.add_systems(Startup, notices::setup.after(crate::bevy_shell::ui::setup))
        .add_systems(
            Update,
            (notices::keyboard, notices::project)
                .chain()
                .in_set(NoticeInputForTest),
        );
}

fn choice_double_click(
    event: On<bevy::picking::events::PointerClick>,
    guard: ModalGuard,
    actions: Query<&Action>,
    input: Query<(Entity, &EditableText), With<ValueField>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if event.button != bevy::picking::pointer::PointerButton::Primary
        || event.count < 2
        || !guard.allows(event.entity)
    {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if !current(&owner, &state, action.key) {
        return;
    }
    let ActionKind::Choice(choice) = action.kind else {
        return;
    };
    state.selected = Some(choice);
    let button = owner
        .play
        .as_ref()
        .and_then(|p| p.link.server_modal_panel())
        .and_then(|p| oteryn_client_ui::server_modal_defaults::keyboard_button(&p.panel, false));
    if let Some(button) = button {
        submission::request(&owner, &mut state, action.key, button, event.entity, &input);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn paging_sweep_houses(app: &mut bevy::prelude::App, generation: u64) {
    houses::install(app);
    app.world_mut()
        .resource_mut::<houses::HouseWindow>()
        .navigate(true, generation);
}
