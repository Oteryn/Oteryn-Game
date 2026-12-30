//! Progress bar, scroll bar and the small arrow drawn from fixed UI pixels.
use super::*;
use crate::bevy_shell::local_art::{Art, skin::Dress};
use bevy::ui_widgets::{ControlOrientation, Scrollbar, ScrollbarThumb};

/// The live state of a progress bar; change it to move the bar.
#[derive(Component, Debug)]
pub(in crate::bevy_shell::game_ui) struct Progress {
    pub value: u64,
    pub max: u64,
    pub text: String,
    fill: Entity,
    label: Entity,
}

/// A bar of OTClient's height with its text in the middle.
pub(in crate::bevy_shell::game_ui) fn progress(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (value, max): (u64, u64),
    text: &str,
    color: Color,
) -> Entity {
    let fill = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                top: px(0.),
                width: percent(0.),
                min_width: px(1.),
                height: percent(100.),
                ..default()
            },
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
            Node {
                width: percent(100.),
                height: px(16.),
                flex_shrink: 0.,
                border: px(1.).all(),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(style::EDGE_DARK),
            style::sunken(),
            ChildOf(parent),
        ))
        .add_children(&[fill, label])
        .id()
}

pub(super) fn project(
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
pub(in crate::bevy_shell::game_ui) fn progress_art(commands: &mut Commands, bar: Entity, art: Art) {
    commands.queue(move |world: &mut World| {
        let fill = world.get::<Progress>(bar).map(|bar| bar.fill);
        if let Some(mut fill) = fill.and_then(|fill| world.get_entity_mut(fill).ok()) {
            fill.insert(Dress::Back(art));
        }
    });
}

/// A vertical scroll bar for the scroll area `target`.
pub(in crate::bevy_shell::game_ui) fn scrollbar(
    commands: &mut Commands,
    parent: Entity,
    target: Entity,
) {
    let id = commands
        .spawn((
            Scrollbar {
                target,
                orientation: ControlOrientation::Vertical,
                min_thumb_length: 12.,
            },
            Node {
                width: px(12.),
                flex_shrink: 0.,
                border: px(1.).all(),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(37, 37, 37)),
            BorderColor::all(Color::srgb_u8(21, 21, 21)),
        ))
        .with_child((
            ScrollbarThumb {
                border: px(1.).all(),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(96, 96, 96)),
            BorderColor::all(Color::srgb_u8(125, 125, 125)),
        ))
        .id();
    commands.entity(parent).add_child(id);
}

pub(in crate::bevy_shell::game_ui) fn mark(
    commands: &mut Commands,
    parent: Entity,
    node: Node,
    color: Color,
) {
    commands.spawn((
        node,
        BackgroundColor(color),
        Pickable::IGNORE,
        ChildOf(parent),
    ));
}

/// A right or down arrow at the right edge of a 20 px high control, for fonts without triangles.
pub(in crate::bevy_shell::game_ui) fn arrow(commands: &mut Commands, parent: Entity, right: bool) {
    for i in 0..4 {
        let d = i as f32;
        let size = 7. - 2. * d;
        let (w, h, x, y) = if right {
            (1., size, 7. - d, 6. + d)
        } else {
            (size, 1., 4. + d, 8. + d)
        };
        mark(
            commands,
            parent,
            Node {
                position_type: PositionType::Absolute,
                right: px(x),
                top: px(y),
                width: px(w),
                height: px(h),
                ..default()
            },
            Color::srgb_u8(210, 205, 193),
        );
    }
}
