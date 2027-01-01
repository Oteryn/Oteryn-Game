use super::*;
use crate::bevy_shell::ui::sheet;
#[derive(Component)]
pub enum Strip {
    Day(bool),
    Floor,
}

/// The left edge of the floor strip beside the zoom buttons.
const FLOORS_LEFT: f32 = 22.;

pub(super) fn clock(commands: &mut Commands, panel: Entity, handle: &Handle<Image>) {
    for tail in [false, true] {
        let part = commands
            .spawn((
                Strip::Day(tail),
                ImageNode::new(handle.clone()),
                sheet::styled(
                    "minimap.clock.strip",
                    Node {
                        position_type: PositionType::Absolute,
                        display: Display::None,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(panel).add_child(part);
    }
}

pub fn layers(
    commands: &mut Commands,
    skins: &Skins,
    panel: Entity,
    handle: &Handle<Image>,
    generation: u64,
) {
    use crate::play::MinimapNavigation as Nav;
    let layer = commands
        .spawn((
            Name::new("Minimap layer"),
            Strip::Floor,
            ImageNode::new(handle.clone()),
            sheet::styled_as(
                "minimap.floors",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(FLOORS_LEFT),
                    top: px(ROSE + otui::ROSE_GAP - 1.),
                    height: px(TRACK),
                    ..default()
                },
            ),
        ))
        .id();
    for (name, action, top) in [
        ("minimap-floor-up", Nav::FloorUp, 0.),
        ("minimap-floor-down", Nav::FloorDown, 50.),
    ] {
        let button = commands
            .spawn((
                Name::new(name),
                NavigationControl { generation, action },
                bevy::ui_widgets::Button,
                sheet::styled_as(
                    "minimap.floor.button",
                    Node {
                        position_type: PositionType::Absolute,
                        top: percent(top),
                        width: percent(100.),
                        height: percent(50.),
                        ..default()
                    },
                ),
            ))
            .observe(navigate)
            .id();
        commands.entity(layer).add_child(button);
    }
    // The scale of the floors at the right of the strip, and the pointer on the shown one.
    let scale = commands
        .spawn((
            sheet::styled(
                "Minimap floor scale",
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            ),
            sheet::background("Minimap floor scale"),
            sheet::border_color("Minimap floor scale"),
            Pickable::IGNORE,
        ))
        .id();
    let knob = art::fixed(
        commands,
        &skins.font,
        "minimap-floor-knob",
        Vec2::new(6., 7.),
    );
    commands
        .entity(knob)
        .try_insert((LayerKnob([44., 4.]), Pickable::IGNORE))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(36.);
        });
    commands.entity(panel).add_children(&[layer, scale, knob]);
}

// The 31-pixel viewport wraps across the end of the daily strip.
fn day_crop(start: u32, tail: bool) -> (f32, Rect) {
    let first = (124 - start).min(31);
    let (left, x, width) = if tail {
        (6 + first, 0, 31 - first)
    } else {
        (6, start, first)
    };
    (
        left as f32,
        Rect::new(x as f32, 0., (x + width) as f32, 31.),
    )
}
/// The place of a floor on the scale. Some worlds count their floors below zero, and the map
/// shows those as the positive ones.
pub(super) fn shown_floor(floor: i16) -> i16 {
    floor.saturating_abs().min(15)
}
fn floor_crop(floor: i16) -> Rect {
    let x = f32::from(shown_floor(floor)) * 14.;
    Rect::new(x, 0., x + 14., 67.)
}
pub fn update(
    owner: NonSend<HostOwner>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    mut parts: Query<(&Strip, &mut Node, &mut ImageNode)>,
) {
    let Some(play) = &owner.play else { return };
    if parts.is_empty() {
        return;
    }
    let start = play
        .view
        .minimap_minute()
        .map(|m| u32::from(m % 1440) * 124 / 1440);
    #[cfg(feature = "live-ui")]
    let start = start.or_else(|| preview.is_some().then_some(100));
    for (part, mut node, mut image) in &mut parts {
        let (left, rect) = match part {
            Strip::Floor => (FLOORS_LEFT, floor_crop(play.view.minimap_camera().2)),
            Strip::Day(tail) => start.map_or((6., Rect::default()), |x| day_crop(x, *tail)),
        };
        let display = if rect.width() > 0. {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        if node.left != px(left) {
            node.left = px(left);
        }
        if node.width != px(rect.width()) {
            node.width = px(rect.width());
        }
        if image.rect != Some(rect) {
            image.rect = Some(rect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strip_bounds_and_midnight() {
        for x in 0..124 {
            let (left, a) = day_crop(x, false);
            let (right, b) = day_crop(x, true);
            assert_eq!(left + a.width(), right);
            assert_eq!(right + b.width(), 37.);
            assert!(a.max.x <= 124. && b.min.x == 0.);
        }
        assert_eq!(day_crop(123, false).1.width(), 1.);
        assert_eq!(day_crop(0, true).1.width(), 0.);
        assert_eq!(floor_crop(-7), floor_crop(7));
        assert_eq!(floor_crop(7).min.x, 98.);
        assert_eq!(floor_crop(16).max.x, 224.);
    }
}
