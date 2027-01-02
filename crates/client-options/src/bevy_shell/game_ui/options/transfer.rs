//! Row 164: the Misc page exports and imports the preferences, restores the last backup or
//! resets to defaults. Export writes the saved options and keeps the open draft's pending edits;
//! the other actions replace the saved options and reload the draft from the result.
use super::*;
use bevy::{text::EditableText, ui_widgets::Activate};
use std::path::Path;

#[derive(Component)]
pub struct PathField;
#[derive(Component, Clone, Copy)]
pub enum Action {
    Export,
    Import,
    Restore,
    Defaults,
}

/// The export file next to the preferences file.
fn default_path() -> String {
    crate::play::PreferenceStore::path()
        .map(|path| path.with_extension("export.json").display().to_string())
        .unwrap_or_default()
}

pub fn build(commands: &mut Commands, parent: Entity, skins: &Skins) {
    section::label(
        commands,
        parent,
        skins,
        widgets::localized("Options Transfer: file to export to or import from"),
    );
    let field = section::field(
        commands,
        parent,
        skins,
        "misc.transfer.path",
        &default_path(),
    );
    commands.entity(field).try_insert(PathField);
    let bar = section::bar(commands, parent);
    for (caption, action, id) in [
        ("Export", Action::Export, "misc.transfer.export"),
        ("Import", Action::Import, "misc.transfer.import"),
        ("Restore Backup", Action::Restore, "misc.transfer.restore"),
        (
            "Reset to Defaults",
            Action::Defaults,
            "misc.transfer.defaults",
        ),
    ] {
        let button = section::action(
            commands,
            bar,
            skins,
            widgets::localized(caption),
            140.,
            id,
            false,
        );
        commands.entity(button).try_insert(action).observe(activate);
    }
}

pub fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    fields: Query<&EditableText, With<PathField>>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Help) {
        return;
    }
    let Ok(&action) = actions.get(event.entity) else {
        return;
    };
    let path = fields
        .iter()
        .next()
        .map(|field| field.value().to_string().trim().to_owned())
        .unwrap_or_default();
    let result = (|| {
        if !matches!(action, Action::Export)
            && let Some(play) = &owner.play
        {
            play.view.require_minimap_preferences_writer()?;
        }
        let settings = &mut owner.settings;
        match action {
            Action::Export | Action::Import if path.is_empty() => {
                Err(std::io::Error::other("Enter a file path"))
            }
            Action::Export => settings.export_to(Path::new(&path)),
            Action::Import => settings.import_from(Path::new(&path)),
            Action::Restore => settings.restore_backup(),
            Action::Defaults => settings.reset_defaults(),
        }
    })();
    match result {
        Ok(()) => {
            if !matches!(action, Action::Export) && !owner.settings.preference_transfer_pending() {
                let saved = owner.settings.preferences.clone();
                owner.edit_preferences(|draft| *draft = saved);
            }
            owner.settings.feedback =
                if !matches!(action, Action::Export) && owner.settings.preference_save_pending() {
                    "Saving preferences…"
                } else {
                    match action {
                        Action::Export => "Options exported",
                        Action::Import => "Options imported and saved",
                        Action::Restore => "Backup restored and saved",
                        Action::Defaults => "Defaults restored and saved",
                    }
                }
                .into();
        }
        Err(error) => owner.settings.feedback = error.to_string(),
    }
    state.revision = state.revision.wrapping_add(1);
}
