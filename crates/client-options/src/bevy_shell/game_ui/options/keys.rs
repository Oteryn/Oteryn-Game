//! Row 147: General and Action Bar Hotkeys key bindings; each action gets a primary and a secondary chord.
use super::*;
use crate::bevy_shell::game_ui::{modal::CapturesKeys, shared::chord as pressed_chord};
use crate::bevy_shell::ui::sheet;
use crate::play::{PreferenceBinding, ReferencePreferences, preference_bindings};
use bevy::{text::EditableText, ui_widgets::Activate};

/// Shows the key that the player pressed for the selected action, or the action's own key.
#[derive(Component)]
pub(super) struct ChordField;
#[derive(Component, Clone, Copy)]
pub enum Action {
    Pick(&'static str),
    Primary,
    Secondary,
    ClearPrimary,
    ClearSecondary,
    Default,
}

/// The bindings a keyboard chord can edit; the mouse-backed world actions have no chord.
pub fn keyboard_bindings() -> Vec<PreferenceBinding> {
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

pub fn localized(source: &'static str, pl: &'static str) -> &'static str {
    if polish() {
        pl
    } else {
        oteryn_client_ui::localization::tr(source)
    }
}

pub fn build(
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
        sheet::styled("hotkeys.binding.caption", Node::default()),
        ChildOf(row),
    ));
    let shown = commands
        .spawn((
            sheet::styled(
                "hotkeys.binding.chord",
                Node {
                    flex_basis: px(138.),
                    flex_grow: 1.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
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
            sheet::styled(
                "hotkeys.binding.hint",
                Node {
                    flex_basis: px(150.),
                    flex_grow: 1.,
                    ..default()
                },
            ),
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
            localized("Clear First Key", "Usuń pierwszy"),
            Action::ClearPrimary,
            "hotkeys.binding.clear_first",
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
    commands.entity(row).try_insert(sheet::styled(
        "hotkeys.binding.line",
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            flex_wrap: FlexWrap::Wrap,
            ..default()
        },
    ));
    commands.spawn((
        source::text(label, source::font(skins.font.clone(), false)),
        sheet::styled("hotkeys.binding.caption", Node::default()),
        ChildOf(row),
    ));
    let holder = commands
        .spawn((
            sheet::styled(
                "hotkeys.binding.holder",
                Node {
                    flex_basis: px(138.),
                    flex_grow: 1.,
                    ..default()
                },
            ),
            ChildOf(row),
        ))
        .id();
    let field = section::field(commands, holder, skins, id, value);
    (row, field)
}

#[derive(Component)]
pub(super) struct SearchField;

/// The name of an action and its keys, which the search finds as well
/// (`performeSearchActions` of OTClient's `client_options/keybins.lua`).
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

/// Says which action already has the key, or only that one has it, as with a key of the other chat
/// mode.
fn in_use(draft: &ReferencePreferences, id: &str, chord: &str) -> String {
    use crate::play::feature_local_reference_preferences::settings::parse_action_chord;
    let wanted = parse_action_chord(chord);
    let same = |value: &str| wanted.is_some() && parse_action_chord(value) == wanted;
    let owner = keyboard_bindings()
        .iter()
        .filter(|binding| binding.id != id)
        .find(|binding| {
            same(draft.binding_chord(binding)) || draft.binding_secondary(binding).is_some_and(same)
        })
        .map(table::caption)
        .or_else(|| {
            let custom = draft.custom_hotkeys.keys().any(|value| same(value));
            custom.then(|| localized("Custom Hotkeys", "Własne skróty").to_owned())
        });
    match owner {
        Some(owner) => lfmt!("This hotkey is already in use: {owner}.", owner = owner),
        None => localized(
            "This hotkey is already in use.",
            "Ten skrót jest już zajęty.",
        )
        .to_owned(),
    }
}

/// Restores an action's default keys: no secondary chord, and no primary one without a default.
/// Extra action-bar slots are unbound in their own action-bar storage, and utility actions keep
/// their first key with the custom hotkeys.
fn restore(p: &mut ReferencePreferences, binding: &PreferenceBinding) -> Result<(), String> {
    p.rebind_secondary(binding.id, "")
        .map_err(|error| error.to_string())?;
    let result = if binding.is_extra_action_bar_slot() {
        p.rebind(binding.id, "")
    } else if let Some(chord) = binding.utility_default() {
        p.rebind(binding.id, &chord)
    } else if binding.default_chord.is_empty() {
        p.keybindings.remove(binding.id);
        Ok(())
    } else {
        p.rebind(binding.id, binding.default_chord)
    };
    result.map_err(|error| error.to_string())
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
        in_use(&candidate, id, &chord)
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

pub fn activate(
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
                .map_err(|_| in_use(p, binding.id, &chord)),
            Action::Secondary => p
                .rebind_secondary(binding.id, &chord)
                .map_err(|_| in_use(p, binding.id, &chord)),
            Action::ClearPrimary => p.rebind(binding.id, "").map_err(|error| error.to_string()),
            Action::ClearSecondary => p
                .rebind_secondary(binding.id, "")
                .map_err(|error| error.to_string()),
            Action::Default | Action::Pick(_) => restore(p, &binding),
        },
        localized("Key binding changed", "Zmieniono skrót"),
    );
}

#[cfg(test)]
#[test]
fn the_default_of_an_action_takes_away_its_second_key() -> Result<(), Box<dyn std::error::Error>> {
    let bindings = keyboard_bindings();
    let battle = bindings
        .iter()
        .find(|binding| binding.id == "0017-battle-toggle")
        .ok_or("battle list")?;
    let mut draft = ReferencePreferences::default();
    draft.rebind(battle.id, "CTRL+ALT+SHIFT+F6")?;
    draft.rebind_secondary(battle.id, "CTRL+ALT+SHIFT+F7")?;
    restore(&mut draft, battle)?;
    assert_eq!(draft.binding_chord(battle), battle.default_chord);
    assert!(!draft.secondary_keybindings.contains_key(battle.id));
    Ok(())
}
