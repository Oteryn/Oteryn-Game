//! Where the parts of a window lie at UI scale 1, for the tests of the windows' layouts.
use crate::bevy_shell::click_harness::{TestResult, options_page::named};
use crate::bevy_shell::game_ui::live_client_tests::batch36_layout::drawn_width;
use bevy::{prelude::*, text::TextLayoutInfo, ui::UiGlobalTransform};

pub(in crate::bevy_shell::game_ui) use crate::bevy_shell::click_harness::SCREENS;

fn area(app: &App, entity: Entity) -> Option<Rect> {
    let world = app.world();
    let node = world.get::<ComputedNode>(entity)?;
    let place = world.get::<UiGlobalTransform>(entity)?;
    let scale = node.inverse_scale_factor();
    Some(Rect::from_center_size(
        place.translation * scale,
        node.size() * scale,
    ))
}

/// The part of this name, in UI pixels.
pub(in crate::bevy_shell::game_ui) fn place(app: &mut App, name: &str) -> TestResult<Rect> {
    let entity = named(app, name).ok_or_else(|| format!("{name} is absent"))?;
    area(app, entity).ok_or_else(|| format!("{name} has no layout").into())
}

/// The part of this name is this wide and high, to one pixel of rounding.
pub(in crate::bevy_shell::game_ui) fn measures(
    app: &mut App,
    name: &str,
    size: [f32; 2],
) -> TestResult {
    let found = place(app, name)?.size();
    if (found - Vec2::from_array(size)).abs().max_element() > 1. {
        return Err(format!("{name} is {found} instead of {size:?}").into());
    }
    Ok(())
}

/// No text of the window is wider than its own part or leaves the part it stands in.
pub(in crate::bevy_shell::game_ui) fn texts_fit(app: &mut App, window: &str) -> TestResult {
    let root = named(app, window).ok_or_else(|| format!("{window} is absent"))?;
    let world = app.world();
    let mut open = vec![root];
    let mut seen = 0;
    while let Some(entity) = open.pop() {
        for child in world.get::<Children>(entity).into_iter().flatten() {
            open.push(*child);
            let (Some(text), Some(node)) =
                (world.get::<Text>(*child), world.get::<ComputedNode>(*child))
            else {
                continue;
            };
            if text.trim().is_empty() || node.size().min_element() <= 0. {
                continue;
            }
            seen += 1;
            let (Some(own), Some(parent)) = (area(app, *child), area(app, entity)) else {
                continue;
            };
            let drawn = world
                .get::<TextLayoutInfo>(*child)
                .map_or(0., |info| drawn_width(info) * node.inverse_scale_factor());
            // Places are whole pixels, so a part of a pixel cannot stick out of them.
            if drawn.floor() > own.width() + 1.
                || own.min.x < parent.min.x - 1.
                || own.max.x > parent.max.x + 1.
            {
                return Err(format!(
                    "{:?} is {drawn} wide at {own:?} in {parent:?} of {window}",
                    text.0
                )
                .into());
            }
        }
    }
    if seen == 0 {
        return Err(format!("{window} shows no text").into());
    }
    Ok(())
}
