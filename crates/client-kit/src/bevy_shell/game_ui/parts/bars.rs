//! Progress bar, scroll bar and the small arrow drawn from fixed UI pixels.
use super::*;
use crate::bevy_shell::local_art::{
    Art,
    controls::{BuiltIn, Sign},
    skin::Dress,
};
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::{ControlOrientation, Scrollbar, ScrollbarThumb};

/// The live state of a progress bar; change it to move the bar.
#[derive(Component, Debug)]
pub struct Progress {
    pub value: u64,
    pub max: u64,
    pub text: String,
    fill: Entity,
    label: Entity,
}

/// A bar of OTClient's height with its text in the middle.
pub fn progress(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (value, max): (u64, u64),
    text: &str,
    color: Color,
) -> Entity {
    let fill = commands
        .spawn((
            sheet::styled(
                "part.progress.fill",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(0.),
                    height: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(color),
            Dress::Progress,
            Pickable::IGNORE,
        ))
        .id();
    let label = commands
        .spawn(source::text(text, source::font(skins.font.clone(), false)))
        .id();
    commands
        .spawn((
            Progress {
                value,
                max,
                text: text.into(),
                fill,
                label,
            },
            sheet::styled(
                "part.progress",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            BackgroundColor(style::EDGE_DARK),
            style::sunken(),
            ChildOf(parent),
        ))
        .add_children(&[fill, label])
        .id()
}

pub fn project(
    bars: Query<&Progress, Changed<Progress>>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
) {
    for bar in &bars {
        // An empty range counts as full (`UIProgressBar:getProgress`).
        let share = if bar.max == 0 {
            1.
        } else {
            bar.value.min(bar.max) as f64 / bar.max as f64
        };
        if let Ok(mut fill) = nodes.get_mut(bar.fill) {
            fill.width = percent(share as f32 * 100.);
        }
        if let Ok(mut text) = texts.get_mut(bar.label)
            && text.0 != bar.text
        {
            text.0.clone_from(&bar.text);
        }
    }
}

/// Fills `bar` with this picture instead of the one its colour picks.
pub fn progress_art(commands: &mut Commands, bar: Entity, art: Art) {
    commands.queue(move |world: &mut World| {
        let fill = world.get::<Progress>(bar).map(|bar| bar.fill);
        if let Some(mut fill) = fill.and_then(|fill| world.get_entity_mut(fill).ok()) {
            fill.insert(Dress::Back(art));
        }
    });
}

/// A vertical scroll bar for the scroll area `target`.
pub fn scrollbar(commands: &mut Commands, parent: Entity, target: Entity) {
    let id = commands
        .spawn((
            Scrollbar {
                target,
                orientation: ControlOrientation::Vertical,
                min_thumb_length: 12.,
            },
            sheet::styled(
                "part.scrollbar",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::background("part.scrollbar"),
            sheet::border_color("part.scrollbar"),
        ))
        .with_child((
            ScrollbarThumb {
                border: px(1.).all(),
                ..default()
            },
            Name::new("part.scrollbar.thumb"),
            sheet::background("part.scrollbar.thumb"),
            sheet::border_color("part.scrollbar.thumb"),
        ))
        .id();
    commands.entity(parent).add_child(id);
}

pub fn mark(commands: &mut Commands, parent: Entity, node: impl Bundle, color: Color) {
    commands.spawn((
        node,
        BackgroundColor(color),
        Pickable::IGNORE,
        ChildOf(parent),
    ));
}

/// The arrows that point right and down.
pub const POINTERS: [Sign; 2] = [
    Sign::new("images/icon-arrow7x7-down.png", 7, 7),
    Sign::new("images/icon-arrow7x7-right.png", 7, 7),
];

/// A node for a drawing of our own that the picture of its parent replaces.
pub fn drawing(commands: &mut Commands, parent: Entity, rule: &'static str) -> Entity {
    commands
        .spawn((
            BuiltIn,
            sheet::styled(rule, Node::default()),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}

/// A right or down arrow at the right edge of a 20 px high control.
pub fn arrow(commands: &mut Commands, parent: Entity, right: bool) {
    let sign = commands
        .spawn((
            POINTERS[usize::from(right)],
            sheet::styled("part.arrow.sign", Node::default()),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    let parent = drawing(commands, sign, "part.arrow.drawing");
    for i in 0..4 {
        let d = i as f32;
        let size = 7. - 2. * d;
        let (w, h, x, y) = if right {
            (1., size, 3. - d, d)
        } else {
            (size, 1., d, 2. + d)
        };
        mark(
            commands,
            parent,
            sheet::styled(
                "part.arrow",
                Node {
                    position_type: PositionType::Absolute,
                    right: px(x),
                    top: px(y),
                    width: px(w),
                    height: px(h),
                    ..default()
                },
            ),
            Color::srgb_u8(210, 205, 193),
        );
    }
}
