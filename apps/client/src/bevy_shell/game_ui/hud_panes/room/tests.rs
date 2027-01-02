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
        folded: widget.map(|_| MINIMISED),
        close: None,
    }
}

#[test]
fn a_tracker_that_cannot_be_minimised_is_closed_last() {
    let tracker = |close| Item {
        rows: None,
        close,
        ..item(None, 200., 0.)
    };
    let items = [
        item(Some(Widget::BattleList), 170., 80.),
        tracker(Some(Entity::PLACEHOLDER)),
        tracker(None),
    ];
    assert_eq!(plan(&items, 2, 420.), Some(vec![Change::Minimise(0)]));
    assert_eq!(
        plan(&items, 2, 230.),
        Some(vec![Change::Minimise(0), Change::Close(1)])
    );
    // The new window itself never goes.
    assert_eq!(plan(&items, 1, 230.), None);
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

#[test]
fn a_tracker_built_again_is_not_a_window_that_the_player_opened() {
    let mut world = World::new();
    let [old, new, other] = std::array::from_fn(|_| world.spawn_empty().id());
    let shown = |entity| {
        let place = Place {
            dock: Dock::Right,
            minimised: false,
            height: 100.,
            framed: false,
        };
        HashMap::from_iter([(entity, place)])
    };
    // The new one has its height at once, or one frame after the old one is gone.
    for gap in [false, true] {
        let mut watch = Watch {
            seen: shown(old),
            ..default()
        };
        if gap {
            assert_eq!(watch.changed(&HashMap::default()), (None, None));
            watch.seen = HashMap::default();
        }
        assert_eq!(watch.changed(&shown(new)), (None, Some(new)), "{gap}");
        watch.seen = shown(new);
        assert_eq!(watch.changed(&shown(new)), (None, None));
        watch.seen = HashMap::default();
        assert_eq!(watch.changed(&shown(other)), (Some(other), None));
    }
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
        Dock::LeftInner => sidebar.left_inner_widgets,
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
            // A battle list as long as the player can pull it leaves no room in the first one.
            client
                .app
                .world_mut()
                .resource_mut::<SidebarWidgets>()
                .entry_mut(Widget::BattleList)
                .ok_or("battle list")?
                .height = Some(MAX_CONTENT);
            for _ in 0..LOGIN_FRAMES {
                client.app.update();
            }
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

/// The column, its scroll offset and the windows in it.
type Docked = (Rect, f32, Vec<(Entity, Rect)>);

/// The windows on show in the right sidebar and the place of that column, in window pixels.
fn docked(client: &Client) -> TestResult<Docked> {
    let world = client.app.world();
    let rect = |entity: Entity| -> Option<Rect> {
        let node = world.get::<ComputedNode>(entity)?;
        let at = world.get::<UiGlobalTransform>(entity)?;
        Some(Rect::from_center_size(at.translation, node.size()))
    };
    let pane = world.resource::<Sidebar>().right_widgets;
    let analysers = world.resource::<GameRegions>().analyzers;
    let mut windows = Vec::new();
    for child in world.get::<Children>(pane).ok_or("no windows")?.iter() {
        if child == analysers {
            if let Some(reports) = world.get::<Children>(child) {
                windows.extend(reports.iter());
            }
        } else if world.get::<FillPane>(child).is_none() {
            windows.push(child);
        }
    }
    let windows = windows
        .into_iter()
        .filter_map(|entity| Some((entity, rect(entity)?)))
        .filter(|(_, place)| place.height() > 0.)
        .collect();
    let node = world.get::<ComputedNode>(pane).ok_or("no column")?;
    let hidden = (node.content_size().y - node.size().y).max(0.);
    Ok((rect(pane).ok_or("no column")?, hidden, windows))
}

type Open = fn(&mut Client) -> TestResult;

/// Runs the frames in which the column makes room.
fn settle(client: &mut Client) {
    for _ in 0..30 {
        client.app.update();
    }
}

/// The party as the server answers: eight members.
fn party_answer(client: &Client) -> TestResult {
    use oteryn_client_runtime::party::{PartyResponse, party};
    let members = (1..=8)
        .map(|handle| party::PartyEntry {
            channel: None,
            handle,
            name: format!("Member {handle}"),
            leader: handle == 1,
            expires_at: 0,
            list: vec![],
            party_spell_remaining_ms: None,
        })
        .collect();
    let view = party::PartyResult {
        disposition: party::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members,
        invitations: vec![],
    };
    client.outbox.bevy_party_response(&PartyResponse {
        status: oteryn_session::CommandStatus::Accepted,
        operation: party::encode_party_result(&party::PartyResult::refused(
            party::PartyDisposition::Ok,
        ))
        .map_err(|_| "operation")?,
        view: Some(party::encode_party_result(&view).map_err(|_| "view")?),
    });
    Ok(())
}

#[test]
fn every_window_opened_into_a_full_column_shows_its_header() -> TestResult {
    scenario(|| {
        let mut client = Client::new([1440, 1320], |_, outbox| {
            outbox.bevy_party_selected(true, true, "Member 1");
            Ok(())
        })?;
        settle(&mut client);
        let steps: [(&str, Open); 4] = [
            ("the spell list", |client| {
                client.app.world_mut().resource_scope(
                    |world, mut dock: Mut<crate::bevy_shell::game_ui::spell_dock_state::Dock>| {
                        dock.toggle(world.non_send::<HostOwner>());
                    },
                );
                Ok(())
            }),
            ("the analytics selector", |client| {
                client
                    .app
                    .world_mut()
                    .resource_mut::<SidebarWidgets>()
                    .set_open(Widget::AnalyticsSelector, true);
                Ok(())
            }),
            ("the party", |client| {
                client.link()?.open_party();
                Ok(())
            }),
            ("the task tracker", |client| {
                let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
                owner.task_tracker = Some(owner.generation());
                Ok(())
            }),
        ];
        for (what, open) in steps {
            let (_, _, before) = docked(&client)?;
            open(&mut client)?;
            settle(&mut client);
            if what == "the party" {
                // The members come long after the window.
                party_answer(&client)?;
                settle(&mut client);
            }
            let (column, hidden, after) = docked(&client)?;
            let opened: Vec<_> = after
                .iter()
                .filter(|(entity, _)| !before.iter().any(|(old, _)| old == entity))
                .collect();
            assert_eq!(opened.len(), 1, "{what} is open");
            for (_, place) in opened {
                assert!(
                    place.min.y >= column.min.y - 1. && place.min.y + HEADER <= column.max.y + 1.,
                    "the header of {what} {place:?} in the column {column:?}"
                );
            }
            // A full column makes room, so it neither scrolls nor cuts a window off.
            assert!(hidden <= 2., "{what}: {hidden} px do not fit");
            for (entity, place) in &after {
                assert!(
                    place.min.y >= column.min.y - 1. && place.min.y + HEADER <= column.max.y + 1.,
                    "{what}: {entity} {place:?} in the column {column:?}"
                );
            }
        }
        let layout = client.app.world().resource::<SidebarWidgets>();
        assert!(
            layout.entries.iter().any(|entry| entry.minimised),
            "the windows need more room than the column has"
        );
        Ok(())
    })
}

#[test]
fn a_column_that_fits_again_forgets_how_far_it_was_scrolled() -> TestResult {
    scenario(|| {
        let mut client = Client::new([1440, 1320], |_, _| Ok(()))?;
        settle(&mut client);
        let pane = client.app.world().resource::<Sidebar>().right_widgets;
        client
            .app
            .world_mut()
            .get_mut::<ScrollPosition>(pane)
            .ok_or("the column does not scroll")?
            .y = 300.;
        settle(&mut client);
        let place = client.app.world().get::<ScrollPosition>(pane);
        assert_eq!(place.map(|place| place.y), Some(0.));
        Ok(())
    })
}

#[test]
fn a_window_without_a_frame_comes_back_when_its_sidebar_is_closed() -> TestResult {
    scenario(|| {
        let mut client = Client::new([1440, 1320], |_, _| Ok(()))?;
        client
            .app
            .world_mut()
            .resource_mut::<SidebarWidgets>()
            .set_sidebar(Side::Right, true);
        settle(&mut client);
        let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
        owner.task_tracker = Some(owner.generation());
        settle(&mut client);
        let sidebar = client.app.world().resource::<Sidebar>();
        let (extra, right) = (sidebar.extra_widgets, sidebar.right_widgets);
        // The tracker stands where `fit` puts a window that the first column cannot hold.
        let world = client.app.world_mut();
        let tracker = world
            .query_filtered::<Entity, With<crate::bevy_shell::game_ui::task_tracker::Tracker>>()
            .single(world)?;
        client.app.world_mut().entity_mut(extra).add_child(tracker);
        settle(&mut client);
        let parent = |client: &Client, entity| {
            client
                .app
                .world()
                .get::<ChildOf>(entity)
                .map(ChildOf::parent)
        };
        assert_eq!(parent(&client, tracker), Some(extra));
        client
            .app
            .world_mut()
            .resource_mut::<SidebarWidgets>()
            .set_sidebar(Side::Right, false);
        settle(&mut client);
        assert_eq!(parent(&client, tracker), Some(right));
        Ok(())
    })
}
