//! The Help page's local help guide: choose a topic and read it in the options window.
use super::*;
use crate::play::help::Topic;
use bevy::ui_widgets::Activate;

#[derive(Component, Clone, Copy)]
pub struct Pick(pub Topic);

pub fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    help: Option<&(Topic, String)>,
) {
    let selected = help.map(|(topic, _)| *topic);
    section::label(commands, parent, skins, keys::localized("Help", "Pomoc"));
    let bar = section::bar(commands, parent);
    for topic in Topic::ALL {
        let button = section::action(
            commands,
            bar,
            skins,
            if keys::polish() {
                match topic {
                    Topic::Faq => "Najczęstsze pytania",
                    Topic::Manual => "Podręcznik gracza",
                    Topic::Controls => "Sterowanie",
                    Topic::Support => "Pomoc i zgłoszenia",
                }
            } else {
                topic.label()
            },
            150.,
            &format!("misc.help.{topic:?}"),
            selected.is_some_and(|chosen| chosen == topic),
        );
        commands
            .entity(button)
            .try_insert(Pick(topic))
            .observe(pick);
    }
    if let Some((_, text)) = help {
        section::label(commands, parent, skins, text);
    }
}

pub fn pick(
    event: On<Activate>,
    picks: Query<&Pick>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Help) {
        return;
    }
    let Ok(&Pick(topic)) = picks.get(event.entity) else {
        return;
    };
    state.help_topic = Some(topic);
    state.revision = state.revision.wrapping_add(1);
}
