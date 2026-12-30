//! Windows that the player opens into a sidebar that is already full.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::{GameRegions, Sidebar},
    ui::toolbar::grid::{ControlButton, ControlGrid},
};

fn item(widget: Option<Widget>, height: f32, low: f32) -> Item {
    Item {
        entity: Entity::PLACEHOLDER,
        widget,
        minimised: false,
        height,
        rows: Some((Entity::PLACEHOLDER, height - 20., low)),
    }
}

#[test]
fn the_new_window_gives_way_first_then_the_lowest_ones() {
    let items = [
        item(Some(Widget::BattleList), 170., 80.),
        item(Some(Widget::Skills), 150., 80.),
        item(None, 200., 40.),
    ];
    assert_eq!(plan(&items, 2, 520.), Some(Vec::new()));
    assert_eq!(plan(&items, 2, 400.), Some(vec![Change::Rows(2, 60.)]));
    assert_eq!(
        plan(&items, 2, 330.),
        Some(vec![Change::Rows(2, 40.), Change::Rows(1, 80.)])
    );
    // The skills cannot give enough rows, so they are minimised with their height kept.
    assert_eq!(
        plan(&items, 2, 200.),
        Some(vec![
            Change::Rows(2, 40.),
            Change::Rows(0, 80.),
            Change::Minimise(1)
        ])
    );
    assert_eq!(plan(&items, 2, 90.), None);
}

fn button(app: &mut App, id: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &ControlButton)>()
        .iter(world)
        .find_map(|(entity, button)| match button {
            ControlButton::Grid(control) => (control.id() == id).then_some(entity),
            _ => None,
        })
}

fn frame(app: &mut App, widget: Widget) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &WidgetFrame, &ComputedNode)>()
        .iter(world)
        .find_map(|(entity, frame, node)| {
            (frame.0 == widget && node.size().y > 0.).then_some(entity)
        })
}

/// The minimap, the equipment and the grid of the main buttons.
fn blocks(client: &mut Client) -> TestResult<Vec<Rect>> {
    let regions = client.app.world().resource::<GameRegions>();
    let (minimap, equipment) = (regions.minimap, regions.equipment);
    let world = client.app.world_mut();
    let grid = world
        .query_filtered::<Entity, With<ControlGrid>>()
        .single(world)?;
    let mut places = Vec::new();
    for (what, entity) in [
        ("the minimap", minimap),
        ("the equipment", equipment),
        ("the main buttons", grid),
    ] {
        places.push(client.shown(what, |_| Some(entity))?.1);
    }
    Ok(places)
}

/// Every open window of the column ends inside it.
fn all_inside(client: &mut Client, dock: Dock) -> TestResult {
    for _ in 0..8 {
        client.app.update();
    }
    let sidebar = client.app.world().resource::<Sidebar>();
    let pane = match dock {
        Dock::Right => sidebar.right_widgets,
        Dock::Extra => sidebar.extra_widgets,
        Dock::Left => sidebar.left_widgets,
    };
    let (_, area) = client.shown("the dock", |_| Some(pane))?;
    for widget in Widget::ALL {
        let Some(entity) = frame(&mut client.app, widget) else {
            continue;
        };
        if client
            .app
            .world()
            .get::<ChildOf>(entity)
            .map(ChildOf::parent)
            != Some(pane)
        {
            continue;
        }
        let (_, place) = client.shown(widget.title(), |_| Some(entity))?;
        assert!(
            place.min.y >= area.min.y - 1. && place.max.y <= area.max.y + 1.,
            "{widget:?} {place:?} in the column {area:?}"
        );
    }
    Ok(())
}

#[test]
fn a_window_opened_into_a_full_sidebar_makes_room_and_moves_no_fixed_block() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let before = blocks(&mut client)?;
            // The windows of the login are settled before the player opens one.
            for _ in 0..LOGIN_FRAMES {
                client.app.update();
            }
            client.click("the analysers button", |app| button(app, "shell.analysers"))?;
            client.wait("the analysers", |app| {
                frame(app, Widget::AnalyticsSelector).is_some()
            })?;
            all_inside(&mut client, Dock::Right)?;
            assert!(frame(&mut client.app, Widget::AnalyticsSelector).is_some());
            assert_eq!(blocks(&mut client)?, before, "{size:?}");
            // The button closes the window again.
            client.click("the analysers button", |app| button(app, "shell.analysers"))?;
            client.wait("no analysers", |app| {
                frame(app, Widget::AnalyticsSelector).is_none()
            })?;
        }
        Ok(())
    })
}

#[test]
fn a_window_goes_to_the_second_sidebar_while_that_has_room() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            for _ in 0..LOGIN_FRAMES {
                client.app.update();
            }
            client.click("the arrow for a second sidebar", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &SidebarArrow)>()
                    .iter(world)
                    .find_map(|(entity, arrow)| {
                        (arrow.side == Side::Right && arrow.add).then_some(entity)
                    })
            })?;
            let heights: Vec<_> = client
                .app
                .world()
                .resource::<SidebarWidgets>()
                .entries
                .iter()
                .map(|entry| (entry.widget, entry.minimised, entry.height))
                .collect();
            client.click("the analysers button", |app| button(app, "shell.analysers"))?;
            client.wait("the analysers in the second sidebar", |app| {
                let extra = app.world().resource::<Sidebar>().extra_widgets;
                frame(app, Widget::AnalyticsSelector).is_some_and(|entity| {
                    app.world().get::<ChildOf>(entity).map(ChildOf::parent) == Some(extra)
                })
            })?;
            all_inside(&mut client, Dock::Extra)?;
            let after = client.app.world().resource::<SidebarWidgets>();
            for (widget, minimised, height) in heights {
                let entry = after.entry(widget).ok_or("entry")?;
                assert_eq!((entry.minimised, entry.height), (minimised, height));
            }
        }
        Ok(())
    })
}
