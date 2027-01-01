//! The duration groups that a player hides, at the next login of the same character.
use super::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The open tracker of the character over the settings saved at `profile`.
fn login(profile: &std::path::Path, character: u8) -> TestResult<App> {
    enter(profile, character, true)
}

fn enter(profile: &std::path::Path, character: u8, open: bool) -> TestResult<App> {
    let mut owner = HostOwner::new(Some(profile.to_path_buf()))?;
    owner.enter_character(Some([character; 16]));
    let (link, commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    if open {
        link.open_imbue_tracker();
    }
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .add_systems(Startup, crate::bevy_shell::ui::setup)
    .insert_non_send(owner);
    // The session stays open for as long as the app.
    app.insert_non_send((commands, outbox));
    install(&mut app);
    app.update();
    app.update();
    Ok(app)
}

fn hidden(app: &App) -> TestResult<[bool; 4]> {
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.link.imbue_panel().tracker_hidden)
}

/// Opens the filter menu, whose groups are hidden and refuse a press until then.
fn open_menu(app: &mut App) -> TestResult {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &dock::Toggle)>()
        .iter(world)
        .find_map(|(id, toggle)| matches!(toggle, dock::Toggle::Menu).then_some(id))
        .ok_or("tracker filter menu")?;
    world.trigger(Activate { entity });
    app.update();
    assert!(app.world().resource::<State>().menu);
    Ok(())
}

fn press_group(app: &mut App, group: usize) -> TestResult {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            matches!(control.kind, Kind::Group(index) if index == group).then_some(entity)
        })
        .ok_or("group")?;
    world.trigger(Activate { entity });
    app.update();
    app.update();
    Ok(())
}

/// Waits until the background save has written the settings of this login.
fn saved(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    while owner.settings.preference_save_pending() {
        assert!(std::time::Instant::now() < deadline, "the save did not end");
        owner.poll([800, 600]);
    }
}

#[test]
fn hidden_imbuement_groups_come_back_at_the_next_login_of_the_character() -> TestResult {
    let folder = tempfile::tempdir()?;
    let profile = folder.path().join("client.json");
    let mut first = login(&profile, 1)?;
    open_menu(&mut first)?;
    press_group(&mut first, 0)?;
    press_group(&mut first, 3)?;
    assert_eq!(hidden(&first)?, [true, false, false, true]);
    saved(&mut first);
    drop(first);

    let mut again = login(&profile, 1)?;
    assert_eq!(hidden(&again)?, [true, false, false, true]);
    open_menu(&mut again)?;
    press_group(&mut again, 3)?;
    saved(&mut again);
    drop(again);
    assert_eq!(hidden(&login(&profile, 2)?)?, [false; 4]);
    assert_eq!(hidden(&login(&profile, 1)?)?, [true, false, false, false]);
    Ok(())
}

fn shown(app: &App) -> TestResult<bool> {
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    assert_eq!(
        play.link.imbue_panel().tracker_open,
        app.world().resource::<State>().root.is_some()
    );
    Ok(play.link.imbue_panel().tracker_open)
}

/// The height of the window, and whether it has the red line of a locked one.
fn stands(app: &App) -> TestResult<(Val, bool)> {
    let root = app.world().resource::<State>().root.ok_or("the window")?;
    let node = app.world().get::<Node>(root).ok_or("the node")?;
    Ok((node.height, app.world().get::<Outline>(root).is_some()))
}

fn grip(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<dock::Grip>>()
        .iter(world)
        .next()
}

fn drag_edge(app: &mut App, distance: f32) -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerDrag, PointerDragEnd, PointerDragStart},
        pointer::{Location, PointerButton, PointerId},
    };
    app.init_resource::<UiScale>();
    let entity = grip(app).ok_or("the bottom edge")?;
    let root = app.world().resource::<State>().root.ok_or("the window")?;
    app.world_mut().entity_mut(root).insert(ComputedNode {
        size: Vec2::new(176., dock::HEIGHT),
        inverse_scale_factor: 1.,
        ..default()
    });
    let pointer = Pointer::new(
        PointerId::Mouse,
        Location {
            target: bevy::camera::NormalizedRenderTarget::None {
                width: 1,
                height: 1,
            },
            position: Vec2::ZERO,
        },
    );
    let (button, distance) = (PointerButton::Primary, Vec2::new(0., distance));
    app.world_mut().trigger(PointerDragStart {
        entity,
        button,
        pointer: pointer.clone(),
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
    });
    app.world_mut().trigger(PointerDrag {
        entity,
        button,
        pointer: pointer.clone(),
        distance,
        delta: distance,
    });
    app.world_mut().trigger(PointerDragEnd {
        entity,
        button,
        pointer,
        distance,
    });
    app.update();
    Ok(())
}

fn press_lock(app: &mut App) -> TestResult {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &dock::Toggle)>()
        .iter(world)
        .find_map(|(id, toggle)| matches!(toggle, dock::Toggle::Lock).then_some(id))
        .ok_or("the lock")?;
    world.trigger(Activate { entity });
    app.update();
    app.update();
    Ok(())
}

#[test]
fn the_open_window_its_height_and_its_lock_come_back_at_the_next_login() -> TestResult {
    let folder = tempfile::tempdir()?;
    let profile = folder.path().join("client.json");
    let mut first = login(&profile, 1)?;
    assert_eq!(stands(&first)?, (px(dock::HEIGHT), false));
    drag_edge(&mut first, -1000.)?;
    assert_eq!(stands(&first)?, (px(dock::LEAST), false));
    drag_edge(&mut first, 56.)?;
    assert_eq!(stands(&first)?, (px(260.), false));
    press_lock(&mut first)?;
    assert_eq!(stands(&first)?, (px(260.), true));
    assert!(grip(&mut first).is_none(), "a locked window keeps its size");
    saved(&mut first);
    drop(first);

    assert!(!shown(&enter(&profile, 2, false)?)?, "another character");
    let mut again = enter(&profile, 1, false)?;
    assert!(shown(&again)?);
    assert_eq!(stands(&again)?, (px(260.), true));
    press_lock(&mut again)?;
    assert!(grip(&mut again).is_some());
    let world = again.world_mut();
    let close = world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| matches!(control.kind, Kind::Close).then_some(entity))
        .ok_or("the close button")?;
    world.trigger(Activate { entity: close });
    again.update();
    again.update();
    assert!(!shown(&again)?);
    saved(&mut again);
    drop(again);
    assert!(!shown(&enter(&profile, 1, false)?)?);
    Ok(())
}
