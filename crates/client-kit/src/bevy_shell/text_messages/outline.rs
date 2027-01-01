//! The black edge around the lines over the map.
use super::*;
use crate::bevy_shell::text_outline::{COPIES, LINE_PX, Outline};
use crate::bevy_shell::ui::sheet;
use bevy::{
    text::LineHeight,
    ui::{ComputedNode, UiGlobalTransform, widget::TextShadow},
};

/// A black copy of the line `of`, moved by `at`.
#[derive(Component)]
pub struct Edge {
    of: Entity,
    at: Vec2,
}

/// The copies of every line, for the back of the screen they stand on.
pub(super) fn copies(commands: &mut Commands, skins: &Skins, lines: &[Entity]) -> Vec<Entity> {
    lines
        .iter()
        .flat_map(|&of| COPIES.map(|(at, shadow)| (of, at, shadow)))
        .map(|(of, at, shadow)| {
            commands
                .spawn((
                    oteryn_client_ui_bevy::text(
                        "",
                        oteryn_client_ui_bevy::font(skins.font.clone(), false),
                    ),
                    sheet::styled(
                        "text_messages.outline",
                        Node {
                            position_type: PositionType::Absolute,
                            display: Display::None,
                            ..default()
                        },
                    ),
                ))
                .insert((
                    Outline,
                    Edge { of, at },
                    LineHeight::Px(LINE_PX),
                    TextLayout::justify(Justify::Center),
                    TextColor(Color::BLACK),
                    TextShadow {
                        offset: shadow,
                        color: Color::BLACK,
                    },
                ))
                .id()
        })
        .collect()
}

/// A line that is not one of its copies.
type Original = (Line, Without<Edge>);

/// Puts the copies behind their lines, as the last layout placed them.
pub fn follow(
    mut copies: Query<(&Edge, &mut Text, &mut Node, &ChildOf)>,
    places: Query<(&ComputedNode, &UiGlobalTransform)>,
    lines: Query<(&Text, Option<&Children>), Original>,
    spans: Query<&TextSpan>,
) {
    for (copy, mut text, mut node, parent) in &mut copies {
        let mut words = String::new();
        if let Ok((line, children)) = lines.get(copy.of) {
            words.push_str(&line.0);
            for span in spans.iter_many(children.into_iter().flatten()).flatten() {
                words.push_str(&span.0);
            }
        }
        let place = |entity| {
            let (node, at) = places.get(entity).ok()?;
            Some((Rect::from_center_size(at.translation, node.size()), node))
        };
        let (Some((line, sized)), Some((screen, _))) = (place(copy.of), place(parent.parent()))
        else {
            continue;
        };
        let shown = !words.is_empty() && !line.is_empty();
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        if text.0 != words {
            text.0 = words;
        }
        if shown {
            let scale = sized.inverse_scale_factor();
            let at = (line.min - screen.min) * scale + copy.at;
            let place = [px(at.x), px(at.y), px(line.width() * scale)];
            if [node.left, node.top, node.width] != place {
                [node.left, node.top, node.width] = place;
            }
        }
    }
}
