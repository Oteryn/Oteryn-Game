//! Row 149: the hotkey pages' hotkey sets (select, add, rename, remove) and Chat On / Chat Off.
use super::*;
use bevy::{text::EditableText, ui_widgets::Activate};

#[derive(Component)]
pub(super) struct NameField;
#[derive(Component, Clone)]
pub(super) enum Action {
    Select(String),
    Add,
    Rename,
    /// Asks first, as `removePreset` in `client_options/keybins.lua` does.
    Remove,
    ConfirmRemove,
    KeepPreset,
    Chat(bool),
    AutoSwitch(bool),
}

pub(super) fn build(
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
        Node {
            width: px(73.),
            align_self: AlignSelf::Center,
            ..default()
        },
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
        Node {
            width: px(73.),
            align_self: AlignSelf::Center,
            ..default()
        },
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

pub(super) fn activate(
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
        .map(|field| field.value().to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn press(app: &mut App, action: Action) {
        let button = app.world_mut().spawn(action).observe(activate).id();
        app.world_mut().trigger(Activate { entity: button });
    }

    #[test]
    fn manual_mode_survives_chat_selection_until_auto_switch_is_enabled() -> TestResult {
        let mut app = super::super::tests::app(Page::GeneralHotkeys, None)?;
        press(&mut app, Action::AutoSwitch(false));
        press(&mut app, Action::Chat(true));
        let manual = |app: &App| {
            app.world()
                .non_send::<HostOwner>()
                .preferences_draft()
                .map(|p| p.manual_hotkey_profile)
        };
        assert_eq!(manual(&app), Some(true));
        press(&mut app, Action::AutoSwitch(true));
        assert_eq!(manual(&app), Some(false));
        Ok(())
    }

    #[test]
    fn hotkey_sets_add_select_and_chat_mode_apply_and_route_keys() -> TestResult {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("bevy-options-sets.json");
        let result = (|| -> TestResult {
            let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
            app.world_mut()
                .spawn((NameField, EditableText::new("Hunt")));
            press(&mut app, Action::Add);
            press(&mut app, Action::Chat(false));
            let draft = app
                .world()
                .non_send::<HostOwner>()
                .preferences_draft()
                .cloned()
                .ok_or("draft")?;
            assert_eq!(draft.hotkey_contexts.selected, "Hunt");
            assert!(draft.hotkey_contexts.presets.contains_key("Default"));
            assert!(!draft.hotkey_contexts.chat_on);
            press(&mut app, Action::Select("Default".into()));
            app.world_mut().non_send_mut::<HostOwner>().apply(true);
            let stored = crate::play::SettingsState::new(Some(path.clone())).preferences;
            assert_eq!(stored.hotkey_contexts.selected, "Default");
            assert_eq!(stored.hotkey_contexts.presets.len(), 2);
            assert!(!stored.hotkey_contexts.chat_on);
            // Removing the last set is refused and leaves the draft as it was.
            let mut app = super::super::tests::app(Page::GeneralHotkeys, Some(path.clone()))?;
            for _ in 0..2 {
                press(&mut app, Action::Remove);
                press(&mut app, Action::ConfirmRemove);
            }
            let owner = app.world().non_send::<HostOwner>();
            assert_eq!(
                owner
                    .preferences_draft()
                    .ok_or("draft")?
                    .hotkey_contexts
                    .presets
                    .len(),
                1
            );
            assert_eq!(
                owner.settings.feedback,
                "Invalid preferences or conflicting key binding"
            );
            Ok(())
        })();
        fixture.close()?;
        result
    }
}
