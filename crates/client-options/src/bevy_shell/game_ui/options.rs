//! Source-shaped options over the existing full preference draft and acceptance owner.
use super::modal::ModalGuard;
use super::{
    super::{owner::HostOwner, primary_button::TakesEnter, ui::Skins},
    GameModal,
};
use bevy::{
    input_focus::{FocusCause, InputFocus, tab_navigation::TabGroup},
    prelude::*,
};
use metadata::{Editor, Page, Row, Value};
use oteryn_client_ui_bevy as source;

pub mod audio_device;
mod audio_feedback;
pub mod bar_clear;
pub mod commands;
pub mod conditions;
pub mod guide;
pub mod keys;
pub mod language;
pub mod metadata;
pub mod minimap_transfer;
pub mod order;
pub mod profiles;
pub mod projection;
pub mod screenshots;
mod section;
pub mod shortcuts;
pub mod theme;
pub mod transfer;
pub mod widgets;

#[derive(Resource, Default)]
pub struct OptionsState {
    pub page: Page,
    pub advanced: bool,
    pub choice: Option<&'static str>,
    pub generation: Option<u64>,
    /// Bumped by a page section's edit so the page is rebuilt from the edited draft.
    pub revision: u64,
    /// The action search and the key binding selected on the pages that list bindings.
    pub search: String,
    pub binding: Option<&'static str>,
    /// The key pressed for the selected key binding.
    pub chord: Option<String>,
    /// The hotkey preset whose removal waits for the player's answer.
    pub removing: Option<String>,
    /// The help topic shown on the Help page.
    pub help_topic: Option<crate::play::help::Topic>,
}
#[derive(Resource)]
pub struct CheckSkins {
    pub checked: Handle<Image>,
    pub unchecked: Handle<Image>,
}
#[derive(Component)]
pub struct OptionsDialog;
#[derive(Component)]
pub struct Navigation;
#[derive(Component)]
pub struct PageBody;
#[derive(Component)]
struct Feedback;
#[derive(Component, Clone, Copy)]
pub struct Indicator(pub Entity);
#[derive(Component)]
pub struct ChoiceCaption(pub &'static str);
#[derive(Component)]
struct NumberCaption(&'static str);
#[derive(Component)]
pub struct ChoicePopup(pub &'static str);
#[derive(Component)]
pub struct Thumb(pub Entity);
#[derive(Component, Clone, Copy)]
pub enum Control {
    Page(Page),
    Advanced,
    Check(&'static str),
    Number(&'static str),
    /// One step of a slider, up or down.
    Step(&'static str, bool),
    Choice(&'static str),
    Select(&'static str, usize),
    Help,
    Reset,
    Apply,
    Ok,
    Cancel,
}
pub fn install(app: &mut App) {
    theme::install(app);
    app.add_systems(Update, widgets::graphics_status.after(projection::project));
    app.insert_resource(super::OptionsInstalled)
        .init_resource::<OptionsState>()
        .init_resource::<screenshots::FolderLaunch>()
        .add_systems(Startup, widgets::setup.after(super::super::ui::setup))
        .add_systems(
            Update,
            (
                leave_clicked,
                keyboard.before(super::hotkeys::CaptureKey),
                projection::project,
                keys::filter,
                keys::capture,
                keys::mark_capture,
                apply_edits,
                audio_device::finish,
                screenshots::project,
            )
                .chain(),
        )
        .add_systems(
            Update,
            (audio_feedback::project, widgets::page_bar).after(projection::project),
        );
}
/// A new scale of the interface waits for the end of the drag, on every page that shows it: the
/// slider would move away from under the pointer.
fn apply_edits(mut owner: NonSendMut<HostOwner>, mouse: Option<Res<ButtonInput<MouseButton>>>) {
    let dragging = mouse.is_some_and(|mouse| mouse.pressed(MouseButton::Left));
    let used = owner.settings.preferences.interface_scale;
    let rescaled = owner
        .preferences_draft()
        .is_some_and(|draft| draft.interface_scale != used);
    if owner.edits_ready() && !(rescaled && dragging) {
        owner.apply_edits();
    }
}
fn top_server_dialog(owner: &HostOwner) -> bool {
    owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.server_modal_active())
}
/// A control that the player clicked gives the keyboard back to the window, so Enter confirms the
/// window and does not press the control again. A control reached with Tab keeps it.
fn leave_clicked(
    owner: NonSend<HostOwner>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    dialogs: Query<Entity, With<OptionsDialog>>,
    guard: ModalGuard,
    takes_enter: Query<(), TakesEnter>,
    navigation: Query<Entity, With<Navigation>>,
    mut focus: ResMut<InputFocus>,
) {
    let Ok(window) = navigation.single() else {
        return;
    };
    if owner.preferences_draft().is_none() {
        if focus.get() == Some(window) {
            focus.clear();
        }
        return;
    }
    if mouse.is_some_and(|mouse| mouse.just_released(MouseButton::Left))
        && focus
            .get()
            .is_some_and(|entity| takes_enter.contains(entity))
        && dialogs.iter().any(|entity| guard.allows(entity))
    {
        focus.set(window, FocusCause::Pressed);
    }
}
/// `options.otui` of OTClient: Enter saves and closes the window, Escape only closes it.
// The keys, the focus and its two kinds of controls are separate parts of the window.
#[allow(clippy::too_many_arguments)]
pub fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    dialogs: Query<Entity, With<OptionsDialog>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
    focus: Res<InputFocus>,
    keeps_enter: Query<(), Or<(TakesEnter, With<bevy::text::EditableText>)>>,
    capturing: Query<&super::hotkeys::Editor>,
) {
    if !dialogs.iter().any(|entity| guard.allows(entity))
        || owner.preferences_draft().is_none()
        || top_server_dialog(&owner)
    {
        keys.clear();
        return;
    }
    for key in keys.read() {
        if key.state != bevy::input::ButtonState::Pressed || key.repeat {
            continue;
        }
        if key.key_code == KeyCode::Escape {
            if state.choice.take().is_none() {
                owner.cancel();
            }
            break;
        }
        if matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
            // The key window of a custom hotkey takes the key as its answer.
            && !capturing.iter().any(super::hotkeys::Editor::capturing)
            && state.choice.is_none()
            && state.removing.is_none()
            && !focus
                .get()
                .is_some_and(|entity| keeps_enter.contains(entity))
        {
            owner.apply(true);
            break;
        }
    }
}
pub fn activate(
    event: On<bevy::ui_widgets::Activate>,
    controls: Query<&Control>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity)
        || owner.preferences_draft().is_none()
        || state.generation != Some(owner.generation())
        || top_server_dialog(&owner)
    {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    match *control {
        Control::Page(page) => {
            state.page = page;
            state.choice = None;
            // A selection never follows to a page that does not list it.
            state.binding = None;
            state.removing = None;
        }
        Control::Choice(id) => {
            state.choice = if state.choice == Some(id) {
                None
            } else {
                Some(id)
            }
        }
        Control::Select(id, index) => {
            let generation = owner.generation();
            commands::edit(&mut owner, generation, state.page, id, Value::Choice(index));
            state.choice = None;
        }
        Control::Step(id, up) => {
            let shown = metadata::find(state.page, id)
                .and_then(|row| Some((row, row.value(owner.preferences_draft()?))));
            if let Some((row, Value::Number(value))) = shown {
                let next = row.stepped(value, up);
                let generation = owner.generation();
                commands::edit(&mut owner, generation, state.page, id, Value::Number(next));
            }
        }
        Control::Reset => {
            let defaults = crate::play::ReferencePreferences::default();
            owner.edit_preferences(|draft| {
                reset_sections(state.page, draft, &defaults);
                // Reset never signs this device out; the login choices change only by hand.
                for row in metadata::rows(state.page) {
                    if !metadata::LOGIN_CHOICES.contains(&row.id) {
                        row.reset(draft, &defaults);
                    }
                }
            });
            // The section editors are rebuilt from the reset draft.
            state.revision = state.revision.wrapping_add(1);
        }
        Control::Apply => owner.apply(false),
        Control::Ok => owner.apply(true),
        Control::Cancel => owner.cancel(),
        _ => {}
    }
}
/// Page Reset also restores the preferences owned by the page's section editors.
fn reset_sections(
    page: Page,
    draft: &mut crate::play::ReferencePreferences,
    defaults: &crate::play::ReferencePreferences,
) {
    if page == Page::Shortcuts {
        draft.toolbar_order.clone_from(&defaults.toolbar_order);
    }
    if page == Page::CustomHotkeys {
        super::hotkeys::restore_defaults(draft);
    }
    if page == Page::Interface {
        draft.miscellaneous.interface_theme = defaults.miscellaneous.interface_theme;
    }
    if page == Page::Screenshots {
        draft.screenshots.clone_from(&defaults.screenshots);
    }
    if page == Page::GeneralHotkeys {
        // The action bar keys have their own page and stay as they are, each in its own chat
        // mode, and so do the other key sets (`Keybind.resetKeybindsToDefault(presetName)`).
        // The two maps of the draft belong to the selected mode and set.
        let contexts = &mut draft.hotkey_contexts;
        let selected = contexts.presets.get_mut(&contexts.selected);
        let stored = selected.into_iter().flat_map(|set| {
            [&mut set.chat_on, &mut set.chat_off]
                .into_iter()
                .flat_map(|keys| [&mut keys.primary, &mut keys.secondary])
        });
        for keys in stored.chain([&mut draft.keybindings, &mut draft.secondary_keybindings]) {
            keys.retain(|id, _| keys::on_action_bar_page(id));
        }
        draft.restore_utility_keys();
    }
    if page == Page::ActionBarHotkeys {
        draft
            .keybindings
            .retain(|id, _| !keys::on_action_bar_page(id));
        draft
            .secondary_keybindings
            .retain(|id, _| !keys::on_action_bar_page(id));
        draft.action_keys.clone_from(&defaults.action_keys);
    }
    if page == Page::Interface {
        draft.language_code.clone_from(&defaults.language_code);
        draft.english = defaults.english;
    }
    if page == Page::Hud {
        draft
            .condition_hud_hidden
            .clone_from(&defaults.condition_hud_hidden);
        draft
            .condition_status_hidden
            .clone_from(&defaults.condition_status_hidden);
        draft.condition_order.clone_from(&defaults.condition_order);
        draft
            .special_condition_order
            .clone_from(&defaults.special_condition_order);
        draft.skill_order.clone_from(&defaults.skill_order);
        // The Skills window lists its rows from the saved layout.
        let order = &defaults.skills_layout.order;
        draft
            .skills_layout
            .order
            .sort_by_key(|field| order.iter().position(|row| row == field));
    }
    if page == Page::Sound {
        draft.audio_device.clone_from(&defaults.audio_device);
    }
}
pub fn toggle(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    controls: Query<&Control>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !guard.allows(event.source)
        || owner.preferences_draft().is_none()
        || state.generation != Some(owner.generation())
        || top_server_dialog(&owner)
    {
        return;
    }
    let Ok(control) = controls.get(event.source) else {
        return;
    };
    match *control {
        Control::Advanced => {
            state.advanced = event.value;
            state.page = if state.advanced {
                Page::Controls
            } else {
                Page::Basic
            };
            state.choice = None;
            state.binding = None;
        }
        Control::Check(id) => {
            let generation = owner.generation();
            commands::edit(
                &mut owner,
                generation,
                state.page,
                id,
                Value::Check(event.value),
            );
        }
        _ => {}
    }
}
pub fn slide(
    event: On<bevy::ui_widgets::ValueChange<f32>>,
    controls: Query<&Control>,
    mut owner: NonSendMut<HostOwner>,
    state: Res<OptionsState>,
    guard: ModalGuard,
) {
    if !guard.allows(event.source)
        || owner.preferences_draft().is_none()
        || state.generation != Some(owner.generation())
        || top_server_dialog(&owner)
        || !event.value.is_finite()
    {
        return;
    }
    let Ok(Control::Number(id)) = controls.get(event.source) else {
        return;
    };
    let Some(row) = metadata::find(state.page, id) else {
        return;
    };
    let Editor::Number { min, max, .. } = row.editor else {
        return;
    };
    let step = f32::from(row.step());
    let value = ((event.value / step).round() * step).clamp(f32::from(min), f32::from(max)) as u16;
    let generation = owner.generation();
    commands::edit(&mut owner, generation, state.page, id, Value::Number(value));
}
