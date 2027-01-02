use super::super::{GameModal, GameRegions, GameRoot, setup, source};
use super::*;
use crate::bevy_shell::ui::Skins;
use bevy::picking::{backend::HitData, pointer::Location};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn app() -> App {
    app_with(LayoutStore::default())
}
fn app_with(store: LayoutStore) -> App {
    let mut app = App::new();
    app.insert_resource(store);
    app.insert_resource(UiScale(2.));
    app.insert_resource(Skins {
        buttons: oteryn_client_ui_bevy::ButtonImages {
            up: default(),
            down: default(),
        },
        checked: default(),
        unchecked: default(),
        frame: default(),
        inset: default(),
        font: default(),
    });
    install(&mut app);
    app.add_systems(Startup, setup);
    app.world_mut().spawn((
        Window {
            focused: true,
            ..default()
        },
        PrimaryWindow,
    ));
    app.update();
    let mut roots = app
        .world_mut()
        .query_filtered::<&mut Node, With<GameRoot>>();
    for mut root in roots.iter_mut(app.world_mut()) {
        root.display = Display::Flex;
    }
    app
}
fn handles(app: &mut App) -> Vec<(Entity, Splitter)> {
    let mut query = app.world_mut().query::<(Entity, &Splitter)>();
    query
        .iter(app.world())
        .map(|(entity, splitter)| (entity, *splitter))
        .collect()
}
fn pointer(app: &mut App) -> Result<Pointer, Box<dyn std::error::Error>> {
    let mut windows = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>();
    let window = windows.single(app.world())?;
    Ok(Pointer::new(
        PointerId::Mouse,
        Location {
            target: WindowRef::Entity(window)
                .normalize(None)
                .map(NormalizedRenderTarget::Window)
                .ok_or("window")?,
            position: Vec2::new(500., 400.),
        },
    ))
}
fn start_drag(app: &mut App, entity: Entity, button: PointerButton) -> TestResult {
    let pointer = pointer(app)?;
    app.world_mut().trigger(PointerDragStart {
        entity,
        pointer,
        button,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
    });
    Ok(())
}
fn move_drag(app: &mut App, entity: Entity, distance: Vec2) -> TestResult {
    let pointer = pointer(app)?;
    app.world_mut().trigger(PointerDrag {
        entity,
        pointer,
        button: PointerButton::Primary,
        distance,
        delta: distance,
    });
    Ok(())
}
fn size(app: &App, splitter: Splitter) -> Result<Val, Box<dyn std::error::Error>> {
    let node = app.world().get::<Node>(splitter.target).ok_or("region")?;
    Ok(node.height)
}
fn geometry(app: &mut App, splitter: Splitter) {
    app.world_mut()
        .entity_mut(splitter.target)
        .insert(ComputedNode {
            size: Vec2::new(352., 300.),
            inverse_scale_factor: 0.5,
            ..default()
        });
}

#[test]
fn chat_float_toggle_stacks_with_its_window() -> TestResult {
    let mut app = app();
    let toggle = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find(|(_, name)| name.as_str() == "Chat float")
        .ok_or("chat toggle")?
        .0;
    assert!(app.world().get::<GlobalZIndex>(toggle).is_none());
    assert_eq!(app.world().get::<ZIndex>(toggle), Some(&ZIndex(1)));
    use super::super::{hud_panes, pointer_layout};
    app.insert_non_send(crate::bevy_shell::owner::HostOwner::new(None)?);
    pointer_layout::install(&mut app, UVec2::new(1280, 720));
    app.world_mut().resource_mut::<UiScale>().0 = 1.;
    hud_panes::install(&mut app);
    app.world_mut()
        .resource_mut::<hud_panes::SidebarWidgets>()
        .toggle_region("chat");
    for _ in 0..4 {
        app.update();
    }
    let chat = app.world().resource::<GameRegions>().chat;
    let parent = app.world().get::<ChildOf>(chat).ok_or("parent")?.parent();
    assert_eq!(
        app.world().get::<hud_panes::float::FloatRoot>(parent),
        Some(&hud_panes::float::FloatRoot("chat"))
    );
    app.world_mut().entity_mut(parent).insert(GlobalZIndex(100));
    app.update();
    let point = pointer_layout::center(&app, toggle)?;
    pointer_layout::hit(&mut app, point, toggle)?;
    Ok(())
}

#[test]
fn console_drag_resizes_the_console_and_nothing_resizes_the_sidebar() -> TestResult {
    let mut app = app();
    let handles = handles(&mut app);
    let chat = app.world().resource::<GameRegions>().chat;
    assert_eq!(
        handles
            .iter()
            .map(|(_, splitter)| (splitter.id, splitter.target))
            .collect::<Vec<_>>(),
        [("console", chat)]
    );
    for (entity, splitter) in handles {
        geometry(&mut app, splitter);
        start_drag(&mut app, entity, PointerButton::Primary)?;
        move_drag(&mut app, entity, Vec2::splat(-120.))?;
        assert_eq!(size(&app, splitter)?, px(210.));
        // Distance is cumulative from drag start, rather than added to each prior frame.
        move_drag(&mut app, entity, Vec2::splat(-140.))?;
        assert_eq!(size(&app, splitter)?, px(220.));
        move_drag(&mut app, entity, Vec2::splat(10000.))?;
        assert_eq!(size(&app, splitter)?, px(90.));
        move_drag(&mut app, entity, Vec2::splat(-10000.))?;
        assert_eq!(size(&app, splitter)?, px(600.));
        let node = app.world().get::<Node>(splitter.target).ok_or("region")?;
        assert_eq!(node.max_height, percent(50.));
    }
    Ok(())
}

#[test]
fn splitter_rejects_secondary_and_stops_after_cancel_focus_loss_or_modal() -> TestResult {
    let mut app = app();
    let (entity, splitter) = handles(&mut app).into_iter().next().ok_or("splitter")?;
    geometry(&mut app, splitter);
    let initial = size(&app, splitter)?;
    start_drag(&mut app, entity, PointerButton::Secondary)?;
    move_drag(&mut app, entity, Vec2::splat(-100.))?;
    assert_eq!(size(&app, splitter)?, initial);
    start_drag(&mut app, entity, PointerButton::Primary)?;
    let pointer = pointer(&mut app)?;
    let world = app.world().resource::<GameRegions>().world;
    app.world_mut().trigger(PointerCancel {
        entity: world,
        pointer,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
    });
    move_drag(&mut app, entity, Vec2::splat(-100.))?;
    assert_eq!(size(&app, splitter)?, initial);
    start_drag(&mut app, entity, PointerButton::Primary)?;
    let mut windows = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>();
    let window = windows.single(app.world())?;
    app.world_mut().write_message(WindowFocused {
        window,
        focused: false,
    });
    app.update();
    move_drag(&mut app, entity, Vec2::splat(-100.))?;
    assert_eq!(size(&app, splitter)?, initial);
    start_drag(&mut app, entity, PointerButton::Primary)?;
    app.world_mut()
        .spawn((GameModal, Node::default(), GlobalZIndex(100)));
    move_drag(&mut app, entity, Vec2::splat(-100.))?;
    assert_eq!(size(&app, splitter)?, initial);
    Ok(())
}

#[test]
fn splitter_cancels_when_ui_scale_changes_and_ends_on_release() -> TestResult {
    let mut app = app();
    let (entity, splitter) = handles(&mut app).into_iter().next().ok_or("splitter")?;
    geometry(&mut app, splitter);
    let initial = size(&app, splitter)?;
    start_drag(&mut app, entity, PointerButton::Primary)?;
    app.world_mut().resource_mut::<UiScale>().0 = 1.;
    move_drag(&mut app, entity, Vec2::splat(-100.))?;
    assert_eq!(size(&app, splitter)?, initial);
    start_drag(&mut app, entity, PointerButton::Primary)?;
    let pointer = pointer(&mut app)?;
    app.world_mut().trigger(PointerDragEnd {
        entity,
        pointer,
        button: PointerButton::Primary,
        distance: Vec2::ZERO,
    });
    move_drag(&mut app, entity, Vec2::splat(-100.))?;
    assert_eq!(size(&app, splitter)?, initial);
    Ok(())
}

#[test]
fn game_shell_exposes_only_the_console_handle_and_the_widget_resize_edges()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.insert_resource(Skins {
        buttons: source::ButtonImages {
            up: default(),
            down: default(),
        },
        checked: default(),
        unchecked: default(),
        frame: default(),
        inset: default(),
        font: default(),
    });
    app.add_systems(Startup, setup);
    app.update();
    let mut handles = app.world_mut().query::<&Name>();
    let mut names: Vec<_> = handles
        .iter(app.world())
        .filter(|name| name.as_str().starts_with("Resize "))
        .map(|name| name.as_str().to_owned())
        .collect();
    names.sort();
    // Every window of the sidebar, a carried container included, has one edge.
    let mut expected = vec!["Resize console"];
    expected.extend(["Resize widget"; crate::bevy_shell::game_ui::hud_panes::Widget::ALL.len()]);
    assert_eq!(names, expected);
    // The pointer tells that they can be dragged.
    use crate::bevy_shell::ui::window_layout::ResizeCursor;
    use bevy::{picking::hover::Hovered, window::SystemCursorIcon};
    let mut edges = app
        .world_mut()
        .query_filtered::<(&Name, Option<&ResizeCursor>), With<Hovered>>();
    let shown = edges
        .iter(app.world())
        .filter(|(name, _)| name.as_str().starts_with("Resize "))
        .filter(|(_, cursor)| *cursor == Some(&ResizeCursor(SystemCursorIcon::NsResize)))
        .count();
    assert_eq!(shown, expected.len());
    Ok(())
}

#[test]
fn window_geometry_survives_restart_and_rejects_bad_bounds() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("cg-gamewin-layout.json");
    let mut layout = WindowLayout::load(&path)?;
    layout.record("Spell catalogue", [40, 80, 680, 760])?;
    assert!(layout.record("bad", [0, 0, 0, 760]).is_err());
    layout.save(&path)?;
    let restored = WindowLayout::load(&path)?;
    assert_eq!(restored.bounds("Spell catalogue"), Some([40, 80, 680, 760]));
    assert_eq!(restored.bounds("bad"), None);
    std::fs::remove_file(path)?;
    Ok(())
}

fn settle_geometry(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while app.world().resource::<LayoutStore>().writing.is_some() {
        assert!(std::time::Instant::now() < deadline);
        app.update();
        std::thread::yield_now();
    }
}

/// The interface is drawn over the world camera, so a filled node here would hide the map.
#[test]
fn no_background_covers_the_map() -> TestResult {
    let app = app();
    let world = app.world();
    let mut node = Some(world.resource::<GameRegions>().world);
    while let Some(entity) = node {
        let background = world.get::<BackgroundColor>(entity).ok_or("background")?;
        assert!(
            background.0.is_fully_transparent(),
            "{entity} hides the map"
        );
        node = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    Ok(())
}

#[test]
fn resized_regions_and_main_window_geometry_survive_a_restart() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("o033-bevy-layout.json");
    let mut app = app_with(LayoutStore::load(Some(path.clone())));
    for (entity, splitter) in handles(&mut app) {
        geometry(&mut app, splitter);
        start_drag(&mut app, entity, PointerButton::Primary)?;
        move_drag(&mut app, entity, Vec2::splat(-120.))?;
        app.update();
        let dragged = [0, 0, 1, 210];
        assert_ne!(
            LayoutStore::load(Some(path.clone()))
                .layout
                .bounds(splitter.id),
            Some(dragged),
            "a drag in progress is not written before it ends"
        );
        let pointer = pointer(&mut app)?;
        app.world_mut().trigger(PointerDragEnd {
            entity,
            pointer,
            button: PointerButton::Primary,
            distance: Vec2::ZERO,
        });
    }
    let mut windows = app
        .world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>();
    let mut window = windows.single_mut(app.world_mut())?;
    window.position = WindowPosition::At(IVec2::new(40, 80));
    window.resolution = (1280, 900).into();
    app.update();
    settle_geometry(&mut app);
    let mut restarted = app_with(LayoutStore::load(Some(path.clone())));
    let mut sizes = handles(&mut restarted)
        .into_iter()
        .map(|(_, splitter)| Ok((splitter.id, size(&restarted, splitter)?)))
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    sizes.sort_by_key(|(id, _)| *id);
    assert_eq!(sizes, vec![("console", px(210.))]);
    assert_eq!(
        LayoutStore::load(Some(path.clone())).window(),
        Some([40, 80, 1280, 900])
    );
    for (width, height) in [(5120, 2880), (4096, 2880), (1280, 900)] {
        let mut window = windows.single_mut(app.world_mut())?;
        window.resolution = (width, height).into();
        app.update();
        settle_geometry(&mut app);
        assert_eq!(
            LayoutStore::load(Some(path.clone())).window(),
            Some([40, 80, width as i32, height as i32])
        );
    }
    let mut window = windows.single_mut(app.world_mut())?;
    window.resolution.set_scale_factor(2.);
    window.resolution.set_physical_resolution(2400, 1400);
    app.update();
    settle_geometry(&mut app);
    let mut restart = App::new();
    restart.add_plugins(LayoutStore::load(Some(path.clone())).primary_window_plugin());
    let mut owner = crate::bevy_shell::owner::HostOwner::new(None)?;
    owner.settings.preferences.graphics.monitor = 1;
    restart
        .insert_non_send(owner)
        .init_resource::<UiScale>()
        .add_systems(Update, crate::bevy_shell::project_window);
    restart.update();
    let mut primary = restart
        .world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>();
    let mut restored = primary.single_mut(restart.world_mut())?;
    assert_eq!(restored.position, WindowPosition::At(IVec2::new(40, 80)));
    // Windowed creation requests this logical size from winit, which scales it
    // to the monitor before reporting the physical resolution to Bevy.
    restored
        .resolution
        .set_scale_factor_and_apply_to_physical_size(2.);
    assert_eq!(restored.physical_size(), UVec2::new(2400, 1400));
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn failed_layout_save_retries_after_directory_recovers() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let dir = fixture.path().join("layout-retry");
    std::fs::write(&dir, [])?;

    let path = dir.join("layout.json");
    let mut app = app_with(LayoutStore::load(Some(path.clone())));
    settle_geometry(&mut app);
    std::fs::remove_file(&dir)?;
    app.update();
    settle_geometry(&mut app);
    assert!(!path.exists(), "retry must back off");
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(std::time::Duration::from_secs(1));
    app.update();
    settle_geometry(&mut app);
    assert!(WindowLayout::load(&path)?.bounds("console").is_some());
    Ok(())
}

#[test]
fn unchanged_rejected_geometry_is_not_recorded_again() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("layout-rejected.json");
    let mut app = app_with(LayoutStore::load(Some(path.clone())));
    let mut windows = app
        .world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>();
    windows.single_mut(app.world_mut())?.position = WindowPosition::At(IVec2::new(40000, 80));
    app.update();
    app.update();
    settle_geometry(&mut app);
    assert_eq!(app.world().resource::<LayoutStore>().rejection_count, 1);
    windows.single_mut(app.world_mut())?.position = WindowPosition::At(IVec2::new(40001, 80));
    app.update();
    settle_geometry(&mut app);
    assert_eq!(app.world().resource::<LayoutStore>().rejection_count, 2);
    // The console region is saved in the background; only the rejected window geometry
    // must stay out of the file.
    let saved = WindowLayout::load(&path)?;
    assert!(saved.bounds("console").is_some());
    assert_eq!(LayoutStore::load(Some(path)).window(), None);
    Ok(())
}

#[test]
fn legacy_logical_bounds_migrate_on_the_actual_display() -> TestResult {
    let path = std::env::temp_dir().join(format!("legacy-window-{}.json", std::process::id()));
    let mut layout = WindowLayout::default();
    layout.record("window", [40, 80, 1200, 700])?;
    layout.save(&path)?;
    let mut app = App::new();
    let store = LayoutStore::load(Some(path.clone()));
    app.add_plugins(store.primary_window_plugin())
        .insert_resource(store);
    app.init_resource::<Time<Real>>()
        .add_systems(Update, remember);
    let mut q = app
        .world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>();
    let mut window = q.single_mut(app.world_mut())?;
    window
        .resolution
        .set_scale_factor_and_apply_to_physical_size(2.);
    app.update();
    assert_eq!(
        q.single(app.world())?.physical_size(),
        UVec2::new(2400, 1400)
    );
    assert_eq!(
        LayoutStore::load(Some(path.clone())).window(),
        Some([40, 80, 1200, 700])
    );
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn unversioned_logical_bounds_keep_their_size_at_double_dpi() -> TestResult {
    let path = std::env::temp_dir().join(format!("logical-window-{}.json", std::process::id()));
    let mut layout = WindowLayout::default();
    layout.record("window", [40, 80, 2400, 1400])?;
    layout.save(&path)?;
    let mut app = App::new();
    let store = LayoutStore::load(Some(path.clone()));
    app.add_plugins(store.primary_window_plugin())
        .insert_resource(store);
    app.init_resource::<Time<Real>>()
        .add_systems(Update, remember);
    let mut windows = app
        .world_mut()
        .query_filtered::<&mut Window, With<PrimaryWindow>>();
    windows
        .single_mut(app.world_mut())?
        .resolution
        .set_scale_factor_and_apply_to_physical_size(2.);
    app.update();
    assert_eq!(
        windows.single(app.world())?.physical_size(),
        UVec2::new(4800, 2800)
    );
    assert_eq!(
        LayoutStore::load(Some(path.clone())).window(),
        Some([40, 80, 2400, 1400])
    );
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn c2d_held_geometry_lock_allows_frames_while_save_waits() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("window.json");
    let held = crate::atomic_file::lock(&path)?;
    let mut app = app_with(LayoutStore::load(Some(path.clone())));
    app.update();
    assert!(!path.exists());
    drop(held);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !path.exists() {
        assert!(std::time::Instant::now() < deadline);
        app.update();
        std::thread::yield_now();
    }
    assert!(WindowLayout::load(&path)?.bounds("console").is_some());
    Ok(())
}

#[test]
fn concurrent_height_edit_preserves_large_width() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = Some(dir.path().join("layout.json"));
    let mut initial = LayoutStore::load(path.clone());
    initial.remember_bounds(WINDOW, [0, 0, 1200, 720]);
    drop(initial);
    let mut wide = LayoutStore::load(path.clone());
    let mut tall = LayoutStore::load(path.clone());
    wide.remember_bounds(WINDOW, [0, 0, 5000, 720]);
    drop(wide);
    tall.remember_bounds(WINDOW, [0, 0, 1200, 900]);
    drop(tall);
    assert_eq!(LayoutStore::load(path).window(), Some([0, 0, 5000, 900]));
    Ok(())
}

#[test]
fn saved_maximized_state_is_requested_on_window_creation() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("layout.json");
    let mut store = LayoutStore::load(Some(path.clone()));
    store.remember_bounds("window.maximized", [1, 0, 1, 1]);
    drop(store);
    let mut window = LayoutStore::load(Some(path))
        .primary_window_plugin()
        .primary_window
        .ok_or("primary window")?;
    assert_eq!(window.internal.take_maximize_request(), Some(true));
    Ok(())
}

#[test]
fn upper_pane_height_resizes_only_the_upper_game_region() -> TestResult {
    let mut app = app();
    let bar = app.world().resource::<super::super::StatusBar>().0;
    let mut owner = crate::bevy_shell::owner::HostOwner::new(None)?;
    let mut saved = serde_json::to_value(owner.settings.preferences.game_window)?;
    saved["upper_pane_height"] = 86.into();
    owner.settings.preferences.game_window = serde_json::from_value(saved)?;
    app.insert_non_send(owner);
    app.update();
    assert_eq!(
        app.world().get::<Node>(bar).ok_or("upper pane")?.height,
        px(86.)
    );
    Ok(())
}

#[test]
fn hiding_status_bars_collapses_the_region_shared_by_vitals_and_weapon_progress() -> TestResult {
    let mut app = app();
    let bar = app.world().resource::<super::super::StatusBar>().0;
    app.insert_non_send(crate::bevy_shell::owner::HostOwner::new(None)?);
    for (visible, display) in [(false, Display::None), (true, Display::Flex)] {
        let mut owner = app
            .world_mut()
            .non_send_mut::<crate::bevy_shell::owner::HostOwner>();
        owner.settings.preferences.status_bar_visible = visible;
        owner.settings.preferences.game_window.upper_pane_height = 86;
        app.update();
        let region = app.world().get::<Node>(bar).ok_or("shared status region")?;
        assert_eq!(region.display, display);
        assert_eq!(region.height, px(86.));
    }
    Ok(())
}

/// An empty status region would show as a dark line under the minimap.
#[test]
fn the_sidebar_status_region_shows_only_with_something_in_it() -> TestResult {
    let mut app = app();
    app.insert_non_send(crate::bevy_shell::owner::HostOwner::new(None)?)
        .add_systems(Update, super::super::projection::project_regions);
    let region = app.world().resource::<super::super::GameRegions>().vitals;
    let row = app
        .world_mut()
        .spawn(Node {
            display: Display::None,
            ..default()
        })
        .id();
    app.world_mut()
        .entity_mut(region)
        .despawn_children()
        .add_child(row);
    for shown in [Display::None, Display::Flex, Display::None] {
        app.world_mut().get_mut::<Node>(row).ok_or("row")?.display = shown;
        app.update();
        assert_eq!(
            app.world().get::<Node>(region).ok_or("region")?.display,
            shown
        );
    }
    Ok(())
}

#[test]
fn hud_preferences_hide_toolbar_and_move_compact_status_below_map() -> TestResult {
    let mut app = app();
    let mut owner = crate::bevy_shell::owner::HostOwner::new(None)?;
    owner.settings.preferences.top_menu_visible = false;
    owner.settings.preferences.status_bar_bottom = true;
    app.insert_non_send(owner)
        .add_systems(Update, super::super::projection::project_regions);
    app.update();
    let menu = app
        .world_mut()
        .query_filtered::<&Node, With<super::super::ToolbarRegion>>()
        .single(app.world())?;
    assert_eq!(menu.display, Display::None);
    let bar = app.world().resource::<super::super::StatusBar>().0;
    let home = app
        .world()
        .get::<ChildOf>(bar)
        .ok_or("status parent")?
        .parent();
    let bars = app.world().resource::<super::super::GameRegions>().bars;
    let order = app.world().get::<Children>(home).ok_or("layout")?;
    let below = order
        .iter()
        .position(|entity| entity == bars)
        .ok_or("bars")?
        + 1;
    assert_eq!(order.get(below), Some(&bar));
    app.world_mut()
        .non_send_mut::<crate::bevy_shell::owner::HostOwner>()
        .settings
        .preferences
        .status_bar_bottom = false;
    app.update();
    assert_eq!(
        app.world().get::<Children>(home).ok_or("layout")?.first(),
        Some(&bar)
    );
    Ok(())
}

/// The interface is drawn pixel for pixel on a desktop scaled to 125 %. The next start asks for
/// the remembered size in units of the desktop, so the window keeps its size.
#[test]
fn a_window_on_a_scaled_desktop_keeps_its_size_at_the_next_start() {
    let mut window = bevy::window::Window::default();
    window.resolution.set_scale_factor(1.25);
    window.resolution.set_physical_resolution(1600, 1000);
    window.resolution.set_scale_factor_override(Some(1.));
    let [x, y, width, height] = window_bounds(IVec2::new(7, 9), &window);
    assert_eq!([x, y, width, height], [7, 9, 1280, 800]);
}
