use super::*;
use oteryn_client_ui::{actor_live_state, player_status};

#[derive(Component)]
struct StatusButton {
    generation: u64,
    target: EntityRef,
}

#[derive(Component)]
pub(in crate::bevy_shell::game_ui::hud) struct Details {
    target: EntityRef,
    status: Entity,
    follow: Entity,
}

pub(super) fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    entry: Entity,
    generation: u64,
    row: &WorldSpatialEntity,
    player_status: bool,
) {
    let labels = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(BAR_LEFT),
                top: px(22.),
                column_gap: px(5.),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();
    let mut label = || {
        commands
            .spawn(source::text("", source::font(skins.font.clone(), true)))
            .id()
    };
    let (status, follow) = (label(), label());
    commands.entity(labels).add_children(&[status, follow]);
    commands
        .entity(entry)
        .try_insert(Details {
            target: row.entity,
            status,
            follow,
        })
        .add_child(labels);

    if player_status && row.kind == oteryn_session::EntityKind::Player {
        let button = commands
            .spawn((
                Name::new("Player status"),
                StatusButton {
                    generation,
                    target: row.entity,
                },
                bevy::ui_widgets::Button,
                bevy::input_focus::tab_navigation::TabIndex(0),
                Node {
                    position_type: PositionType::Absolute,
                    right: px(5.),
                    height: px(13.),
                    padding: UiRect::horizontal(px(3.)),
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(57, 57, 57)),
            ))
            .observe(activate)
            .id();
        let caption = commands
            .spawn(source::text(
                tr!("Status"),
                source::font(skins.font.clone(), true),
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(entry).add_child(button);
    }
}

fn activate(
    event: On<Activate>,
    buttons: Query<&StatusButton>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
) {
    let Ok(button) = buttons.get(event.entity) else {
        return;
    };
    if button.generation == owner.generation()
        && guard.allows(event.entity)
        && !owner.modal_active()
        && let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
    {
        play.link.request_player_status(button.target);
    }
}

pub(in crate::bevy_shell::game_ui::hud) fn project(
    owner: NonSend<HostOwner>,
    mut rows: Query<(&Details, &mut Node)>,
    mut labels: Query<&mut Text>,
) {
    let Some(play) = &owner.play else { return };
    let follow = play.link.actor_live_state().follow_target();
    let (_, status) = play.link.player_status_panel();
    for (row, mut node) in &mut rows {
        let status = status
            .filter(|(target, _)| *target == row.target)
            .map(|(_, value)| player_status::view::caption(value));
        let follow = actor_live_state::view::follow_caption(follow, row.target);
        let height = px(if status.is_some() || follow.is_some() {
            34.
        } else {
            ROW_HEIGHT
        });
        if node.height != height {
            node.height = height;
        }
        for (entity, value) in [(row.status, status), (row.follow, follow)] {
            if let Ok(mut label) = labels.get_mut(entity)
                && label.0 != value.unwrap_or_default()
            {
                label.0 = value.unwrap_or_default().into();
            }
        }
    }
}
