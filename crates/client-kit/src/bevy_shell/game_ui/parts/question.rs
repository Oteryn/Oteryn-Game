//! The Yes/No box of OTClient's corelib/ui/uimessagebox.lua: Enter is Yes, Escape is No.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::tab_navigation::TabIndex,
    ui_widgets::Activate,
};

#[derive(Component)]
pub struct Question {
    owner: Entity,
}
#[derive(Component)]
struct Reply {
    question: Entity,
    yes: bool,
}

/// Sent to the entity that asked.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct Answer {
    #[event_target]
    pub owner: Entity,
    pub yes: bool,
}

fn word(yes: bool) -> &'static str {
    use oteryn_client_ui::localization::{Language, current};
    let (positive, negative) = match current() {
        Language::En => ("Yes", "No"),
        Language::De => ("Ja", "Nein"),
        Language::Es => ("Sí", "No"),
        Language::Pl => ("Tak", "Nie"),
        Language::Pt => ("Sim", "Não"),
        Language::Sv => ("Ja", "Nej"),
    };
    if yes { positive } else { negative }
}

/// Asks over every window. `owner` gets `Answer`; the box closes without one when `owner` is
/// despawned, so pass an entity that lives as long as the window, not a row it rebuilds.
pub fn ask(
    commands: &mut Commands,
    skins: &Skins,
    owner: Entity,
    title: &str,
    message: &str,
) -> Entity {
    let question = commands
        .spawn((
            Question { owner },
            GameModal,
            style::QUESTION_LAYER,
            sheet::named("Question"),
        ))
        .id();
    let panel = commands
        .spawn((
            super::super::dialog_frame(skins.frame.clone()),
            sheet::named("question.panel"),
            ChildOf(question),
        ))
        .id();
    source::dialog_caption(commands, panel, title, skins.font.clone());
    commands
        .spawn((
            source::text(message, source::font(skins.font.clone(), false)),
            ChildOf(panel),
        ))
        .try_insert(TextLayout::default());
    commands.spawn((
        sheet::named("question.groove"),
        style::sunken(),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(panel),
    ));
    // OTClient anchors the first button, Yes, to the right edge.
    let holder = commands
        .spawn((sheet::named("question.buttons"), ChildOf(panel)))
        .id();
    for yes in [false, true] {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 48.),
                Reply { question, yes },
                ChildOf(holder),
            ))
            .observe(reply)
            .id();
        // Without the focus a button cannot take Enter for itself.
        commands.entity(button).try_remove::<TabIndex>();
        commands.spawn((
            source::button_caption(word(yes), skins.font.clone()),
            ChildOf(button),
        ));
    }
    question
}

fn reply(
    event: On<Activate>,
    replies: Query<&Reply>,
    questions: Query<&Question>,
    guard: ModalGuard,
    mut outcomes: ResMut<Outcomes>,
    mut commands: Commands,
) {
    if guard.allows(event.entity)
        && let Ok(reply) = replies.get(event.entity)
        && let Ok(question) = questions.get(reply.question)
    {
        outcomes.answers.push((question.owner, reply.yes));
        commands.entity(reply.question).try_despawn();
    }
}

pub(super) fn keys(
    mut commands: Commands,
    mut keys: MessageReader<KeyboardInput>,
    questions: Query<(Entity, Ref<Question>)>,
    owners: Query<Entity>,
    guard: ModalGuard,
    mut outcomes: ResMut<Outcomes>,
) {
    let mut front = None;
    for (entity, question) in &questions {
        if !owners.contains(question.owner) {
            commands.entity(entity).try_despawn();
        } else if guard.allows(entity) {
            front = Some((entity, question));
        }
    }
    // The key press that opened the box does not answer it, nor does its repeat.
    let Some((entity, question)) = front.filter(|(_, question)| !question.is_added()) else {
        keys.clear();
        return;
    };
    for key in keys.read() {
        if key.state != ButtonState::Pressed || key.repeat {
            continue;
        }
        let yes = match key.key_code {
            KeyCode::Enter | KeyCode::NumpadEnter => true,
            KeyCode::Escape => false,
            _ => continue,
        };
        outcomes.answers.push((question.owner, yes));
        commands.entity(entity).try_despawn();
        break;
    }
    keys.clear();
}

/// Runs in `Last`; see `Outcomes`.
pub(super) fn deliver(
    mut commands: Commands,
    mut outcomes: ResMut<Outcomes>,
    owners: Query<Entity>,
) {
    if outcomes.answers.is_empty() {
        return;
    }
    for (owner, yes) in std::mem::take(&mut outcomes.answers) {
        if owners.contains(owner) {
            commands.trigger(Answer { owner, yes });
        }
    }
}

#[cfg(test)]
mod tests {
    use oteryn_client_ui::localization::{Language, with_language};

    #[test]
    fn the_two_answers_follow_the_language() {
        let words = Language::ALL
            .map(|language| with_language(language, || (super::word(true), super::word(false))));
        assert_eq!(
            words,
            [
                ("Yes", "No"),
                ("Ja", "Nein"),
                ("Sí", "No"),
                ("Tak", "Nie"),
                ("Sim", "Não"),
                ("Ja", "Nej"),
            ]
        );
    }
}
