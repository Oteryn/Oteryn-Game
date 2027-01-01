//! Row 149: the hotkey pages' hotkey sets (select, add, rename, remove) and Chat On / Chat Off.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{text::EditableText, ui_widgets::Activate};

#[derive(Component)]
pub struct NameField;
#[derive(Component, Clone)]
pub enum Action {
    Select(String),
    /// A preset with the default keys.
    New,
    Add,
    Rename,
    /// Asks first, as `removePreset` in `client_options/keybins.lua` does.
    Remove,
    ConfirmRemove,
    KeepPreset,
    Chat(bool),
    AutoSwitch(bool),
}

pub fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &crate::play::ReferencePreferences,
    removing: Option<&str>,
) {
    let sets = &draft.hotkey_contexts;

    let bar = section::bar(commands, parent);
    commands.spawn((
        source::text(
            keys::localized("Preset", "Zestaw"),
            source::font(skins.font.clone(), false),
        ),
        sheet::styled(
            "options.preset.caption",
            Node {
                align_self: AlignSelf::Center,
                ..default()
            },
        ),
        ChildOf(bar),
    ));
    for name in sets.presets.keys() {
        let button = section::action(
            commands,
            bar,
            skins,
            name,
            120.,
            &format!("hotkeys.set.{name}"),
            *name == sets.selected,
        );
        commands
            .entity(button)
            .try_insert(Action::Select(name.clone()))
            .observe(activate);
    }
    let (bar, field) = keys::labeled_field(
        commands,
        parent,
        skins,
        keys::localized("Name", "Nazwa"),
        "hotkeys.set.name",
        &sets.selected,
    );
    commands.entity(field).try_insert(NameField);
    for (caption, action, id) in [
        (
            keys::localized("New Preset", "Nowy zestaw"),
            Action::New,
            "hotkeys.set.new",
        ),
        (
            keys::localized("Copy Preset", "Kopiuj zestaw"),
            Action::Add,
            "hotkeys.set.add",
        ),
        (
            keys::localized("Rename", "Zmień nazwę"),
            Action::Rename,
            "hotkeys.set.rename",
        ),
        (
            keys::localized("Remove", "Usuń"),
            Action::Remove,
            "hotkeys.set.remove",
        ),
    ] {
        let button = section::action(commands, bar, skins, caption, 73., id, false);
        commands.entity(button).try_insert(action).observe(activate);
    }
    if let Some(current) = removing {
        let question = lfmt!(
            "Do you really want to delete the preset '{current}'?",
            current = current
        );
        section::label(commands, parent, skins, &question);
        let bar = section::bar(commands, parent);
        for (caption, action, id) in [
            (tr!("Ok"), Action::ConfirmRemove, "hotkeys.set.remove.ok"),
            (
                tr!("Cancel"),
                Action::KeepPreset,
                "hotkeys.set.remove.cancel",
            ),
        ] {
            let button = section::action(commands, bar, skins, caption, 73., id, false);
            commands.entity(button).try_insert(action).observe(activate);
        }
    }
    let bar = section::bar(commands, parent);
    commands.spawn((
        source::text(
            keys::localized("Edit keys", "Edytuj skróty"),
            source::font(skins.font.clone(), false),
        ),
        sheet::styled(
            "options.preset.caption",
            Node {
                align_self: AlignSelf::Center,
                ..default()
            },
        ),
        ChildOf(bar),
    ));
    for (caption, chat_on) in [
        (keys::localized("Chat On", "Czat włączony"), true),
        (keys::localized("Chat Off", "Czat wyłączony"), false),
    ] {
        let button = section::action(
            commands,
            bar,
            skins,
            caption,
            90.,
            &format!("hotkeys.chat.{chat_on}"),
            sets.chat_on == chat_on,
        );
        commands
            .entity(button)
            .try_insert(Action::Chat(chat_on))
            .observe(activate);
    }
    let auto = !draft.manual_hotkey_profile && !draft.chat_context_hotkeys;
    let button = section::action(
        commands,
        bar,
        skins,
        if auto {
            keys::localized("Auto-switch with chat: On", "Automatyczna zmiana: tak")
        } else {
            keys::localized("Auto-switch with chat: Off", "Automatyczna zmiana: nie")
        },
        160.,
        "hotkeys.chat.auto",
        auto,
    );
    commands
        .entity(button)
        .try_insert(Action::AutoSwitch(!auto))
        .observe(activate);
}

pub fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    fields: Query<&EditableText, With<NameField>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !state.page.edits_hotkey_set()
        || !section::editable(&owner, &state, &guard, event.entity, state.page)
    {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    let name = fields
        .iter()
        .next()
        .map(|field| field.value().to_string().trim().to_owned())
        .unwrap_or_default();
    let action = action.clone();
    let asked = state.removing.take();
    if matches!(action, Action::Remove | Action::KeepPreset) {
        if matches!(action, Action::Remove) {
            state.removing = owner
                .preferences_draft()
                .map(|draft| draft.hotkey_contexts.selected.clone());
        }
        state.revision = state.revision.wrapping_add(1);
        return;
    }
    section::try_edit(
        &mut owner,
        &mut state,
        |p| {
            let selected = p.hotkey_contexts.selected.clone();
            let manual = p.manual_hotkey_profile;
            let switching = matches!(&action, Action::Select(_) | Action::Chat(_));
            let result = match action {
                Action::Select(name) => p.select_hotkey_profile(&name),
                Action::New => p.new_hotkey_profile(&name),
                Action::Add => p.add_hotkey_profile(&name),
                Action::Rename => p.rename_hotkey_profile(&selected, &name),
                Action::ConfirmRemove => match &asked {
                    Some(name) => p.remove_hotkey_profile(name),
                    None => Ok(()),
                },
                Action::Remove | Action::KeepPreset => Ok(()),
                Action::Chat(chat_on) => p.select_hotkey_context(chat_on),
                Action::AutoSwitch(enabled) => {
                    p.manual_hotkey_profile = !enabled;
                    p.chat_context_hotkeys = false;
                    Ok(())
                }
            };
            // The context selectors enable automatic routing by default.
            // Keep an explicit manual choice while browsing sets or chat modes.
            if switching && manual {
                p.manual_hotkey_profile = true;
            }
            result.map_err(|error| error.to_string())
        },
        keys::localized("Hotkey set changed", "Zmieniono zestaw"),
    );
}
