//! The Yes/No box of OTClient's corelib/ui/uimessagebox.lua: Enter is Yes, Escape is No.
use super::*;
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::tab_navigation::TabIndex,
    ui_widgets::Activate,
};

#[derive(Component)]
pub(super) struct Question {
    owner: Entity,
}
#[derive(Component)]
struct Reply {
    question: Entity,
    yes: bool,
}

/// Sent to the entity that asked.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub(in crate::bevy_shell::game_ui) struct Answer {
    #[event_target]
    pub owner: Entity,
    pub yes: bool,
}

fn word(yes: bool) -> &'static str {
    use oteryn_client_ui::localization::{Language, current};
    match (current() == Language::Pl, yes) {
        (false, true) => "Yes",
        (false, false) => "No",
        (true, true) => "Tak",
        (true, false) => "Nie",
    }
}

/// Asks over every window. `owner` gets `Answer`; the box closes without one when `owner` is
/// despawned, so pass an entity that lives as long as the window, not a row it rebuilds.
pub(in crate::bevy_shell::game_ui) fn ask(
    commands: &mut Commands,
    skins: &Skins,
    owner: Entity,
    title: &str,
    message: &str,
) -> Entity {
    let question = commands
        .spawn((
            Question { owner },
            Name::new("Question"),
            GameModal,
            style::QUESTION_LAYER,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            super::super::dialog_frame(skins.frame.clone()),
            Node {
                min_width: px(246.),
                max_width: px(480.),
                padding: UiRect {
                    left: px(15.),
                    right: px(15.),
                    top: px(32.),
                    bottom: px(12.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(10.),
                ..default()
            },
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
        Node {
            width: percent(100.),
            height: px(2.),
            border: UiRect::vertical(px(1.)),
            flex_shrink: 0.,
            ..default()
        },
        style::sunken(),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(panel),
    ));
    // OTClient anchors the first button, Yes, to the right edge.
    let holder = commands
        .spawn((
            Node {
                width: percent(100.),
                justify_content: JustifyContent::FlexEnd,
                column_gap: px(10.),
                flex_shrink: 0.,
                ..default()
            },
            ChildOf(panel),
        ))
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
