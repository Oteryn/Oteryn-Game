use super::*;
use crate::play::feature_0233_touch_controls::state::{Layout, Phase};

#[test]
fn touch_overlay_is_hidden_until_touch_and_highlights_the_selected_mode() -> Result<(), BatchError>
{
    let mut view = view()?;
    let (link, _, _) = play_channel();
    let now = std::time::Instant::now();
    view.project_presentation(now)?;
    let hidden = view.scene().sprites().instances().to_vec();
    let layout = Layout::new(view.scene().view());
    touch(&mut view, &link, 1, Phase::Started, layout.center);
    view.project_presentation(now)?;
    let normal = view.scene().sprites().instances().to_vec();
    assert!(normal.len() > hidden.len());
    touch(&mut view, &link, 1, Phase::Ended, layout.center);
    touch(&mut view, &link, 2, Phase::Started, layout.button_center(1));
    touch(&mut view, &link, 2, Phase::Ended, layout.button_center(1));
    view.project_presentation(now)?;
    assert_ne!(view.scene().sprites().instances(), normal);
    touch(&mut view, &link, 3, Phase::Started, layout.button_center(1));
    touch(&mut view, &link, 3, Phase::Ended, layout.button_center(1));
    view.project_presentation(now)?;
    assert_eq!(view.scene().sprites().instances(), normal);
    Ok(())
}

fn touch(view: &mut PlayView, link: &PlayLink, id: u64, phase: Phase, at: [f64; 2]) {
    assert!(view.touch_input(link, id, phase, at).is_ok());
}

// On the native target these same queue tests drive the actual winit event adapter.

#[test]
fn touch_joystick_uses_paced_keyboard_steps_and_release_stops()
-> Result<(), Box<dyn std::error::Error>> {
    for (offset, expected) in [
        ([0.0, -48.0], [StepDir::North, StepDir::North]),
        ([48.0, -48.0], [StepDir::North, StepDir::East]),
        ([48.0, 0.0], [StepDir::East, StepDir::East]),
        ([48.0, 48.0], [StepDir::South, StepDir::East]),
        ([0.0, 48.0], [StepDir::South, StepDir::South]),
        ([-48.0, 48.0], [StepDir::South, StepDir::West]),
        ([-48.0, 0.0], [StepDir::West, StepDir::West]),
        ([-48.0, -48.0], [StepDir::North, StepDir::West]),
    ] {
        let mut touched = view()?;
        let mut keyboard = view()?;
        let (link, mut commands, outbox) = play_channel();
        let (keys, mut key_commands, key_outbox) = play_channel();
        let layout = Layout::new(touched.scene().view());
        let center = layout.center;
        touch(&mut touched, &link, 1, Phase::Started, center);
        touched.tick(&link).map_err(|_| "play ended")?;
        assert!(commands.try_recv().is_err(), "centre is a dead zone");
        touch(
            &mut touched,
            &link,
            1,
            Phase::Moved,
            [center[0] + offset[0], center[1] + offset[1]],
        );
        for direction in expected {
            keyboard.arrow(direction);
            keyboard.tick(&keys).map_err(|_| "play ended")?;
            touched.tick(&link).map_err(|_| "play ended")?;
            let keyboard_step = keys.fixture_step_command(key_commands.try_recv()?);
            assert_eq!(keyboard_step, Some(direction));
            assert_eq!(
                link.fixture_step_command(commands.try_recv()?),
                keyboard_step
            );
            touched.tick(&link).map_err(|_| "play ended")?;
            assert!(commands.try_recv().is_err(), "wait for the paced outcome");
            outbox.stepped(moved_to(100, 200, 0));
            key_outbox.stepped(moved_to(100, 200, 0));
        }
        touch(&mut touched, &link, 1, Phase::Ended, center);
        touched.tick(&link).map_err(|_| "play ended")?;
        assert!(commands.try_recv().is_err());
        touch(&mut touched, &link, 1, Phase::Started, center);
        touch(
            &mut touched,
            &link,
            1,
            Phase::Moved,
            [center[0] + 48.0, center[1]],
        );
        touch(&mut touched, &link, 1, Phase::Cancelled, center);
        touched.tick(&link).map_err(|_| "play ended")?;
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn touch_hotbar_world_taps_equal_mouse_context_and_follow_keys()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::world_interaction::Action;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    for mode in 0..4 {
        let entity = WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: oteryn_session::EntityKind::Creature,
            entity: EntityRef {
                identity: [3; 16],
                generation: 7,
            },
            position: ActorPosition {
                x: 101,
                y: 200,
                floor: 0,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        let mut touched = view()?.with_entities(vec![entity])?;
        let mut mouse = view()?.with_entities(vec![entity])?;
        if mode == 3 {
            let mut map = super::feature_local_world_view::live_snapshot(101);
            map.tiles[0].items[0].origin =
                oteryn_session::world_map::MapOrigin::Handle(std::num::NonZeroU64::MIN);
            touched.set_live_map(&map)?;
            mouse.set_live_map(&map)?;
            touched = touched.with_entities(Vec::new())?;
            mouse = mouse.with_entities(Vec::new())?;
        }
        let (link, mut commands, outbox) = play_channel();
        let (other, mut equivalent, other_outbox) = play_channel();
        outbox.world_context_initialize(true, true);
        other_outbox.world_context_initialize(true, true);
        outbox.target_move_initialize(true);
        other_outbox.target_move_initialize(true);
        let layout = Layout::new(touched.scene().view());
        let at = layout.button_center(mode);
        touch(&mut touched, &link, 1, Phase::Started, at);
        touch(&mut touched, &link, 1, Phase::Ended, at);
        assert_eq!(touched.touch.mode, Some(mode));
        let tile = TileCoord::new(101, 200);
        let [x, y] = touched.scene().view().tile_to_screen(tile);
        let at = [f64::from(x) + 2.0, f64::from(y) + 2.0];
        touch(&mut touched, &link, 2, Phase::Started, at);
        touch(&mut touched, &link, 2, Phase::Ended, at);
        match mode {
            0 => assert!(mouse.attack_toggle_click(tile, &other)),
            2 => {
                mouse.scene.select_actor(tile)?;
                mouse.target_move_input(
                    &other,
                    &[NormalizedInputEvent::Key {
                        code: KeyCode::new(9)?,
                        state: ButtonState::Pressed,
                        modifiers: Modifiers::one(Modifier::Control),
                        repeat: false,
                    }],
                );
            }
            _ => {
                let menu = mouse.world_context(tile, &other).ok_or("menu missing")?;
                assert!(mouse.world_context_choose(
                    &other,
                    &menu,
                    if mode == 1 { Action::Look } else { Action::Use }
                ));
            }
        }
        touched.tick(&link).map_err(|_| "play ended")?;
        mouse.tick(&other).map_err(|_| "play ended")?;
        assert_eq!(commands.try_recv()?, equivalent.try_recv()?);
        assert!(commands.try_recv().is_err(), "no duplicate mouse action");
        touch(
            &mut touched,
            &link,
            3,
            Phase::Started,
            layout.button_center(mode),
        );
        touch(
            &mut touched,
            &link,
            3,
            Phase::Ended,
            layout.button_center(mode),
        );
        assert_eq!(touched.touch.mode, None);
    }
    Ok(())
}

#[test]
fn touch_default_tap_dead_zone_and_contact_ownership() -> Result<(), Box<dyn std::error::Error>> {
    let mut touched = view()?;
    let mut mouse = view()?;
    let (link, mut commands, outbox) = play_channel();
    let (other, mut equivalent, other_outbox) = play_channel();
    outbox.target_walk_initialize(true);
    other_outbox.target_walk_initialize(true);
    assert!(!touched.touch.visible);
    let tile = TileCoord::new(98, 200);
    let [x, y] = touched.scene().view().tile_to_screen(tile);
    let at = [f64::from(x) + 2.0, f64::from(y) + 2.0];
    touch(&mut touched, &link, 1, Phase::Started, at);
    touch(&mut touched, &link, 1, Phase::Ended, at);
    assert!(touched.touch.visible);
    mouse.primary_click(tile, &other)?;
    touched.tick(&link).map_err(|_| "play ended")?;
    mouse.tick(&other).map_err(|_| "play ended")?;
    assert_eq!(commands.try_recv()?, equivalent.try_recv()?);
    let layout = Layout::new(touched.scene().view());
    let center = layout.center;
    touch(&mut touched, &link, 2, Phase::Started, center);
    touch(
        &mut touched,
        &link,
        2,
        Phase::Moved,
        [center[0] + 48.0, center[1]],
    );
    touch(&mut touched, &link, 99, Phase::Ended, center);
    assert!(
        touched.touch.direction.is_some(),
        "another contact cannot release the stick"
    );
    touch(
        &mut touched,
        &link,
        2,
        Phase::Moved,
        [center[0] + layout.scale, center[1]],
    );
    touched.tick(&link).map_err(|_| "play ended")?;
    assert!(
        commands.try_recv().is_err(),
        "returning to the dead zone stops"
    );
    touch(
        &mut touched,
        &link,
        2,
        Phase::Moved,
        [center[0] + 48.0, center[1]],
    );
    touched.cancel_touch_controls();
    touched.tick(&link).map_err(|_| "play ended")?;
    assert!(
        commands.try_recv().is_err(),
        "focus loss stops held movement"
    );
    touch(&mut touched, &link, 3, Phase::Started, at);
    touch(&mut touched, &link, 3, Phase::Cancelled, at);
    touched.tick(&link).map_err(|_| "play ended")?;
    assert!(commands.try_recv().is_err(), "cancel is not a world tap");
    Ok(())
}

#[test]
fn negotiated_touch_diagonals_submit_one_diagonal_step_per_receipt()
-> Result<(), Box<dyn std::error::Error>> {
    for (offset, expected) in [
        ([48.0, -48.0], StepDir::NorthEast),
        ([48.0, 48.0], StepDir::SouthEast),
        ([-48.0, 48.0], StepDir::SouthWest),
        ([-48.0, -48.0], StepDir::NorthWest),
    ] {
        let mut view = view()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.diagonal_movement_initialize(true);
        let center = Layout::new(view.scene().view()).center;
        touch(&mut view, &link, 1, Phase::Started, center);
        touch(
            &mut view,
            &link,
            1,
            Phase::Moved,
            [center[0] + offset[0], center[1] + offset[1]],
        );
        for _ in 0..2 {
            view.tick(&link).map_err(|_| "play ended")?;
            assert_eq!(
                link.fixture_step_command(commands.try_recv()?),
                Some(expected)
            );
            view.tick(&link).map_err(|_| "play ended")?;
            assert!(commands.try_recv().is_err());
            outbox.stepped(moved_to(100, 200, 0));
        }
        touch(&mut view, &link, 1, Phase::Ended, center);
        view.tick(&link).map_err(|_| "play ended")?;
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn logout_discards_a_touch_step_held_until_refusal() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_session::LogoutResult;

    let (link, mut commands, outbox) = play_channel();
    let mut view = view()?;
    view.logout(&link);
    view.tick(&link).map_err(|_| "logout tick")?;
    assert_eq!(commands.try_recv()?, PlayCommand::Logout);
    let layout = Layout::new(view.scene().view());
    let [x, y] = layout.center;
    let east = [x + 40. * layout.scale, y];
    touch(&mut view, &link, 1, Phase::Started, east);
    outbox.logout_refused(Some(LogoutResult::Busy));
    view.tick(&link).map_err(|_| "refusal tick")?;
    assert!(
        commands.try_recv().is_err(),
        "held touch replayed after refusal"
    );

    touch(&mut view, &link, 2, Phase::Started, east);
    view.tick(&link).map_err(|_| "fresh touch tick")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(StepDir::East)
    );
    Ok(())
}

/// The creature chosen before is not what a tap on empty ground means.
#[test]
fn a_follow_tap_on_empty_ground_follows_nobody() -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view()?.with_entities(vec![oteryn_session::WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: oteryn_session::EntityKind::Player,
        entity: oteryn_session::EntityRef {
            identity: [3; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 101,
            y: 200,
            floor: 0,
        },
        detail: oteryn_session::EntityDetail::Actor {
            direction: oteryn_session::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }])?;
    view.click(TileCoord::new(101, 200))?;
    view.inputs.clear();
    let (link, mut commands, outbox) = play_channel();
    outbox.target_move_initialize(true);
    let layout = Layout::new(view.scene().view());
    let tile = view
        .scene()
        .view()
        .tile_to_screen(TileCoord::new(102, 200))
        .map(|at| f64::from(at) + 2.0);
    for (id, at) in [(1, layout.button_center(2)), (2, tile)] {
        touch(&mut view, &link, id, Phase::Started, at);
        touch(&mut view, &link, id, Phase::Ended, at);
    }
    assert_eq!(view.touch.mode, Some(2));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_gesture_of_the_old_world_does_nothing_in_the_next_one() -> Result<(), BatchError> {
    let (link, _commands, _outbox) = play_channel();
    let mut view = view()?;
    let layout = Layout::new(view.scene().view());
    touch(&mut view, &link, 1, Phase::Started, layout.center);
    let tile = view
        .scene()
        .view()
        .tile_to_screen(TileCoord::new(102, 200))
        .map(|at| f64::from(at) + 2.0);
    touch(&mut view, &link, 2, Phase::Started, tile);
    assert!(view.touch.tap.is_some() && view.touch.joystick.is_some());
    view.apply_pushed(&Pushed {
        scope_changed: true,
        ..Pushed::default()
    })?;
    touch(&mut view, &link, 2, Phase::Ended, tile);
    assert!(view.inputs.is_empty());
    assert_eq!(view.touch.joystick, None);
    assert_eq!(view.touch.direction, None);
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_tap_on_an_npc_casts_the_aimed_spell() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand};
    // A plain tap, and a tap with the Use button on.
    for mode in [None, Some(3)] {
        let mut view = view()?.with_entities(vec![WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: oteryn_session::EntityKind::Npc,
            entity: EntityRef {
                identity: [3; 16],
                generation: 7,
            },
            position: ActorPosition {
                x: 101,
                y: 200,
                floor: 0,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }])?;
        let (link, mut commands, outbox) = play_channel();
        outbox.world_context_initialize(true, true);
        view.touch.mode = mode;
        view.cursor_spell = Some(std::num::NonZeroU32::MIN);
        let [x, y] = view.scene().view().tile_to_screen(TileCoord::new(101, 200));
        let at = [f64::from(x) + 2.0, f64::from(y) + 2.0];
        touch(&mut view, &link, 1, Phase::Started, at);
        touch(&mut view, &link, 1, Phase::Ended, at);
        view.tick(&link).map_err(|_| "play ended")?;
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::Combat(CombatCommand::CastAt { position, .. })
                if (position.x, position.y) == (101, 200)
        ));
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
