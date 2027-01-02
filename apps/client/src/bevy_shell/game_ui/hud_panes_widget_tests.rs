#[test]
fn one_fixed_right_sidebar_holds_the_panel_then_the_default_widgets() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("default.json");
    let _ = std::fs::remove_file(&path);
    let mut app = playing_app(path.clone())?;
    let sidebar = *app.world().resource::<super::super::Sidebar>();
    let regions = app.world().resource::<super::super::GameRegions>();
    let panel_order = [regions.minimap, regions.vitals, regions.equipment];
    let panel: Vec<Entity> = app
        .world()
        .get::<Children>(
            app.world()
                .get::<ChildOf>(regions.minimap)
                .ok_or("panel")?
                .parent(),
        )
        .ok_or("panel children")?
        .iter()
        .collect();
    assert_eq!(panel[..3], panel_order);
    assert!(
        app.world()
            .get::<super::super::ToolbarRegion>(panel[3])
            .is_some(),
        "the control buttons close the fixed panel"
    );
    for (column, shown) in [(sidebar.left, false), (sidebar.extra, false)] {
        let node = app.world().get::<Node>(column).ok_or("column")?;
        assert_eq!(node.display == Display::Flex, shown);
    }
    let mut columns = app.world_mut().query_filtered::<&Node, With<Column>>();
    for node in columns.iter(app.world()) {
        assert_eq!(
            (node.width, node.min_width, node.max_width, node.height),
            (px(176.), px(176.), px(176.), percent(100.))
        );
    }
    // battleList, container, skills and vip in Tibia order; the VIP panel itself is closed
    // by the default settings until it is opened, and the analytics selector stays closed.
    let widgets = pane(&mut app, sidebar.right_widgets)?;
    assert_eq!(
        widgets,
        [
            (Widget::BattleList, true),
            (Widget::Containers, true),
            (Widget::Skills, true),
            (Widget::Vip, false),
            (Widget::AnalyticsSelector, false),
        ]
    );
    let state = app.world().resource::<SidebarWidgets>();
    assert!(state.entry(Widget::Vip).is_some_and(|entry| entry.open));
    // The control buttons: Store over the grid of the default set, Options, Logout and the
    // button manager on the right; no text toolbar while playing.
    let mut shown: Vec<String> = app
        .world_mut()
        .query::<(
            &crate::bevy_shell::ui::toolbar::grid::ControlButton,
            &art::ArtSlot,
            &Node,
        )>()
        .iter(app.world())
        .filter(|(_, _, node)| node.display == Display::Flex)
        .map(|(_, slot, _)| slot.key.clone())
        .collect();
    shown.sort();
    assert_eq!(
        shown,
        [
            "control-analysers",
            "control-battle",
            "control-bestiary-tracker",
            "control-boss-slots",
            "control-bosstiary",
            "control-bosstiary-tracker",
            "control-compendium",
            "control-cyclopedia",
            "control-daily-rewards",
            "control-forge",
            "control-highscores",
            "control-imbuement-tracker",
            "control-kill-tracker",
            "control-lens-help",
            "control-logout",
            "control-manage-shortcuts",
            "control-options",
            "control-party",
            "control-player-guide",
            "control-prey",
            "control-prey-widget",
            "control-quest-log",
            "control-quest-tracker",
            "control-skills",
            "control-social",
            "control-spellbook",
            "control-store",
            "control-task-board",
            "control-task-tracker",
            "control-unjustified-points",
            "control-vip",
            "control-weapon-proficiency",
            "control-wheel",
        ]
    );

    let titles: Vec<&str> = Widget::ALL
        .iter()
        .filter(|widget| !matches!(widget, Widget::Container(_) | Widget::BattleExtra(_)))
        .map(|widget| widget.title())
        .collect();
    assert_eq!(
        titles,
        [
            "Battle List",
            "Containers",
            "Skills",
            "VIP",
            "Analytics Selector"
        ]
    );
    let _ = std::fs::remove_file(path);
    Ok(())
}

#[test]
fn docked_style_tracks_changes_and_restores_saved_size() -> TestResult {
    use crate::bevy_shell::ui::toolbar::widget_styles::Current;
    let fixture = tempfile::tempdir()?;
    let mut app = playing_app_with(fixture.path().join("live-dock.json"), (1920, 1440), |_| {})?;
    let body = entity_with::<Body>(&mut app, |body| body.0 == Widget::Skills)?;
    for (raw, expected) in [
        (r#"{"Skills":{"height":348}}"#, 329.),
        (r#"{"Skills":{"height":10}}"#, MIN_CONTENT),
        (r#"{"Skills":{"height":4096}}"#, MAX_CONTENT),
        ("{}", 131.),
    ] {
        app.insert_resource(Current::from_json(raw).ok_or("sheet")?);
        for _ in 0..3 {
            app.update();
            assert_eq!(
                app.world().get::<Node>(body).ok_or("body")?.height,
                px(expected)
            );
            assert_eq!(frame_node(&mut app, Widget::Skills)?.height, Val::Auto);
        }
    }
    Ok(())
}

#[test]
fn a_low_window_keeps_the_lower_widgets() -> TestResult {
    use crate::bevy_shell::ui::toolbar::widget_styles::Current;
    let fixture = tempfile::tempdir()?;
    for (index, (size, expected)) in [
        ((1280, 720), 131.),
        ((1920, 1080), 131.),
        ((1920, 1440), 329.),
    ]
    .into_iter()
    .enumerate()
    {
        let path = fixture.path().join(format!("low-{index}.json"));
        let mut app = playing_app_with(path, size, |_| {})?;
        app.insert_resource(Current::from_json(r#"{"Skills":{"height":348}}"#).ok_or("sheet")?);
        app.update();
        let body = entity_with::<Body>(&mut app, |body| body.0 == Widget::Skills)?;
        assert_eq!(
            app.world().get::<Node>(body).ok_or("body")?.height,
            px(expected),
            "{size:?}"
        );
    }
    Ok(())
}

#[test]
fn title_buttons_minimise_to_the_header_and_close_the_widget() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("chrome.json");
    let _ = std::fs::remove_file(&path);
    let mut app = playing_app(path.clone())?;
    let minimise = entity_with::<TitleButton>(&mut app, |button| {
        *button == TitleButton::Minimise(Widget::Skills)
    })?;
    activate(&mut app, minimise);
    assert_eq!(frame_node(&mut app, Widget::Skills)?.height, px(MINIMISED));
    let picture = |app: &App| {
        app.world()
            .get::<crate::bevy_shell::game_ui::art::ArtSlot>(minimise)
            .map(|slot| slot.key.clone())
    };
    assert_eq!(picture(&app).as_deref(), Some("widget-maximise"));
    let body = entity_with::<Body>(&mut app, |body| body.0 == Widget::Skills)?;
    assert_eq!(
        app.world().get::<Node>(body).ok_or("body")?.display,
        Display::None
    );
    activate(&mut app, minimise);
    assert_eq!(frame_node(&mut app, Widget::Skills)?.height, Val::Auto);
    assert_eq!(picture(&app).as_deref(), Some("widget-minimise"));
    assert_eq!(
        app.world().get::<Node>(body).ok_or("body")?.height,
        px(131.)
    );
    let close = entity_with::<TitleButton>(&mut app, |button| {
        *button == TitleButton::Close(Widget::Skills)
    })?;
    activate(&mut app, close);
    assert_eq!(frame_node(&mut app, Widget::Skills)?.display, Display::None);
    assert!(
        app.world_mut()
            .resource_mut::<SidebarWidgets>()
            .toggle(Widget::Skills)
    );
    app.update();
    assert_eq!(frame_node(&mut app, Widget::Skills)?.display, Display::Flex);
    // Closing the battle list goes through the saved panel setting.
    let close = entity_with::<TitleButton>(&mut app, |button| {
        *button == TitleButton::Close(Widget::BattleList)
    })?;
    activate(&mut app, close);
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .settings
            .preferences
            .panel_visible("battle")
    );
    assert_eq!(
        frame_node(&mut app, Widget::BattleList)?.display,
        Display::None
    );
    let _ = std::fs::remove_file(path);
    Ok(())
}

/// The window clears to black, so what stands beside and above the map has a ground of its own.
#[test]
fn nothing_beside_the_map_stays_black() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let mut app = playing_app(fixture.path().join("ground.json"))?;
    app.update();
    let arrow = entity_with::<SidebarArrow>(&mut app, |_| true)?;
    let strip = app.world().get::<ChildOf>(arrow).ok_or("strip")?.parent();
    let bar = app.world().resource::<super::super::StatusBar>().0;
    for part in [strip, bar] {
        let ground = app.world().get::<BackgroundColor>(part).ok_or("ground")?.0;
        assert_eq!(ground.alpha(), 1.);
        assert_ne!(ground, Color::BLACK);
    }
    Ok(())
}

#[test]
fn sidebar_arrows_add_a_sidebar_and_removing_it_returns_its_widgets() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("arrows.json");
    let _ = std::fs::remove_file(&path);
    let mut app = playing_app(path.clone())?;
    let sidebar = *app.world().resource::<super::super::Sidebar>();
    let add_left = entity_with::<SidebarArrow>(&mut app, |arrow| {
        *arrow
            == SidebarArrow {
                side: Side::Left,
                add: true,
            }
    })?;
    let dead = |app: &App, arrow: Entity| {
        app.world()
            .get::<bevy::ui::InteractionDisabled>(arrow)
            .is_some()
    };
    app.update();
    assert!(!dead(&app, add_left));
    activate(&mut app, add_left);
    app.update();
    assert!(!dead(&app, add_left), "the second left sidebar is missing");
    activate(&mut app, add_left);
    app.update();
    assert!(dead(&app, add_left), "a third left sidebar is offered");
    let shown = |app: &App, column: Entity| {
        app.world()
            .get::<Node>(column)
            .is_some_and(|node| node.display == Display::Flex)
    };
    assert!(shown(&app, sidebar.left_inner));
    app.world_mut()
        .resource_mut::<SidebarWidgets>()
        .place(Widget::Vip, Dock::LeftInner, None);
    app.update();
    app.update();
    assert_eq!(
        pane(&mut app, sidebar.left_inner_widgets)?
            .into_iter()
            .map(|(widget, _)| widget)
            .collect::<Vec<_>>(),
        [Widget::Vip]
    );
    assert_eq!(
        app.world().get::<Node>(sidebar.left).ok_or("left")?.display,
        Display::Flex
    );
    app.world_mut()
        .resource_mut::<SidebarWidgets>()
        .place(Widget::Skills, Dock::Left, None);
    app.update();
    app.update();
    assert_eq!(
        pane(&mut app, sidebar.left_widgets)?,
        [(Widget::Skills, true)]
    );
    let remove_left = entity_with::<SidebarArrow>(&mut app, |arrow| {
        *arrow
            == SidebarArrow {
                side: Side::Left,
                add: false,
            }
    })?;
    assert!(!dead(&app, remove_left));
    activate(&mut app, remove_left);
    app.update();
    assert!(!shown(&app, sidebar.left_inner) && shown(&app, sidebar.left));
    assert_eq!(pane(&mut app, sidebar.left_inner_widgets)?, []);
    assert!(!dead(&app, remove_left));
    activate(&mut app, remove_left);
    app.update();
    assert!(dead(&app, remove_left), "no left sidebar is left to remove");
    assert_eq!(
        app.world().get::<Node>(sidebar.left).ok_or("left")?.display,
        Display::None
    );
    assert_eq!(pane(&mut app, sidebar.left_widgets)?, []);
    assert_eq!(
        pane(&mut app, sidebar.right_widgets)?
            .into_iter()
            .map(|(widget, _)| widget)
            .collect::<Vec<_>>(),
        [
            Widget::BattleList,
            Widget::Containers,
            Widget::AnalyticsSelector,
            Widget::Vip,
            Widget::Skills,
        ]
    );
    let _ = std::fs::remove_file(path);
    Ok(())
}

#[test]
fn widgets_reorder_before_another_widget_or_at_the_end_of_a_dock() {
    let mut state = SidebarWidgets::default();
    state.place(Widget::Vip, Dock::Right, Some(Widget::BattleList));
    state.place(Widget::BattleList, Dock::Extra, None);
    state.place(Widget::Skills, Dock::Extra, Some(Widget::BattleList));
    let order: Vec<_> = state
        .entries
        .iter()
        .filter(|entry| !matches!(entry.widget, Widget::Container(_) | Widget::BattleExtra(_)))
        .map(|entry| (entry.widget, entry.dock))
        .collect();
    assert_eq!(
        order,
        [
            (Widget::Vip, Dock::Right),
            (Widget::Containers, Dock::Right),
            (Widget::AnalyticsSelector, Dock::Right),
            (Widget::Skills, Dock::Extra),
            (Widget::BattleList, Dock::Extra),
        ]
    );
    state.set_open(Widget::Vip, false);
    assert!(!state.entry(Widget::Vip).is_some_and(|entry| entry.open));
    assert!(state.toggle(Widget::Vip));
}

#[test]
fn the_bottom_edge_resizes_the_content_within_bounds() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("resize.json");
    let _ = std::fs::remove_file(&path);
    let mut app = playing_app(path.clone())?;
    let body = entity_with::<Body>(&mut app, |body| body.0 == Widget::BattleList)?;
    app.world_mut().entity_mut(body).insert(ComputedNode {
        size: Vec2::new(160., 150.),
        inverse_scale_factor: 0.5,
        ..default()
    });
    let handle = entity_with::<Resize>(&mut app, |handle| handle.widget == Widget::BattleList)?;
    let pointer = pointer(&mut app)?;
    let hit = bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0., None, None);
    app.world_mut().trigger(PointerDragStart {
        entity: handle,
        pointer: pointer.clone(),
        button: PointerButton::Primary,
        hit: hit.clone(),
    });
    // Another button that is pressed and let go meanwhile leaves the resize alone.
    app.world_mut().trigger(PointerDrag {
        entity: handle,
        pointer: pointer.clone(),
        button: PointerButton::Secondary,
        distance: Vec2::new(0., 200.),
        delta: Vec2::ZERO,
    });
    app.world_mut().trigger(PointerDragEnd {
        entity: handle,
        pointer: pointer.clone(),
        button: PointerButton::Secondary,
        distance: Vec2::new(0., 200.),
    });
    for (distance, height) in [(25., 100.), (-1000., 80.), (1000., 600.)] {
        app.world_mut().trigger(PointerDrag {
            entity: handle,
            pointer: pointer.clone(),
            button: PointerButton::Primary,
            distance: Vec2::new(0., distance),
            delta: Vec2::ZERO,
        });
        app.update();
        assert_eq!(
            app.world().get::<Node>(body).ok_or("body")?.height,
            px(height)
        );
    }
    let _ = std::fs::remove_file(path);
    Ok(())
}

#[test]
fn control_buttons_toggle_the_sidebar_widgets() -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::grid::ControlButton};
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("controls.json");
    let _ = std::fs::remove_file(&path);
    let mut app = playing_app(path.clone())?;
    let skills = entity_with::<ControlButton>(&mut app, |button| {
        matches!(button, ControlButton::Grid(Control::Skills))
    })?;
    activate(&mut app, skills);
    assert_eq!(frame_node(&mut app, Widget::Skills)?.display, Display::None);
    activate(&mut app, skills);
    assert_eq!(frame_node(&mut app, Widget::Skills)?.display, Display::Flex);
    let analytics = entity_with::<ControlButton>(&mut app, |button| {
        matches!(button, ControlButton::Grid(Control::Analysers))
    })?;
    activate(&mut app, analytics);
    assert_eq!(
        frame_node(&mut app, Widget::AnalyticsSelector)?.display,
        Display::Flex
    );
    let battle = entity_with::<ControlButton>(&mut app, |button| {
        matches!(button, ControlButton::Grid(Control::Panel("battle")))
    })?;
    activate(&mut app, battle);
    assert_eq!(
        frame_node(&mut app, Widget::BattleList)?.display,
        Display::None
    );
    let _ = std::fs::remove_file(path);
    Ok(())
}
#[test]
fn tibia_control_buttons_open_their_oteryn_windows() -> TestResult {
    use crate::bevy_shell::ui::toolbar::grid::{ControlButton, Extra};
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("extra-controls.json");
    let _ = std::fs::remove_file(&path);
    let mut app = playing_app(path.clone())?;
    // Also exercise the optional control that is outside the starter grid.
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let mut prefs = owner.settings.preferences.clone();
        let mut order: Vec<_> = crate::bevy_shell::ui::toolbar::grid::DEFAULT
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        order.push("tibia.friends".to_owned());
        prefs.toolbar_order = Some(order);
        owner.settings.apply(prefs);
    }
    app.update();
    let press = |app: &mut App, extra: Extra| -> TestResult {
        let entity = entity_with::<ControlButton>(
            app,
            |button| matches!(button, ControlButton::Extra(found) if *found == extra),
        )?;
        assert!(
            !app.world()
                .entity(entity)
                .contains::<bevy::ui::InteractionDisabled>()
        );
        activate(app, entity);
        Ok(())
    };
    fn link<T>(
        app: &App,
        read: impl Fn(&crate::play::PlayLink) -> T,
    ) -> Result<T, Box<dyn std::error::Error>> {
        let owner = app.world().non_send::<HostOwner>();
        Ok(read(&owner.play.as_ref().ok_or("play")?.link))
    }
    app.init_resource::<crate::bevy_shell::game_ui::PreyTracker>();
    press(&mut app, Extra::LensHelp)?;
    assert!(link(&app, |link| link.lens_active())?);
    link(&app, |link| link.lens_toggle())?;
    for open in [true, false] {
        press(&mut app, Extra::PreyWidget)?;
        assert_eq!(
            app.world()
                .resource::<crate::bevy_shell::game_ui::PreyTracker>()
                .visible,
            open.then_some(app.world().non_send::<HostOwner>().generation())
        );
        assert!(!link(&app, |link| link.prey_panel().open)?);
        press(&mut app, Extra::QuestTracker)?;
        assert_eq!(link(&app, |link| link.quest_tracker_visible())?, open);
        press(&mut app, Extra::ImbuementTracker)?;
        assert_eq!(link(&app, |link| link.imbue_panel().tracker_open)?, open);
        let store = entity_with::<ControlButton>(&mut app, |b| matches!(b, ControlButton::Store))?;
        activate(&mut app, store);
        assert_eq!(link(&app, |link| link.store_panel().open)?, open);
    }
    press(&mut app, Extra::PlayerGuide)?;
    assert!(link(&app, |link| link.notices_panel().open)?);
    press(&mut app, Extra::Friends)?;
    assert!(link(&app, |link| link.vip_panel().account_open)?);
    press(&mut app, Extra::BossSlots)?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .settings
            .preferences
            .panel_visible("bosstiary")
    );
    let _ = std::fs::remove_file(path);
    Ok(())
}

#[test]
fn dragging_a_module_title_drops_it_into_the_other_column() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("drag-column.json");
    let mut app = playing_app(path.clone())?;
    app.world_mut()
        .resource_mut::<SidebarWidgets>()
        .set_sidebar(Side::Left, true);
    app.update();
    let sidebar = *app.world().resource::<super::super::Sidebar>();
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
    let bar = entity_with::<TitleBar>(&mut app, |bar| bar.widget == Widget::Skills)?;
    let pointer = pointer(&mut app)?;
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
    let state = app.world().resource::<SidebarWidgets>();
    assert_eq!(
        state.entry(Widget::Skills).map(|entry| entry.dock),
        Some(Dock::Left)
    );
    assert!(pane(&mut app, sidebar.left_widgets)?.contains(&(Widget::Skills, true)));
    assert!(
        !pane(&mut app, sidebar.right_widgets)?
            .iter()
            .any(|(widget, _)| *widget == Widget::Skills)
    );
    Ok(())
}

#[test]
fn sidebar_scrollbars_address_their_own_widget_body() -> TestResult {
    use bevy::ui_widgets::{ControlOrientation, Scrollbar, ScrollbarThumb};
    let temp = tempfile::tempdir()?;
    let mut app = playing_app(temp.path().join("scrollbars.json"))?;
    let mut tracks = app.world_mut().query::<(&Scrollbar, &Children, &Handle)>();
    let mut found = Vec::new();
    for (bar, children, handle) in tracks.iter(app.world()) {
        let world = app.world();
        let body = if let Some(list) = handle.0.battle() {
            let page = world.get::<BattlePage>(bar.target).ok_or("battle page")?;
            assert_eq!(page.list, list);
            if list == 0 {
                let rows = world.resource::<super::super::GameRegions>().battle;
                assert_eq!(page.rows, rows);
            }
            assert_eq!(
                world
                    .get::<ChildOf>(page.rows)
                    .ok_or("battle list")?
                    .parent(),
                bar.target
            );
            world
                .get::<ChildOf>(bar.target)
                .ok_or("battle body")?
                .parent()
        } else {
            bar.target
        };
        let widget = world.get::<Body>(body).ok_or("missing scroll body")?.0;
        assert_eq!(widget, handle.0);
        assert_eq!(bar.orientation, ControlOrientation::Vertical);
        assert_eq!(bar.min_thumb_length, 12.);
        assert_eq!(
            children
                .iter()
                .filter(|id| app.world().get::<ScrollbarThumb>(*id).is_some())
                .count(),
            1
        );
        let mut steps = app
            .world()
            .entity(body)
            .get::<ChildOf>()
            .and_then(|parent| app.world().get::<Children>(parent.parent()))
            .ok_or("missing scrollbar parent")?
            .iter()
            .filter_map(|id| app.world().get::<super::scroll::Step>(id))
            .filter(|s| s.target == bar.target)
            .map(|s| s.direction)
            .collect::<Vec<_>>();
        steps.sort();
        assert_eq!(steps, [-1, 1]);
        found.push(widget);
    }
    for w in [Widget::BattleList, Widget::Vip, Widget::Skills] {
        assert!(found.contains(&w));
    }
    Ok(())
}

#[test]
fn battle_filter_host_is_outside_the_creature_scroll_area() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let mut app = playing_app(fixture.path().join("pinned.json"))?;
    let battle = app.world().resource::<super::super::GameRegions>().battle;
    let host = entity_with::<BattleFilterHost>(&mut app, |host| host.0 == 0)?;
    let world = app.world();
    let rows = world.get::<ChildOf>(battle).ok_or("row parent")?.parent();
    assert!(world.get::<bevy::ui_widgets::ScrollArea>(rows).is_some());
    let body = world.get::<ChildOf>(host).ok_or("filter parent")?.parent();
    assert!(world.get::<bevy::ui_widgets::ScrollArea>(body).is_none());
    assert_eq!(
        world.get::<ChildOf>(rows).ok_or("scroll parent")?.parent(),
        body
    );
    let rail = entity_with::<bevy::ui_widgets::Scrollbar>(&mut app, |bar| bar.target == rows)?;
    let parent = app.world().get::<ChildOf>(body).ok_or("window")?.parent();
    for collapsed in [true, false] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .battle_lists
            .first_mut()
            .ok_or("default list")?
            .filters_collapsed = collapsed;
        app.update();
        let world = app.world();
        assert_eq!(world.get::<ChildOf>(rail).ok_or("rail")?.parent(), parent);
        assert_eq!(
            world
                .get::<bevy::ui_widgets::Scrollbar>(rail)
                .ok_or("scroll")?
                .target,
            rows
        );
        let node = world.get::<Node>(rail).ok_or("track")?;
        assert_eq!(
            (node.top, node.right, node.bottom),
            (px(28.), px(3.), px(15.))
        );
    }
    Ok(())
}

/// Measured in the original at one pixel per pixel: two rows of frame edge, twelve rows of
/// buttons that touch each other, the dividing line below them.
#[test]
fn a_widget_title_lies_where_the_original_draws_it() -> TestResult {
    let mut app = laid_out_app(1920, 1080)?;
    let bar = entity_with::<TitleBar>(&mut app, |bar| bar.widget == Widget::BattleList)?;
    let area = rect(&app, bar)?;
    assert_eq!(area.height(), 15.);
    let mut found = Vec::new();
    for (entity, slot) in app
        .world_mut()
        .query::<(Entity, &art::ArtSlot)>()
        .iter(app.world())
    {
        if app.world().get::<ChildOf>(entity).map(ChildOf::parent) == Some(bar) {
            found.push((slot.key.clone(), entity));
        }
    }
    let mut left = Vec::new();
    for (key, entity) in found {
        let icon = rect(&app, entity)?;
        assert_eq!(
            (icon.min.y - area.min.y, icon.max.y - area.min.y),
            (2., 14.),
            "{key}"
        );
        left.push((area.max.x - icon.min.x, key));
    }
    left.sort_by(|a, b| b.0.total_cmp(&a.0));
    let left: Vec<_> = left.iter().map(|(x, key)| (*x, key.as_str())).collect();
    assert_eq!(
        left[1..],
        [
            (64., "widget-float"),
            (52., "battle-sort"),
            (40., "battle-fold"),
            (24., "widget-minimise"),
            (12., "widget-close"),
        ]
    );
    Ok(())
}
