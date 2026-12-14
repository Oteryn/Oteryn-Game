//! The last death report remains readable in the game HUD after acknowledgement.
use super::*;
use bevy::{ui::ScrollPosition, ui_widgets::ScrollArea};

#[derive(Component)]
pub(super) struct ReportPanel;

#[derive(Component)]
pub(super) enum ReportLine {
    Details,
    Feedback,
}

pub(super) fn spawn(commands: &mut Commands, skins: &Skins, world: Entity) {
    let panel = commands
        .spawn((
            ReportPanel,
            ScrollArea,
            ScrollPosition::default(),
            GlobalZIndex(6),
            Node {
                position_type: PositionType::Absolute,
                left: px(8.),
                bottom: px(8.),
                width: percent(55.),
                max_width: px(360.),
                max_height: percent(45.),
                padding: UiRect::all(px(6.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                overflow: Overflow::scroll_y(),
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgba(0.07, 0.07, 0.07, 0.94)),
        ))
        .id();
    let font = source::font(skins.font.clone(), false);
    for (kind, color) in [
        (ReportLine::Details, Color::WHITE),
        (ReportLine::Feedback, source::TEXT_COLOR),
    ] {
        let line = commands
            .spawn((
                kind,
                source::text("", font.clone()),
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .try_insert((TextColor(color), TextLayout::default()))
            .id();
        commands.entity(panel).add_child(line);
    }
    commands.entity(world).add_child(panel);
}

pub(super) fn project(
    owner: NonSend<HostOwner>,
    mut panel: Query<(&mut Node, &mut ScrollPosition), With<ReportPanel>>,
    mut lines: Query<(&ReportLine, &mut Text, &mut Node), Without<ReportPanel>>,
    mut previous: Local<Option<(u64, u64)>>,
) {
    let Ok((mut panel, mut offset)) = panel.single_mut() else {
        return;
    };
    let notice = owner.play.as_ref().and_then(|play| {
        let text = play.view.death_hud_notice()?;
        Some(((owner.generation(), play.view.death_sequence()), text))
    });
    let (key, text) = notice.unzip();
    if key != *previous {
        *offset = ScrollPosition::default();
        *previous = key;
    }
    let (details, feedback) = text.unwrap_or_default();
    let display = if key.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    if panel.display != display {
        panel.display = display;
    }
    for (line, mut text, mut node) in &mut lines {
        let value = match line {
            ReportLine::Details => &details,
            ReportLine::Feedback => &feedback,
        };
        if text.0 != *value {
            text.0.clone_from(value);
        }
        let display = if value.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }
}
