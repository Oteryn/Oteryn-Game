//! The player drags the battle list by its title in the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::GameRegions,
};

const HELD: Widget = Widget::BattleList;

fn title(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &TitleBar)>()
        .iter(world)
        .find_map(|(entity, bar)| (bar.widget == HELD).then_some(entity))
}

fn frame(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &WidgetFrame)>()
        .iter(world)
        .find_map(|(entity, frame)| (frame.0 == HELD).then_some(entity))
}

fn gaps(app: &mut App) -> usize {
    let world = app.world_mut();
    world
        .query_filtered::<&Node, With<WidgetFrame>>()
        .iter(world)
        .filter(|node| node.margin.top != px(0.))
        .count()
}

fn order(app: &App) -> Vec<(Widget, Dock, bool)> {
    app.world()
        .resource::<SidebarWidgets>()
        .entries
        .iter()
        .map(|entry| (entry.widget, entry.dock, entry.floating))
        .collect()
}

#[test]
fn a_dragged_window_follows_the_pointer_and_floats_where_it_is_dropped() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let (_, map) = client.shown("the map", |app| {
                Some(app.world().resource::<GameRegions>().world)
            })?;
            let (_, before) = client.shown("the battle list", frame)?;
            let (_, bar) = client.shown("the title", title)?;
            let to = client.hold_drag_to(("the title", title), map.center())?;
            let grab = bar.center() - before.min;
            for held in [true, false] {
                if !held {
                    client.drop_held()?;
                    client.wait("the floating window", |app| {
                        app.world()
                            .resource::<SidebarWidgets>()
                            .entry(HELD)
                            .is_some_and(|entry| entry.floating)
                    })?;
                }
                // The pointer moves in one frame and the window is laid out in the next.
                for _ in 0..3 {
                    client.app.update();
                }
                let (_, now) = client.shown("the dragged battle list", frame)?;
                let off = (now.min + grab - to).abs();
                assert!(
                    off.max_element() <= 3.,
                    "{size:?}, held {held}: {now:?} is not under the pointer at {to}"
                );
                assert_eq!(gaps(&mut client.app), 0);
            }
        }
        Ok(())
    })
}

#[test]
fn a_gap_opens_where_the_window_would_be_dropped_and_closes_after_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
        let places = order(&client.app);
        let (_, bar) = client.shown("the title", title)?;
        client.hold_drag_to(("the title", title), bar.center() + Vec2::new(-8., 2.))?;
        client.app.update();
        assert_eq!(gaps(&mut client.app), 1);
        client.drop_held()?;
        client.app.update();
        assert_eq!(gaps(&mut client.app), 0);
        assert_eq!(order(&client.app), places);
        Ok(())
    })
}
