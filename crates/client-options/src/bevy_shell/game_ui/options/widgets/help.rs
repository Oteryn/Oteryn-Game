//! Expandable explanations remain in the scrolling page, beside their controls.
use super::*;
use crate::bevy_shell::ui::sheet;

#[derive(Component)]
struct Help(Entity);

pub(super) fn wrap(commands: &mut Commands, skins: &Skins, field: Row, editor: Entity) -> Entity {
    let Some(explanation) = field.help() else {
        return editor;
    };
    let container = commands
        .spawn(sheet::styled(
            "options.help",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    let line = commands
        .spawn(sheet::styled(
            "options.help.line",
            Node {
                display: Display::Grid,
                width: percent(100.),
                flex_shrink: 0.,
                grid_template_columns: vec![GridTrack::flex(1.), GridTrack::px(12.)],
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let detail = commands
        .spawn((
            Name::new(format!("{}.help.text", field.id)),
            source::text(
                localized(explanation),
                source::font(skins.font.clone(), false),
            ),
            sheet::styled_as(
                "options.help.text",
                Node {
                    display: Display::None,
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::default())
        .id();
    let button = sign(commands, &format!("{}.help", field.id));
    commands
        .entity(button)
        .try_insert(Help(detail))
        .observe(activate);
    commands.entity(line).add_children(&[editor, button]);
    commands.entity(container).add_children(&[line, detail]);
    container
}

/// The round sign at the right end of a row, 12 pixels wide, with an "i" in it.
fn sign(commands: &mut Commands, id: &str) -> Entity {
    let ink = Color::srgb_u8(192, 192, 192);
    let sign = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::picking::hover::Hovered::default(),
            TabIndex(0),
            Control::Help,
            Name::new(id.to_owned()),
            sheet::styled_as(
                "options.help.sign",
                Node {
                    border_radius: BorderRadius::MAX,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            BorderColor::all(ink),
            sheet::background("options.help.sign"),
        ))
        .id();
    for (top, height) in [(1., 1.), (3., 5.)] {
        commands.spawn((
            sheet::styled(
                "options.help.sign.mark",
                Node {
                    position_type: PositionType::Absolute,
                    top: px(top),
                    height: px(height),
                    ..default()
                },
            ),
            BackgroundColor(ink),
            Pickable::IGNORE,
            ChildOf(sign),
        ));
    }
    sign
}

fn activate(
    event: On<bevy::ui_widgets::Activate>,
    targets: Query<&Help>,
    nodes: Query<&Node>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut commands: Commands,
) {
    if !guard.allows(event.entity)
        || owner.preferences_draft().is_none()
        || top_server_dialog(&owner)
    {
        return;
    }
    let Ok(target) = targets.get(event.entity) else {
        return;
    };
    let Ok(node) = nodes.get(target.0) else {
        return;
    };
    let mut node = node.clone();
    node.display = if node.display == Display::None {
        Display::Flex
    } else {
        Display::None
    };
    commands.entity(target.0).try_insert(node);
}
