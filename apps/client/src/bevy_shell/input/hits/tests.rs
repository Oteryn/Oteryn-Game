use super::*;
use crate::{
    bevy_shell::{
        game_ui::{GameRegions, WorldRegion, modal, viewport::WorldViewport},
        input_route::{NativeInput, route},
        owner::{ActivePlay, HostOwner, Phase},
    },
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use bevy::{
    ecs::system::RunSystemOnce,
    input_focus::{FocusCause, InputFocus},
    picking::{backend::HitData, pointer::Location},
    text::EditableText,
    winit::RawWinitWindowEvent,
};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton, WindowEvent},
    window::WindowId,
};
mod batch15_chase;
mod batch15_mount;
mod batch31_touch;
mod batch34_newest_action;
mod battle_keys;
mod click_schemes;
mod click_walk;
mod crosshair;
mod gestures;
mod held_walk;
mod item_keys;
mod world_click;
mod world_objects;

type TestResult = Result<(), Box<dyn std::error::Error>>;
struct Fixture {
    app: App,
    commands: tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: crate::play::Outbox,
    world: Entity,
    editor: Entity,
    pointer: Entity,
    window: Entity,
}
fn fixture(dpi: f32, cover: bool) -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with(dpi, cover, true, |_, _, _| Ok(()))
}
type Prepare = fn(&crate::play::Outbox, &crate::play::PlayLink, &mut PlayView) -> TestResult;
fn fixture_with(
    dpi: f32,
    cover: bool,
    loot: bool,
    prepare: Prepare,
) -> Result<Fixture, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_quick_loot_selected(true);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let mut preferences = crate::play::ReferencePreferences::default();
    preferences.gameplay.secondary_click_loots_nearby = loot;
    view.set_preferences(preferences)?;
    prepare(&outbox, &link, &mut view)?;
    let (w, h) = view.scene().view().viewport_px();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let input = NativeInput {
        adapter: oteryn_input_platform::InputPlatformAdapter::new(),
        generation: Some(owner.generation()),
        physical_pointer: None,
    };
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<HoverMap>()
        .init_resource::<bevy::picking::pointer::PointerMap>()
        .init_resource::<InputFocus>()
        .add_message::<RawWinitWindowEvent>()
        .insert_non_send(owner)
        .insert_non_send(input)
        .add_systems(Update, route);
    modal::install(&mut app);
    crate::bevy_shell::game_ui::initialize_item_pointer_test_state(&mut app);
    let world = app.world_mut().spawn((WorldRegion, Node::default())).id();
    let floating = app.world_mut().spawn(Node::default()).id();
    let editor = app
        .world_mut()
        .spawn((Node::default(), EditableText::new("NPC reply")))
        .id();
    app.world_mut().entity_mut(floating).add_child(editor);
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(editor, FocusCause::Navigated);
    let mut window = Window::default();
    window.resolution.set_physical_resolution(w + 80, h + 32);
    window.resolution.set_scale_factor_override(Some(dpi));
    let window = app.world_mut().spawn((window, PrimaryWindow)).id();
    let target = bevy::camera::NormalizedRenderTarget::Window(
        bevy::window::WindowRef::Entity(window)
            .normalize(None)
            .ok_or("window")?,
    );
    let pointer = app
        .world_mut()
        .spawn((
            PointerId::Mouse,
            PointerLocation::new(Location {
                target,
                position: Vec2::splat(64. / dpi),
            }),
        ))
        .id();
    app.world_mut()
        .resource_mut::<HoverMap>()
        .entry(PointerId::Mouse)
        .or_default()
        .insert(
            if cover { editor } else { world },
            HitData::new(window, 0., None, None),
        );
    app.insert_resource(WorldViewport {
        origin: UVec2::ZERO,
        size: UVec2::new(w + 80, h + 32),
    })
    .insert_resource(GameRegions {
        vitals: world,
        minimap: world,
        equipment: world,
        containers: world,
        battle: world,
        skills: world,
        vip: world,
        analyzers: world,
        chat: world,
        bars: world,
        world,
    });
    Ok(Fixture {
        app,
        commands,
        outbox,
        world,
        editor,
        pointer,
        window,
    })
}
/// A right click: the button goes down and up in one frame.
fn mouse(app: &mut App, point: Vec2) {
    mouse_down(app, point);
    app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Released,
            button: MouseButton::Right,
        },
    });
}
fn mouse_down(app: &mut App, point: Vec2) {
    app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
        },
    });
    app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Pressed,
            button: MouseButton::Right,
        },
    });
}
#[test]
fn nonmodal_textbox_click_keeps_focus_and_cannot_loot_or_walk_behind_ui() -> TestResult {
    let mut f = fixture(1., true)?;
    mouse(&mut f.app, Vec2::splat(64.));
    f.app.update();
    assert_eq!(f.app.world().resource::<InputFocus>().get(), Some(f.editor));
    assert!(f.commands.try_recv().is_err());
    Ok(())
}
#[test]
fn actual_world_click_clears_editor_focus_and_reaches_existing_loot_caller_at_dpi() -> TestResult {
    for dpi in [1., 1.5, 2.] {
        let mut f = fixture(dpi, false)?;
        mouse(&mut f.app, Vec2::splat(64.));
        f.app.update();
        assert_eq!(f.app.world().resource::<InputFocus>().get(), None);
        let PlayCommand::ServerMechanic(command) = f.commands.try_recv()? else {
            return Err("world action absent".into());
        };
        assert_eq!((command.capability, command.command_type), (98, 114));
    }
    Ok(())
}
#[test]
fn an_earlier_press_cannot_borrow_the_later_final_world_hover() -> TestResult {
    let mut f = fixture(1., false)?;
    f.app
        .world_mut()
        .get_mut::<PointerLocation>(f.pointer)
        .ok_or("pointer")?
        .location
        .as_mut()
        .ok_or("location")?
        .position = Vec2::splat(160.);
    mouse(&mut f.app, Vec2::splat(64.));
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(160., 160.),
        },
    });
    f.app.update();
    assert_eq!(f.app.world().resource::<InputFocus>().get(), Some(f.editor));
    assert!(f.commands.try_recv().is_err());
    Ok(())
}
#[derive(Resource)]
struct Probe {
    world: Entity,
    point: Vec2,
}
fn probe(hits: WorldPointerHits, p: Res<Probe>) -> (bool, bool) {
    (
        hits.matches_primary_pointer(p.point),
        hits.allows_world_start(p.world, p.point),
    )
}
#[test]
fn upstream_world_descendants_pass_but_mixed_or_nonprimary_hits_fail_closed() -> TestResult {
    let mut f = fixture(2., false)?;
    f.app.insert_resource(Probe {
        world: f.world,
        point: Vec2::splat(64.),
    });
    let child = f.app.world_mut().spawn_empty().id();
    f.app.world_mut().entity_mut(f.world).add_child(child);
    {
        let mut hover = f.app.world_mut().resource_mut::<HoverMap>();
        let map = hover.entry(PointerId::Mouse).or_default();
        map.clear();
        map.insert(child, HitData::new(f.window, 0., None, None));
    }
    assert_eq!(
        f.app
            .world_mut()
            .run_system_once(probe)
            .map_err(|error| format!("{error:?}"))?,
        (true, true)
    );
    // The scrolled text of the last death stands in the world and takes its own clicks.
    f.app
        .world_mut()
        .entity_mut(child)
        .insert(bevy::ui_widgets::ScrollArea);
    assert_eq!(
        f.app
            .world_mut()
            .run_system_once(probe)
            .map_err(|error| format!("{error:?}"))?,
        (true, false)
    );
    f.app
        .world_mut()
        .entity_mut(child)
        .remove::<bevy::ui_widgets::ScrollArea>();
    f.app
        .world_mut()
        .resource_mut::<HoverMap>()
        .entry(PointerId::Mouse)
        .or_default()
        .insert(f.editor, HitData::new(f.window, 0., None, None));
    assert_eq!(
        f.app
            .world_mut()
            .run_system_once(probe)
            .map_err(|error| format!("{error:?}"))?,
        (true, false)
    );
    let other = f.app.world_mut().spawn_empty().id();
    f.app
        .world_mut()
        .get_mut::<PointerLocation>(f.pointer)
        .ok_or("pointer")?
        .location
        .as_mut()
        .ok_or("location")?
        .target = bevy::camera::NormalizedRenderTarget::Window(
        bevy::window::WindowRef::Entity(other)
            .normalize(None)
            .ok_or("target")?,
    );
    assert_eq!(
        f.app
            .world_mut()
            .run_system_once(probe)
            .map_err(|error| format!("{error:?}"))?,
        (false, false)
    );
    Ok(())
}

fn arm_use_with(
    outbox: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    _: &mut PlayView,
) -> TestResult {
    let item = |handle: u64, count: u32| -> Result<_, Box<dyn std::error::Error>> {
        Ok(oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: 42.try_into()?,
            count: count.try_into()?,
            sub_type: 0,
        })
    };
    crate::play::PlayLink::bevy_items_fixture(
        outbox,
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(item(9, 1)?),
            entries: vec![item(8, 9)?],
            equipment: vec![],
        }),
        Some(Default::default()),
        false,
        true,
    );
    if !(link.inventory_select(8.try_into()?) && link.inventory_use_with()) {
        return Err("use with did not arm".into());
    }
    Ok(())
}
fn arm_cursor_spell(
    _: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    view.cursor_spell_input(&[oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(30)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Shift),
        repeat: false,
    }]);
    Ok(())
}
fn armed(owner: &HostOwner) -> Result<bool, Box<dyn std::error::Error>> {
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.link.use_with_armed() || play.view.combat_status().contains("Click a tile"))
}
/// Tibia Global: a world right-click while Use with or a cursor spell is armed cancels the
/// crosshair; it neither loots nearby, opens the context menu nor leaves the crosshair armed.
#[test]
fn world_right_click_cancels_armed_use_with_and_cursor_spell_before_loot_or_menu() -> TestResult {
    for loot in [true, false] {
        for prepare in [arm_use_with as Prepare, arm_cursor_spell] {
            let mut f = fixture_with(1., false, loot, prepare)?;
            assert!(armed(f.app.world().non_send::<HostOwner>())?);
            mouse(&mut f.app, Vec2::splat(64.));
            f.app.update();
            let owner = f.app.world().non_send::<HostOwner>();
            assert!(
                !armed(owner)?,
                "right-click left the crosshair armed (loot {loot})"
            );
            assert!(!owner.modal_active(), "right-click opened the context menu");
            assert!(f.commands.try_recv().is_err(), "right-click looted nearby");
        }
    }
    Ok(())
}

#[test]
fn a_left_docked_action_slot_cannot_route_a_click_to_the_world() -> TestResult {
    let mut f = fixture(1., false)?;
    let anchor = f
        .app
        .world_mut()
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                ..default()
            },
            ChildOf(f.world),
        ))
        .id();
    let slot = f
        .app
        .world_mut()
        .spawn((bevy::ui_widgets::Button, Node::default(), ChildOf(anchor)))
        .id();
    let caption = f
        .app
        .world_mut()
        .spawn((Text::new("F1"), ChildOf(slot)))
        .id();
    {
        let mut hover = f.app.world_mut().resource_mut::<HoverMap>();
        let hits = hover.entry(PointerId::Mouse).or_default();
        hits.clear();
        hits.insert(caption, HitData::new(f.window, 0., None, None));
    }
    mouse(&mut f.app, Vec2::splat(64.));
    f.app.update();
    assert_eq!(f.app.world().resource::<InputFocus>().get(), Some(f.editor));
    assert!(f.commands.try_recv().is_err());
    Ok(())
}

#[test]
fn native_touch_on_world_joystick_emits_a_paced_step() -> TestResult {
    let mut f = fixture(2., false)?;
    let (w, h) = f
        .app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .view
        .scene()
        .view()
        .viewport_px();
    let scale = (w as f32 / 480.).min(h as f32 / 352.);
    let point = Vec2::new(40. + 118. * scale, 16. + h as f32 - 72. * scale);
    use bevy::picking::pointer::PointerInput;
    f.app
        .add_message::<bevy::window::WindowEvent>()
        .add_message::<PointerInput>()
        .add_systems(
            PreUpdate,
            (
                bevy::picking::input::touch_pick_events,
                PointerInput::receive,
            )
                .chain(),
        );
    for (phase, position) in [
        (bevy::input::touch::TouchPhase::Started, point),
        (bevy::input::touch::TouchPhase::Moved, point + Vec2::X),
    ] {
        f.app
            .world_mut()
            .write_message(bevy::window::WindowEvent::TouchInput(
                bevy::input::touch::TouchInput {
                    phase,
                    position: position / 2.,
                    window: f.window,
                    force: None,
                    id: 7,
                },
            ));
    }
    f.app
        .world_mut()
        .resource_mut::<HoverMap>()
        .entry(PointerId::Touch(7))
        .or_default()
        .insert(f.world, HitData::new(f.window, 0., None, None));
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::Touch(winit::event::Touch {
            id: 7,
            phase: winit::event::TouchPhase::Started,
            device_id: DeviceId::dummy(),
            location: PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
            force: None,
        }),
    });
    f.app.world_mut().entity_mut(f.world).insert((
        ComputedNode {
            size: Vec2::splat(1000.),
            ..default()
        },
        bevy::ui::UiGlobalTransform::from_translation(point),
        InheritedVisibility::VISIBLE,
    ));
    f.app.insert_resource(bevy::ui::UiStack {
        partition: std::iter::once(0..1).collect(),
        uinodes: vec![f.world],
    });
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::Touch(winit::event::Touch {
            id: 7,
            phase: winit::event::TouchPhase::Moved,
            device_id: DeviceId::dummy(),
            location: PhysicalPosition::new(f64::from(point.x + 1.), f64::from(point.y)),
            force: None,
        }),
    });
    f.app.update();
    let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.tick(&play.link).map_err(|_| "play ended")?;
    assert_eq!(
        play.link.fixture_step_command(f.commands.try_recv()?),
        Some(crate::input::StepDir::East)
    );
    Ok(())
}

fn cursor(app: &mut App, x: f64, y: f64) {
    app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, y),
        },
    });
}
/// The pointer location picking publishes after the whole frame was applied.
fn final_pointer(f: &mut Fixture, point: Vec2) -> TestResult {
    f.app
        .world_mut()
        .get_mut::<PointerLocation>(f.pointer)
        .ok_or("pointer")?
        .location
        .as_mut()
        .ok_or("location")?
        .position = point;
    Ok(())
}
fn key(code: u16, pressed: bool, repeat: bool) -> TestEvent {
    chord(code, oteryn_input_actions::Modifiers::NONE, pressed, repeat)
}
fn chord(
    code: u16,
    modifiers: oteryn_input_actions::Modifiers,
    pressed: bool,
    repeat: bool,
) -> TestEvent {
    Ok(oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(code)?,
        state: if pressed {
            oteryn_input_actions::ButtonState::Pressed
        } else {
            oteryn_input_actions::ButtonState::Released
        },
        modifiers,
        repeat,
    })
}
type TestEvent =
    Result<oteryn_input_actions::NormalizedInputEvent, oteryn_input_actions::InputError>;
fn press_key(f: &mut Fixture, event: TestEvent) -> TestResult {
    let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
    super::super::route_keyboard(&mut owner, event?, false, None);
    Ok(())
}
/// Puts `action` on Ctrl+Shift+F9, as the hotkey options do.
fn bind_hotkey(f: &mut Fixture, action: crate::play::CustomAction) -> TestResult {
    let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
    let mut preferences = owner.settings.preferences.clone();
    preferences.assign_custom_hotkey("CTRL+SHIFT+F9", action)?;
    owner.settings.apply(preferences);
    Ok(())
}
/// The key press, its repeat while the key is down and its release.
fn press_hotkey(f: &mut Fixture) -> TestResult {
    use oteryn_input_actions::{Modifier, Modifiers};
    let modifiers = Modifiers::one(Modifier::Control).with(Modifier::Shift);
    for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
        press_key(f, chord(66, modifiers, pressed, repeat))?;
    }
    Ok(())
}
/// Moves the mouse onto a panel covering the world.
fn mouse_over_panel(f: &mut Fixture) -> TestResult {
    let panel = f.editor;
    let window = f.window;
    let mut hover = f.app.world_mut().resource_mut::<HoverMap>();
    let map = hover.entry(PointerId::Mouse).or_default();
    map.clear();
    map.insert(panel, HitData::new(window, 0., None, None));
    final_pointer(f, Vec2::splat(96.))?;
    cursor(&mut f.app, 96., 96.);
    f.app.update();
    Ok(())
}
/// The way the player walks now: the step the next tick sends turns the player.
fn walks(f: &mut Fixture) -> Result<crate::input::StepDir, Box<dyn std::error::Error>> {
    let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.tick(&play.link).map_err(|_| "the play ended")?;
    Ok(play.view.facing())
}
fn diagonal(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    crate::play::feature_0013_paced_movement::protocol::bevy_diagonal_fixture(outbox);
    let mut preferences = view.preferences().clone();
    preferences.controls.smart_walk = true;
    view.set_preferences(preferences)
        .map_err(|_| "preferences")?;
    Ok(())
}
#[test]
fn moving_the_mouse_over_a_panel_keeps_a_held_diagonal() -> TestResult {
    const UP: u16 = 82;
    const RIGHT: u16 = 79;
    let mut f = fixture_with(1., false, false, diagonal)?;
    press_key(&mut f, key(UP, true, false))?;
    press_key(&mut f, key(RIGHT, true, false))?;
    mouse_over_panel(&mut f)?;
    press_key(&mut f, key(RIGHT, true, true))?;
    assert_eq!(walks(&mut f)?, crate::input::StepDir::NorthEast);
    Ok(())
}
#[test]
fn moving_the_mouse_over_a_panel_keeps_a_held_key_repeating_after_the_delay() -> TestResult {
    const UP: u16 = 82;
    const DOWN: u16 = 81;
    let mut f = fixture(1., false)?;
    f.app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .controls
        .keyboard_delay_ms = 1;
    press_key(&mut f, key(UP, true, false))?;
    press_key(&mut f, key(DOWN, true, false))?;
    press_key(&mut f, key(DOWN, false, false))?;
    mouse_over_panel(&mut f)?;
    std::thread::sleep(std::time::Duration::from_millis(5));
    press_key(&mut f, key(UP, true, true))?;
    assert_eq!(walks(&mut f)?, crate::input::StepDir::North);
    Ok(())
}
#[test]
fn a_world_press_followed_by_a_move_in_the_same_frame_still_acts() -> TestResult {
    let mut f = fixture(1., false)?;
    f.app.world_mut().entity_mut(f.world).insert((
        ComputedNode {
            size: Vec2::splat(1000.),
            ..default()
        },
        bevy::ui::UiGlobalTransform::from_translation(Vec2::splat(64.)),
        InheritedVisibility::VISIBLE,
    ));
    f.app.insert_resource(bevy::ui::UiStack {
        partition: std::iter::once(0..1).collect(),
        uinodes: vec![f.world],
    });
    final_pointer(&mut f, Vec2::splat(65.))?;
    mouse(&mut f.app, Vec2::splat(64.));
    cursor(&mut f.app, 65., 65.);
    f.app.update();
    let PlayCommand::ServerMechanic(command) = f.commands.try_recv()? else {
        return Err("world action absent".into());
    };
    assert_eq!((command.capability, command.command_type), (98, 114));
    Ok(())
}

fn touch_start(hits: WorldPointerHits, p: Res<Probe>) -> bool {
    hits.allows_pointer_start(PointerId::Touch(7), p.world, p.point)
}
/// A floated window is a root of its own, so bevy_ui gives it its own stack partition.
#[test]
fn a_press_on_a_window_in_another_stack_partition_does_not_reach_the_world() -> TestResult {
    let mut f = fixture(1., false)?;
    let panel = f.app.world_mut().spawn(Node::default()).id();
    for node in [f.world, panel] {
        f.app.world_mut().entity_mut(node).insert((
            ComputedNode {
                size: Vec2::splat(1000.),
                ..default()
            },
            bevy::ui::UiGlobalTransform::from_translation(Vec2::splat(64.)),
            InheritedVisibility::VISIBLE,
        ));
    }
    f.app.insert_resource(bevy::ui::UiStack {
        partition: [0..1, 1..2].into_iter().collect(),
        uinodes: vec![f.world, panel],
    });
    final_pointer(&mut f, Vec2::splat(65.))?;
    let target = f
        .app
        .world()
        .get::<PointerLocation>(f.pointer)
        .and_then(|pointer| pointer.location())
        .ok_or("location")?
        .target
        .clone();
    f.app.world_mut().spawn((
        PointerId::Touch(7),
        PointerLocation::new(Location {
            target,
            position: Vec2::splat(65.),
        }),
    ));
    f.app.insert_resource(Probe {
        world: f.world,
        point: Vec2::splat(64.),
    });
    let touched = f
        .app
        .world_mut()
        .run_system_once(touch_start)
        .map_err(|error| format!("{error:?}"))?;
    assert!(!touched, "touch passed through the window");
    mouse(&mut f.app, Vec2::splat(64.));
    cursor(&mut f.app, 65., 65.);
    f.app.update();
    assert!(
        f.commands.try_recv().is_err(),
        "click passed through the window"
    );
    Ok(())
}

fn bound_spell(
    _: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    _: &mut PlayView,
) -> TestResult {
    let bound = link.spell_bar_bind(&["71", "", "", ""].map(str::to_owned));
    if !bound {
        return Err("spell not bound".into());
    }
    Ok(())
}
#[test]
fn a_release_over_a_panel_does_not_leave_the_mouse_in_the_next_chord() -> TestResult {
    // The right click loots: a context menu would block the key.
    let mut f = fixture_with(1., false, true, bound_spell)?;
    mouse_down(&mut f.app, Vec2::splat(64.));
    f.app.update();
    assert!(!f.app.world().non_send::<HostOwner>().modal_active());
    mouse_over_panel(&mut f)?;
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Released,
            button: MouseButton::Right,
        },
    });
    f.app.update();
    while f.commands.try_recv().is_ok() {}
    press_key(&mut f, key(58, true, false))?;
    {
        // The key queues the cast; the frame's tick sends it.
        let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{error:?}"))?;
    }
    let mut cast = false;
    while let Ok(command) = f.commands.try_recv() {
        cast |= matches!(
            command,
            PlayCommand::Combat(crate::combat_input::CombatCommand::Cast(id)) if id.get() == 71
        );
    }
    assert!(cast, "the released button still joins the chord");
    Ok(())
}
