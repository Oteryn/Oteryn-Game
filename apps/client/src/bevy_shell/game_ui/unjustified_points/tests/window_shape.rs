//! The widget under the pointer: it stands in the right sidebar, folds, closes and opens again.
use super::{batch11_points::toolbar_button, *};
use crate::bevy_shell::{
    click_harness::{Client, TestResult, options_page::named, scenario},
    game_ui::{Sidebar, hud_panes::tracker::Fold, live_client_tests::layout::SCREENS},
};

const WINDOW: &str = "unjustified_points.window";

/// A button of the widget.
fn part<C: Component>(app: &mut App) -> Option<Entity> {
    let window = named(app, WINDOW)?;
    let world = app.world_mut();
    let found: Vec<Entity> = world
        .query_filtered::<Entity, With<C>>()
        .iter(world)
        .collect();
    let world = app.world();
    found.into_iter().find(|entity| {
        std::iter::successors(Some(*entity), |at| {
            world.get::<ChildOf>(*at).map(ChildOf::parent)
        })
        .any(|at| at == window)
    })
}

fn summary_shows(app: &mut App, shown: Display) -> bool {
    let world = app.world_mut();
    world
        .query_filtered::<&Node, With<summary::Summary>>()
        .iter(world)
        .any(|node| node.display == shown)
}

#[test]
fn the_widget_stands_in_the_sidebar_and_keeps_its_shape() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut client = Client::new(size, |owner, outbox| {
                owner.enter_character(Some([9; 16]));
                outbox.bevy_pvp_initialize();
                Ok(())
            })?;
            client.click("Unjustified Points", toolbar_button)?;
            client.scroll_sidebar_to("the widget", |app| named(app, WINDOW))?;
            let (window, whole) = client.shown("the widget", |app| named(app, WINDOW))?;
            let world = client.app.world();
            let pane = world
                .get_resource::<Sidebar>()
                .ok_or("sidebar")?
                .right_widgets;
            assert_eq!(
                world.get::<ChildOf>(window).map(ChildOf::parent),
                Some(pane)
            );

            client.scroll_sidebar_to("Minimise", part::<Fold>)?;
            client.click("Minimise", part::<Fold>)?;
            client.wait("the title alone", |app| summary_shows(app, Display::None))?;
            client.wait("a lower widget", |app| {
                named(app, WINDOW)
                    .and_then(|window| app.world().get::<ComputedNode>(window))
                    .is_some_and(|node| node.size().y * node.inverse_scale_factor < whole.height())
            })?;

            client.scroll_sidebar_to("Close", part::<Control>)?;
            client.click("Close", part::<Control>)?;
            client.wait("the closed widget", |app| named(app, WINDOW).is_none())?;
            client.click("Unjustified Points", toolbar_button)?;
            client.wait("the title alone again", |app| {
                named(app, WINDOW).is_some() && summary_shows(app, Display::None)
            })?;
            client.scroll_sidebar_to("Maximise", part::<Fold>)?;
            client.click("Maximise", part::<Fold>)?;
            client.wait("the whole widget", |app| summary_shows(app, Display::Flex))?;
        }
        Ok(())
    })
}
