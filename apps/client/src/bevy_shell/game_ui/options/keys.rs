//! Row 147: General and Action Bar Hotkeys key bindings; each action gets a primary and a secondary chord.
use super::*;
use crate::bevy_shell::game_ui::{modal::CapturesKeys, shared::chord as pressed_chord};
use crate::play::{PreferenceBinding, ReferencePreferences, preference_bindings};
use bevy::{text::EditableText, ui_widgets::Activate};

/// Shows the key that the player pressed for the selected action, or the action's own key.
#[derive(Component)]
pub(super) struct ChordField;
#[derive(Component, Clone, Copy)]
pub(super) enum Action {
    Pick(&'static str),
    Primary,
    Secondary,
    ClearSecondary,
    Default,
}

/// The bindings a keyboard chord can edit; the mouse-backed world actions have no chord.
fn keyboard_bindings() -> Vec<PreferenceBinding> {
    let mut bindings = preference_bindings().unwrap_or_default();
    bindings.retain(|binding| !binding.default_chord.starts_with("MOUSE"));
    bindings
}

/// The action bar slot keys have their own page; every other binding is a general one.
pub(super) fn on_action_bar_page(id: &str) -> bool {
    id.starts_with("local-spell-action-bar-spell-")
}

mod table;

pub(super) fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

pub(super) fn localized(source: &'static str, pl: &'static str) -> &'static str {
    if polish() {
        pl
    } else {
        oteryn_client_ui::localization::tr(source)
    }
}

pub(super) fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &ReferencePreferences,
    (action_bar, selected): (bool, Option<&'static str>),
    search: &str,
) {
    let (_, field) = labeled_field(
        commands,
        parent,
        skins,
        localized("Search", "Szukaj"),
        "hotkeys.binding.search",
        search,
    );
    commands.entity(field).try_insert(SearchField);
    let mut bindings = keyboard_bindings();
    bindings.retain(|binding| on_action_bar_page(binding.id) == action_bar);
    table::build(commands, parent, skins, draft, &bindings, selected);
    let selected = selected.and_then(|id| bindings.iter().find(|binding| binding.id == id));
    let chord = selected.map_or("", |binding| draft.binding_chord(binding));
    let row = section::bar(commands, parent);
    commands.spawn((
        source::text(
            localized("Key", "Klawisz"),
            source::font(skins.font.clone(), false),
        ),
        Node {
            width: px(72.),
            ..default()
        },
        ChildOf(row),
    ));
    let shown = commands
        .spawn((
            Node {
                flex_basis: px(138.),
                flex_grow: 1.,
                min_width: px(105.),
                height: px(24.),
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(px(4.)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
            Name::new("hotkeys.binding.chord"),
            ChildOf(row),
        ))
        .id();
    commands.spawn((
        source::text(chord, source::font(skins.font.clone(), false)),
        ChordField,
        ChildOf(shown),
    ));
    let hint = selected.map_or_else(
        || {
            localized(
                "Select an action, then press its new key",
                "Wybierz akcję i naciśnij jej nowy klawisz",
            )
            .to_owned()
        },
        table::caption,
    );
    commands
        .spawn((
            source::text(hint, source::font(skins.font.clone(), false)),
            ChildOf(row),
        ))
        .try_insert((
            TextLayout::default(),
            Node {
                min_width: px(0.),
                flex_basis: px(150.),
                flex_grow: 1.,
                ..default()
            },
        ));
    let bar = section::bar(commands, parent);
    for (text, action, id) in [
        (
            localized("Set First Key", "Ustaw pierwszy"),
            Action::Primary,
            "hotkeys.binding.primary",
        ),
        (
            localized("Set Second Key", "Ustaw drugi"),
            Action::Secondary,
            "hotkeys.binding.secondary",
        ),
        (
            localized("Clear Second Key", "Usuń drugi"),
            Action::ClearSecondary,
            "hotkeys.binding.clear",
        ),
        (
            localized("Default", "Domyślne"),
            Action::Default,
            "hotkeys.binding.default",
        ),
    ] {
        let button = section::action(commands, bar, skins, text, 110., id, false);
        commands.entity(button).try_insert(action).observe(activate);
    }
}

/// Keep the caption and its input on the same line, leaving space for sibling actions.
pub(super) fn labeled_field(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    label: &str,
    id: &str,
    value: &str,
) -> (Entity, Entity) {
    let row = section::bar(commands, parent);
    commands.entity(row).try_insert(Node {
        width: percent(100.),
        flex_shrink: 0.,
        align_items: AlignItems::Center,
        column_gap: px(5.),
        flex_wrap: FlexWrap::Wrap,
        row_gap: px(2.),
        ..default()
    });
    commands.spawn((
        source::text(label, source::font(skins.font.clone(), false)),
        Node {
            width: px(72.),
            ..default()
        },
        ChildOf(row),
    ));
    let holder = commands
        .spawn((
            Node {
                flex_basis: px(138.),
                flex_grow: 1.,
                min_width: px(105.),
                ..default()
            },
            ChildOf(row),
        ))
        .id();
    let field = section::field(commands, holder, skins, id, value);
    (row, field)
}

#[derive(Component)]
pub(super) struct SearchField;

#[derive(Component)]
pub(super) struct SearchLabel(String);

pub(super) fn filter(
    fields: Query<&EditableText, (With<SearchField>, Changed<EditableText>)>,
    mut rows: Query<(&Action, &SearchLabel, &mut Node)>,
    mut state: ResMut<OptionsState>,
) {
    let Ok(field) = fields.single() else {
        return;
    };
    state.search = field.value().to_string();
    let query = state.search.trim().to_lowercase();
    for (action, label, mut node) in &mut rows {
        if let Action::Pick(id) = action {
            node.display = if query.is_empty()
                || id.replace('-', " ").contains(&query)
                || label.0.contains(&query)
            {
                Display::Flex
            } else {
                Display::None
            };
        }
    }
}

/// Restores an action's default primary chord; an action without one becomes unbound again.
/// Extra action-bar slots are unbound in their own action-bar storage, and utility actions keep
/// their first key with the custom hotkeys.
fn restore(p: &mut ReferencePreferences, binding: &PreferenceBinding) -> Result<(), String> {
    if binding.is_extra_action_bar_slot() {
        p.rebind_secondary(binding.id, "")
            .map_err(|error| error.to_string())?;
        return p.rebind(binding.id, "").map_err(|error| error.to_string());
    }
    if let Some(chord) = binding.utility_default() {
        p.rebind_secondary(binding.id, "")
            .map_err(|error| error.to_string())?;
        return p
            .rebind(binding.id, &chord)
            .map_err(|error| error.to_string());
    }
    if binding.default_chord.is_empty() {
        p.keybindings.remove(binding.id);
        return Ok(());
    }
    p.rebind(binding.id, binding.default_chord)
        .map_err(|error| error.to_string())
}

/// Keys that work the window itself and never become a key of an action.
fn belongs_to_window(chord: &str) -> bool {
    matches!(
        chord,
        "ESCAPE" | "ENTER" | "NUMPADENTER" | "ALT+F4" | "F4+ALT"
    )
}

/// `editKeybindKeyDown` of OTClient's `client_options/keybins.lua`: the pressed key shows at
/// once, and a key of another action says that it is used.
// The chord, its window and its guard are separate parts of the page.
#[allow(clippy::too_many_arguments)]
pub(super) fn capture(
    dialogs: Query<Entity, With<OptionsDialog>>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    focus: Res<InputFocus>,
    searches: Query<(), With<EditableText>>,
    mut texts: Query<&mut Text, With<ChordField>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
) {
    let Some(id) = state.binding.filter(|_| state.page.lists_bindings()) else {
        return;
    };
    if focus.get().is_some_and(|entity| searches.contains(entity))
        || state.generation != Some(owner.generation())
        || top_server_dialog(&owner)
        || !dialogs.iter().any(|dialog| guard.allows(dialog))
    {
        return;
    }
    let Some(chord) = keys.and_then(|keys| pressed_chord(&keys)) else {
        return;
    };
    if belongs_to_window(&chord) {
        return;
    }
    let Some(mut candidate) = owner.preferences_draft().cloned() else {
        return;
    };
    owner.settings.feedback = if candidate.rebind(id, &chord).is_err() {
        localized(
            "This hotkey is already in use.",
            "Ten skrót jest już zajęty.",
        )
        .into()
    } else {
        String::new()
    };
    for mut text in &mut texts {
        text.0.clone_from(&chord);
    }
    state.chord = Some(chord);
}

/// The key pressed for a picked action is not a hotkey of the game as well.
pub(super) fn mark_capture(
    mut commands: Commands,
    dialogs: Query<(Entity, Has<CapturesKeys>), With<OptionsDialog>>,
    owner: NonSend<HostOwner>,
    state: Res<OptionsState>,
) {
    let wanted = state.binding.is_some()
        && state.page.lists_bindings()
        && owner.preferences_draft().is_some();
    for (dialog, marked) in &dialogs {
        if wanted && !marked {
            commands.entity(dialog).try_insert(CapturesKeys);
        } else if marked && !wanted {
            commands.entity(dialog).remove::<CapturesKeys>();
        }
    }
}

pub(super) fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !state.page.lists_bindings()
        || !section::editable(&owner, &state, &guard, event.entity, state.page)
    {
        return;
    }
    let Ok(&action) = actions.get(event.entity) else {
        return;
    };
    if let Action::Pick(id) = action {
        state.binding = Some(id);
        state.chord = None;
        state.revision = state.revision.wrapping_add(1);
        return;
    }
    let Some(binding) = state.binding.and_then(|id| {
        keyboard_bindings()
            .into_iter()
            .find(|binding| binding.id == id)
    }) else {
        owner.settings.feedback =
            localized("Choose an action first", "Najpierw wybierz akcję").into();
        return;
    };
    let chord = state.chord.take().unwrap_or_else(|| {
        owner
            .preferences_draft()
            .map(|draft| draft.binding_chord(&binding).to_owned())
            .unwrap_or_default()
    });
    section::try_edit(
        &mut owner,
        &mut state,
        |p| match action {
            Action::Primary => p
                .rebind(binding.id, &chord)
                .map_err(|error| error.to_string()),
            Action::Secondary => p
                .rebind_secondary(binding.id, &chord)
                .map_err(|error| error.to_string()),
            Action::ClearSecondary => p
                .rebind_secondary(binding.id, "")
                .map_err(|error| error.to_string()),
            Action::Default | Action::Pick(_) => restore(p, &binding),
        },
        localized("Key binding changed", "Zmieniono skrót"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_input_actions::{ButtonState, NormalizedInputEvent};
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn press(app: &mut App, action: Action) {
        let button = app.world_mut().spawn(action).observe(activate).id();
        app.world_mut().trigger(Activate { entity: button });
    }
    fn pressed(app: &mut App, chord: &str) {
        app.world_mut().resource_mut::<OptionsState>().chord = Some(chord.into());
    }
    fn key(chord: &str) -> Result<NormalizedInputEvent, String> {
        let (code, modifiers) =
            crate::play::feature_local_reference_preferences::settings::parse_action_chord(chord)
                .ok_or(format!("chord {chord}"))?;
        Ok(NormalizedInputEvent::Key {
            code,
            modifiers,
            state: ButtonState::Pressed,
            repeat: false,
        })
    }

    #[test]
    fn rebinding_an_action_applies_saves_and_routes_the_new_chord() -> TestResult {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("bevy-options-keys.json");
        let result = (|| -> TestResult {
            let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
            press(&mut app, Action::Primary);
            assert_eq!(
                app.world().non_send::<HostOwner>().settings.feedback,
                localized("Choose an action first", "Najpierw wybierz akcję")
            );
            press(&mut app, Action::Pick("0165-hireling-open"));
            pressed(&mut app, "CTRL+ALT+SHIFT+F11");
            press(&mut app, Action::Primary);
            pressed(&mut app, "CTRL+ALT+SHIFT+F10");
            press(&mut app, Action::Secondary);
            let owner = app.world().non_send::<HostOwner>();
            let draft = owner.preferences_draft().ok_or("draft")?;
            assert_eq!(
                draft
                    .keybindings
                    .get("0165-hireling-open")
                    .map(String::as_str),
                Some("CTRL+ALT+SHIFT+F11")
            );
            assert!(
                !owner
                    .settings
                    .preferences
                    .keybindings
                    .contains_key("0165-hireling-open")
            );
            app.world_mut().non_send_mut::<HostOwner>().apply(true);
            let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
            assert_eq!(
                stored
                    .secondary_keybindings
                    .get("0165-hireling-open")
                    .map(String::as_str),
                Some("CTRL+ALT+SHIFT+F10")
            );
            // The new chords reach the feature as its own Ctrl+Shift+H; the old one is retired.
            let opened = key("CTRL+SHIFT+H")?;
            assert_eq!(
                stored.route_input(&[key("CTRL+ALT+SHIFT+F11")?])?,
                std::slice::from_ref(&opened)
            );
            assert_eq!(stored.route_input(&[key("CTRL+ALT+SHIFT+F10")?])?, [opened]);
            assert!(stored.route_input(&[key("CTRL+SHIFT+H")?])?.is_empty());
            // Default restores the registered chord.
            let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
            app.world_mut().resource_mut::<OptionsState>().binding = Some("0165-hireling-open");
            press(&mut app, Action::Default);
            let owner = app.world().non_send::<HostOwner>();
            assert_eq!(
                owner
                    .preferences_draft()
                    .ok_or("draft")?
                    .keybindings
                    .get("0165-hireling-open")
                    .map(String::as_str),
                Some("CTRL+SHIFT+H")
            );
            Ok(())
        })();
        fixture.close()?;
        result
    }

    #[test]
    fn extra_action_bar_slots_default_and_secondary_use_their_own_storage() -> TestResult {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("bevy-options-keys-slots.json");
        let result = (|| -> TestResult {
            let mut app = super::super::tests::app(Page::ActionBarHotkeys, Some(path.clone()))?;
            for slot in [5, 36, 450] {
                let id = keyboard_bindings()
                    .into_iter()
                    .find(|binding| binding.id == format!("local-spell-action-bar-spell-{slot}"))
                    .ok_or("slot binding")?
                    .id;
                press(&mut app, Action::Pick(id));
                pressed(&mut app, "CTRL+ALT+SHIFT+F9");
                press(&mut app, Action::Primary);
                let chord = |app: &App| -> Result<String, Box<dyn std::error::Error>> {
                    let owner = app.world().non_send::<HostOwner>();
                    let draft = owner.preferences_draft().ok_or("draft")?;
                    let binding = keyboard_bindings()
                        .into_iter()
                        .find(|binding| binding.id == id)
                        .ok_or("binding")?;
                    Ok(draft.binding_chord(&binding).to_owned())
                };
                assert_eq!(chord(&app)?, "CTRL+ALT+SHIFT+F9", "slot {slot}");
                pressed(&mut app, "CTRL+ALT+SHIFT+F8");
                press(&mut app, Action::Secondary);
                app.world_mut().non_send_mut::<HostOwner>().apply(false);
                let mut saved = crate::play::SettingsState::new(Some(path.clone()));
                assert_eq!(
                    saved
                        .preferences
                        .secondary_keybindings
                        .get(id)
                        .map(String::as_str),
                    Some("CTRL+ALT+SHIFT+F8")
                );
                for chord in ["CTRL+ALT+SHIFT+F9", "CTRL+ALT+SHIFT+F8"] {
                    saved.input(&[key(chord)?]);
                    assert!(
                        matches!(saved.take_custom_actions().as_slice(), [crate::play::CustomAction::ActionBar { slot: bound }] if *bound == slot)
                    );
                }
                press(&mut app, Action::Default);
                assert_eq!(chord(&app)?, "", "slot {slot}");
                app.world_mut().non_send_mut::<HostOwner>().apply(false);
                let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
                assert!(stored.action_keys.0.is_empty(), "slot {slot}");
                assert!(stored.secondary_keybindings.is_empty(), "slot {slot}");
            }
            Ok(())
        })();
        fixture.close()?;
        result
    }

    #[test]
    fn mouse_actions_are_not_offered_by_the_keyboard_editor() -> TestResult {
        let mut app = super::super::tests::app(Page::GeneralHotkeys, None)?;
        for id in [
            "0011-world-interaction-click",
            "0011-world-interaction-context",
        ] {
            assert!(keyboard_bindings().iter().all(|binding| binding.id != id));
            press(&mut app, Action::Pick(id));
            pressed(&mut app, "F9");
            press(&mut app, Action::Primary);
            assert_eq!(
                app.world().non_send::<HostOwner>().settings.feedback,
                localized("Choose an action first", "Najpierw wybierz akcję")
            );
        }
        Ok(())
    }
}
