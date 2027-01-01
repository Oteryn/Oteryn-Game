//! The windows of the battle lists that the player added, in the dock and in its file.
use super::*;
use crate::play::feature_0017_attack::view::BattleListPreferences;

/// Gives the character this many battle lists.
pub(super) fn lists(app: &mut App, count: usize) {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let lists = &mut owner.settings.preferences.battle_lists;
    lists.truncate(1);
    lists.extend((1..count).map(|index| BattleListPreferences {
        name: format!("List {index}"),
        ..default()
    }));
}

fn enter(app: &mut App, character: u8) {
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .enter_character(Some([character; 16]));
    app.update();
}

/// Drags the window by its title and drops it at (20, 120), in the left sidebar.
fn drop_left(app: &mut App, widget: Widget) -> TestResult {
    let bar = entity_with::<TitleBar>(app, |bar| bar.widget == widget)?;
    let pointer = pointer(app)?;
    let hit = bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0., None, None);
    app.world_mut().trigger(PointerDragStart {
        entity: bar,
        pointer: pointer.clone(),
        button: PointerButton::Primary,
        hit,
    });
    app.world_mut().trigger(PointerDragEnd {
        entity: bar,
        pointer,
        button: PointerButton::Primary,
        distance: Vec2::new(-1000., 0.),
    });
    app.update();
    Ok(())
}

#[test]
fn each_battle_list_has_a_window_of_its_own_as_long_as_it_exists() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let mut app = playing_app(fixture.path().join("battle-windows.json"))?;
    for count in [1, 2, 4, 3, 1] {
        lists(&mut app, count);
        app.update();
        for list in 0..4 {
            let widget = Widget::of_battle_list(list).ok_or("window")?;
            assert_eq!(
                frame_node(&mut app, widget)?.display == Display::Flex,
                list < count,
                "list {list} of {count}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_added_battle_list_stays_where_the_player_dragged_it_after_a_reload() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let mut app = playing_app(fixture.path().join("battle-drag.json"))?;
    enter(&mut app, 6);
    app.world_mut()
        .resource_mut::<SidebarWidgets>()
        .set_sidebar(Side::Left, true);
    lists(&mut app, 2);
    app.update();
    let second = Widget::BattleExtra(1);
    let place = |app: &App, widget| {
        app.world()
            .resource::<SidebarWidgets>()
            .entry(widget)
            .copied()
    };
    assert_eq!(
        place(&app, second).map(|entry| (entry.dock, entry.placed)),
        Some((Dock::Right, true))
    );
    let first = place(&app, Widget::BattleList);
    let sidebar = *app.world().resource::<super::super::super::Sidebar>();
    for (pane, x) in [(sidebar.left_widgets, 88.), (sidebar.right_widgets, 1192.)] {
        app.world_mut().entity_mut(pane).insert((
            ComputedNode {
                size: Vec2::new(176., 600.),
                inverse_scale_factor: 1.,
                ..default()
            },
            UiGlobalTransform::from_translation(Vec2::new(x, 300.)),
        ));
    }
    drop_left(&mut app, second)?;
    if let Some(entry) = app
        .world_mut()
        .resource_mut::<SidebarWidgets>()
        .entry_mut(second)
    {
        entry.height = Some(200.);
        entry.minimised = true;
    }
    app.update();
    let moved = place(&app, second).ok_or("second list")?;
    assert_eq!((moved.dock, moved.floating), (Dock::Left, false));
    let file = app
        .world()
        .non_send::<HostOwner>()
        .dock_layout_path()
        .ok_or("dock path")?;
    enter(&mut app, 7);
    settle_dock(&mut app);
    let loaded = SidebarWidgets::load(&file)?;
    assert_eq!(loaded.entry(second).copied(), Some(moved));
    assert_eq!(loaded.entry(Widget::BattleList).copied(), first);

    enter(&mut app, 6);
    lists(&mut app, 2);
    app.update();
    app.update();
    assert_eq!(place(&app, second), Some(moved));
    let frame = entity_with::<WidgetFrame>(&mut app, |frame| frame.0 == second)?;
    assert_eq!(
        app.world().get::<ChildOf>(frame).map(ChildOf::parent),
        Some(sidebar.left_widgets)
    );
    Ok(())
}

/// A file of a client that knew one battle window.
#[test]
fn a_dock_file_without_the_added_battle_lists_loads_unchanged() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("old-dock.json");
    std::fs::write(
        &path,
        r#"{"left":true,"extra":false,"floating":["minimap"],"modules":[
            {"module":"module.vip","dock":"right","open":false,"minimised":false,"height":150.0,"floating":false,"placed":false,"locked":false},
            {"module":"module.battle_list","dock":"left","open":true,"minimised":true,"height":120.0,"floating":false,"placed":false,"locked":true},
            {"module":"module.container.0","dock":"left","open":true,"minimised":false,"height":74.0,"floating":false,"placed":true,"locked":false}
        ]}"#,
    )?;
    let loaded = SidebarWidgets::load(&path)?;
    assert!(loaded.left && !loaded.extra);
    assert_eq!(loaded.floating, ["minimap"]);
    let entry = |widget, dock, height| Entry {
        widget,
        dock,
        open: true,
        minimised: false,
        height: Some(height),
        floating: false,
        placed: false,
        locked: false,
    };
    assert_eq!(
        loaded.entries[..3],
        [
            Entry {
                open: false,
                ..entry(Widget::Vip, Dock::Right, 150.)
            },
            Entry {
                minimised: true,
                locked: true,
                ..entry(Widget::BattleList, Dock::Left, 120.)
            },
            Entry {
                placed: true,
                ..entry(Widget::Container(0), Dock::Left, 74.)
            },
        ]
    );
    let defaults = SidebarWidgets::default();
    for list in 1..=3 {
        let widget = Widget::BattleExtra(list);
        assert!(loaded.entry(widget).is_some());
        assert_eq!(loaded.entry(widget), defaults.entry(widget));
    }
    Ok(())
}
