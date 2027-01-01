//! The Interface page chooses the client language; the saved choice is used from the next start.
use super::*;
use bevy::ui_widgets::Activate;
use oteryn_client_ui::localization::Language;

#[derive(Component, Clone, Copy)]
pub struct Choice(pub Language);

pub fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &crate::play::ReferencePreferences,
) {
    widgets::help::heading(
        commands,
        parent,
        skins,
        tr!("Client Language (used after the client restarts)"),
        "interface.language",
    );
    let bar = section::bar(commands, parent);
    for language in Language::ALL {
        let button = section::action(
            commands,
            bar,
            skins,
            language.name(),
            100.,
            &format!("interface.language.{}", language.code()),
            draft.language() == language,
        );
        commands
            .entity(button)
            .try_insert(Choice(language))
            .observe(select);
    }
}

pub fn select(
    event: On<Activate>,
    choices: Query<&Choice>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Interface) {
        return;
    }
    let Ok(&Choice(language)) = choices.get(event.entity) else {
        return;
    };
    owner.edit_preferences(|draft| draft.set_language(language));
    state.revision = state.revision.wrapping_add(1);
}
