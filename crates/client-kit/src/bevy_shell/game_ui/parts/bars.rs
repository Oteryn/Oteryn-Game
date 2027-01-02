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
            sheet::named("part.progress.fill"),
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
            sheet::named("part.progress"),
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

/// A vertical scroll bar with its two arrows for the scroll area `target`.
pub fn scrollbar(commands: &mut Commands, parent: Entity, target: Entity) -> Entity {
    let rail = commands
        .spawn((sheet::named("part.scrollbar.rail"), ChildOf(parent)))
        .id();
    commands
        .spawn((
            Scrollbar {
                target,
                orientation: ControlOrientation::Vertical,
                min_thumb_length: 12.,
            },
            sheet::named("part.scrollbar"),
            sheet::background("part.scrollbar"),
            sheet::border_color("part.scrollbar"),
            ChildOf(rail),
        ))
        .with_child((
            ScrollbarThumb {
                border: px(1.).all(),
                ..default()
            },
            Name::new("part.scrollbar.thumb"),
            sheet::background("part.scrollbar.thumb"),
            sheet::border_color("part.scrollbar.thumb"),
        ));
    for up in [true, false] {
        // The keyboard scrolls the list itself, so Tab passes the arrows.
        let arrow = super::super::hud_panes::scroll::arrow(commands, rail, target, up, [0.; 3]);
        commands.entity(arrow).try_insert(Name::new(if up {
            "part.scrollbar.up"
        } else {
            "part.scrollbar.down"
        }));
    }
    rail
}

/// The same bar that takes no room while the whole content fits.
pub fn scrollbar_when_needed(commands: &mut Commands, parent: Entity, target: Entity) {
    let rail = scrollbar(commands, parent, target);
    commands
        .entity(rail)
        .try_insert(WhenNeeded(target))
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
}

#[derive(Component)]
pub(super) struct WhenNeeded(Entity);

pub(super) fn needed(mut rails: Query<(&WhenNeeded, &mut Node)>, areas: Query<&ComputedNode>) {
    for (rail, mut node) in &mut rails {
        let long = areas
            .get(rail.0)
            .is_ok_and(|area| area.content_size().y > area.size().y + 0.5);
        let wanted = if long { Display::Flex } else { Display::None };
        if node.display != wanted {
            node.display = wanted;
        }
    }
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

#[cfg(test)]
mod tests {
    use super::super::super::hud_panes::scroll::Step;
    use super::*;

    #[test]
    fn a_scroll_bar_has_two_arrows_and_shows_only_for_a_long_text() {
        let mut app = App::new();
        app.add_systems(Update, needed);
        let world = app.world_mut();
        let parent = world.spawn(Node::default()).id();
        let size = Vec2::new(50., 100.);
        let area = world
            .spawn(ComputedNode {
                size,
                content_size: size,
                ..default()
            })
            .id();
        scrollbar_when_needed(&mut world.commands(), parent, area);
        world.flush();
        let ends: Vec<_> = world
            .query::<&Step>()
            .iter(world)
            .map(|step| (step.target, step.direction))
            .collect();
        assert_eq!(ends, [(area, -1), (area, 1)]);
        let shown = |app: &mut App| {
            app.update();
            let world = app.world_mut();
            let mut rails = world.query_filtered::<&Node, With<WhenNeeded>>();
            rails
                .iter(world)
                .map(|node| node.display)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&mut app), [Display::None]);
        for (height, wanted) in [(140., Display::Flex), (100., Display::None)] {
            if let Some(mut node) = app.world_mut().get_mut::<ComputedNode>(area) {
                node.content_size.y = height;
            }
            assert_eq!(shown(&mut app), [wanted]);
        }
    }
}
