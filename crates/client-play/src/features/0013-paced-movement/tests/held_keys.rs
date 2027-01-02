//! The step a direction key asks for: what holds it, what stops it and what goes past it.
use super::{
    floor_change::{ME, OLD, actor, at, pushed},
    *,
};

use std::time::Instant;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The player at (100, 200) on floor 7 with a forecast of `ms` for each of the eight directions.
fn standing(
    ms: [u32; 8],
    others: &[oteryn_session::VisibleAppearance],
) -> Result<PlayView, Box<dyn std::error::Error>> {
    standing_at(at(100, 200, 7), ms, others)
}

fn standing_at(
    own: oteryn_session::ActorPosition,
    ms: [u32; 8],
    others: &[oteryn_session::VisibleAppearance],
) -> Result<PlayView, Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(own.x, own.y), own.floor, &[])?;
    let mut push = pushed(own, 0, others);
    if let Some(own) = push
        .appearances
        .as_mut()
        .and_then(|entries| entries.first_mut())
        && let Some(motion) = own.entity.motion.as_mut()
    {
        motion.prewalk_ms = ms;
    }
    view.apply_pushed(&push)?;
    view.steps.unlock();
    Ok(view)
}

fn refused() -> StepOutcome {
    let mut refused = moved_to(100, 200, 7);
    refused.disposition = StepDisposition::Blocked;
    refused.world_spatial_delta = None;
    refused
}

#[test]
fn a_spell_goes_out_while_a_step_waits_for_its_answer() -> TestResult {
    let (link, mut commands, _) = crate::play::play_channel();
    let mut view = view()?;
    view.arrow(StepDir::North);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(StepDir::North)
    );
    view.arrow(StepDir::East);
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert!(view.inputs.is_empty(), "the spell waited behind the step");
    assert_eq!(view.steps.wanted, Some(StepDir::East));
    Ok(())
}

#[test]
fn a_creature_in_the_way_takes_the_key_without_a_step_or_a_turn() -> TestResult {
    let beside = [actor(OLD, at(101, 200, 7), 0)];
    // The server forecasts every way but the one the creature closes, or the creature came
    // after the forecast. In its order: north, east, south, west, then the diagonals.
    for east in [0, 300] {
        let ms = [300, east, 300, 300, 300, 300, 300, 300];
        let mut view = standing(ms, &beside)?;
        let facing = view.facing();
        view.arrow(StepDir::East);
        assert_eq!(view.send_step()?, None, "forecast {east}");
        assert_eq!((view.facing(), view.steps.wanted), (facing, None));
        assert_eq!(view.own(), TileCoord::new(100, 200));
        view.arrow(StepDir::West);
        assert_eq!(view.send_step()?, Some(StepDir::West));
    }
    Ok(())
}

/// West of (32967, 32626, 5) is the edge of the Waterfall: blocked and without a forecast, but
/// the server takes the player over it. A wall beside it still takes the key.
#[test]
fn the_edge_of_the_waterfall_is_asked_for_and_a_wall_is_not() -> TestResult {
    let (link, mut commands, _) = crate::play::play_channel();
    // North, east, south, west, then the diagonals.
    let ms = [0, 300, 300, 0, 300, 300, 300, 300];
    let mut view = standing_at(at(32967, 32626, 5), ms, &[])?;
    for (x, y) in [(32966, 32626), (32967, 32625)] {
        view.local.world_mut().blocked_tiles.insert((5, x, y));
    }
    view.arrow(StepDir::North);
    assert_eq!(view.send_step()?, None, "a wall");
    view.arrow(StepDir::West);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(StepDir::West)
    );
    assert_eq!(
        view.own(),
        TileCoord::new(32967, 32626),
        "the server says where the step ends"
    );
    Ok(())
}

#[test]
fn a_refused_step_turns_the_player_back_and_holds_it_for_a_moment() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.arrow(StepDir::East);
    assert_eq!(view.send_step()?, Some(StepDir::East));
    assert_eq!(view.scene().facing(), StepDir::East);
    view.arrow(StepDir::East);
    view.apply(&refused())?;
    assert_eq!(view.own(), TileCoord::new(100, 200));
    assert_eq!(view.scene().facing(), StepDir::South);
    assert_eq!(view.steps.wanted, None);
    view.arrow(StepDir::West);
    assert_eq!(view.send_step()?, None, "a step right after the refusal");
    std::thread::sleep(std::time::Duration::from_millis(260));
    view.arrow(StepDir::West);
    assert_eq!(view.send_step()?, Some(StepDir::West));
    Ok(())
}

#[test]
fn stairs_hold_the_next_step_for_a_moment() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.apply(&moved_to(100, 201, 8))?;
    view.arrow(StepDir::West);
    assert_eq!(view.next_step(), None);
    view.apply_pushed(&pushed(at(100, 201, 8), 1, &[]))?;
    view.arrow(StepDir::West);
    assert_eq!(view.next_step(), None);
    std::thread::sleep(std::time::Duration::from_millis(60));
    view.arrow(StepDir::West);
    assert_eq!(view.next_step(), Some(StepDir::West));
    Ok(())
}

/// The answer of a step on stairs may come before the map of the other floor. Until then the step
/// goes on over the old floor; an empty picture would flash.
#[test]
fn stairs_keep_the_old_floor_in_view_until_the_new_one_is_here() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.arrow(StepDir::South);
    assert_eq!(view.send_step()?, Some(StepDir::South));
    view.apply(&moved_to(100, 202, 8))?;
    assert_eq!((view.own(), view.floor()), (TileCoord::new(100, 201), 7));
    assert_eq!(view.map_floor, Some(7));
    assert!(view.walk_started().is_some(), "the step is drawn on");

    view.apply_pushed(&pushed(at(100, 202, 8), 1, &[]))?;
    assert_eq!((view.own(), view.floor()), (TileCoord::new(100, 202), 8));
    assert_eq!(view.map_floor, Some(8));
    assert!(view.walk_started().is_none(), "the camera jumps");
    std::thread::sleep(std::time::Duration::from_millis(60));
    view.arrow(StepDir::South);
    assert_eq!(view.send_step()?, Some(StepDir::South));
    Ok(())
}

/// A map that never comes does not hold the player on the stairs.
#[test]
fn a_late_floor_does_not_hold_the_player() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.apply(&moved_to(100, 201, 8))?;
    let now = Instant::now();
    view.arrive_on_the_floor(now)?;
    assert_eq!(view.floor(), 7);
    view.arrive_on_the_floor(now + std::time::Duration::from_millis(600))?;
    assert_eq!((view.own(), view.floor()), (TileCoord::new(100, 201), 8));
    Ok(())
}

/// Down and up again before the map below came: the wait for that map is over.
#[test]
fn a_newer_place_ends_the_wait_on_the_stairs() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.apply(&moved_to(100, 201, 8))?;
    view.apply(&moved_to(100, 202, 7))?;
    view.arrive_on_the_floor(Instant::now() + std::time::Duration::from_secs(1))?;
    assert_eq!((view.own(), view.floor()), (TileCoord::new(100, 202), 7));
    Ok(())
}

#[test]
fn a_creature_that_takes_the_predicted_tile_ends_the_predicted_step() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.arrow(StepDir::East);
    assert_eq!(view.send_step()?, Some(StepDir::East));
    assert_eq!(
        view.own(),
        TileCoord::new(101, 200),
        "the step is predicted"
    );
    let blocker = actor(OLD, at(101, 200, 7), 0);
    assert_ne!(blocker.entity.entity.identity, [ME; 16]);
    view.apply_pushed(&Pushed {
        entities: Some(vec![blocker.entity]),
        ..Default::default()
    })?;
    assert_eq!(view.own(), TileCoord::new(100, 200));
    assert!(view.walk_started().is_none());
    Ok(())
}

/// The session sends one command at a time: a read nobody waits for goes only in the gap
/// between a step's answer and the next step, never ahead of a step.
#[test]
fn a_background_read_never_goes_ahead_of_a_step() -> TestResult {
    let (link, _commands, _) = crate::play::play_channel();
    let mut view = standing([900; 8], &[])?;
    view.hold_quiet_reads(&link, Instant::now());
    assert!(link.quiet_read(), "a standing player holds a read back");
    view.arrow(StepDir::East);
    view.hold_quiet_reads(&link, Instant::now());
    assert!(!link.quiet_read(), "ahead of the step the player asks for");
    assert_eq!(view.send_step()?, Some(StepDir::East));
    view.hold_quiet_reads(&link, Instant::now());
    assert!(!link.quiet_read(), "while the step waits for its answer");
    let mut moved = moved_to(101, 200, 7);
    moved.step_wait_ms = 900;
    view.apply(&moved)?;
    let answered = Instant::now();
    view.hold_quiet_reads(&link, answered);
    assert!(link.quiet_read(), "right after the answer");
    view.hold_quiet_reads(&link, answered + std::time::Duration::from_millis(700));
    assert!(!link.quiet_read(), "just before the next step");
    Ok(())
}

/// Holds a key or the joystick, lets go of it or not while the step is drawn, and tells whether
/// another step goes out.
fn walks_on(
    hold: impl Fn(&mut PlayView, &PlayLink, bool) -> TestResult,
    released: bool,
) -> Result<bool, Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = crate::play::play_channel();
    let mut view = standing([400; 8], &[])?;
    hold(&mut view, &link, true)?;
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(StepDir::East)
    );
    let mut moved = moved_to(101, 200, 7);
    moved.step_wait_ms = 400;
    outbox.stepped(moved);
    std::thread::sleep(std::time::Duration::from_millis(250));
    view.tick(&link).map_err(|_| "tick")?;
    assert!(commands.try_recv().is_err(), "the step is still drawn");
    if released {
        hold(&mut view, &link, false)?;
    }
    std::thread::sleep(std::time::Duration::from_millis(400));
    view.tick(&link).map_err(|_| "tick")?;
    Ok(commands
        .try_recv()
        .ok()
        .and_then(|command| link.fixture_step_command(command))
        .is_some())
}

#[test]
fn a_key_released_during_a_step_sends_no_further_step() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let key = |view: &mut PlayView, link: &PlayLink, down: bool| {
        let events = [NormalizedInputEvent::Key {
            code: KeyCode::ARROW_RIGHT,
            modifiers: Modifiers::NONE,
            state: if down {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            },
            repeat: false,
        }];
        view.observe_arrow_releases(&events);
        view.walk_input(link, &events);
        Ok(())
    };
    assert!(walks_on(key, false)?);
    assert!(!walks_on(key, true)?);
    Ok(())
}

/// The answer of a step comes when the next one is long due, and the step took longer than the
/// forecast. The player waits on the new tile, is not drawn back, and the held key walks on.
#[test]
fn a_late_answer_keeps_the_player_in_place_and_the_held_key_walking() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    use std::time::Duration;
    let next = |commands: &mut tokio::sync::mpsc::UnboundedReceiver<_>, link: &PlayLink| {
        std::iter::from_fn(|| commands.try_recv().ok())
            .find_map(|command| link.fixture_step_command(command))
    };
    for wait in [40, 1_500] {
        let (link, mut commands, outbox) = crate::play::play_channel();
        let mut view = standing([40; 8], &[])?;
        let pressed = [NormalizedInputEvent::Key {
            code: KeyCode::ARROW_RIGHT,
            modifiers: Modifiers::NONE,
            state: ButtonState::Pressed,
            repeat: false,
        }];
        view.observe_arrow_releases(&pressed);
        view.walk_input(&link, &pressed);
        view.tick(&link).map_err(|_| "tick")?;
        assert_eq!(next(&mut commands, &link), Some(StepDir::East));
        let started = view.walk_started().ok_or("the step is not predicted")?;

        // Longer than the delay after which a held key repeats.
        std::thread::sleep(Duration::from_millis(600));
        view.tick(&link).map_err(|_| "tick")?;
        assert_eq!(next(&mut commands, &link), None, "one step at a time");
        assert_eq!(view.own(), TileCoord::new(101, 200));
        assert_eq!(view.camera_offset(Instant::now()), None);

        let mut moved = moved_to(101, 200, 7);
        moved.step_wait_ms = wait;
        outbox.stepped(moved);
        view.tick(&link).map_err(|_| "tick")?;
        assert_eq!(view.own(), TileCoord::new(101, 200));
        assert_eq!(view.walk_started(), Some(started));
        assert_eq!(
            view.camera_offset(started + Duration::from_millis(600)),
            None,
            "the player is drawn back"
        );

        let mut step = next(&mut commands, &link);
        if step.is_none() {
            std::thread::sleep(Duration::from_millis(1_000));
            view.tick(&link).map_err(|_| "tick")?;
            step = next(&mut commands, &link);
        }
        assert_eq!(step, Some(StepDir::East), "the held key was lost");
    }
    Ok(())
}

#[test]
fn a_joystick_released_during_a_step_sends_no_further_step() -> TestResult {
    use crate::play::feature_0233_touch_controls::state::{Layout, Phase};
    let joystick = |view: &mut PlayView, link: &PlayLink, down: bool| {
        let center = Layout::new(view.scene().view()).center;
        if down {
            view.touch_input(link, 1, Phase::Started, center)?;
            view.touch_input(link, 1, Phase::Moved, [center[0] + 48., center[1]])?;
        } else {
            view.touch_input(link, 1, Phase::Ended, center)?;
        }
        Ok(())
    };
    assert!(walks_on(joystick, false)?);
    assert!(!walks_on(joystick, true)?);
    Ok(())
}

/// A click that waits is forgotten when the server puts the player elsewhere on its floor.
#[test]
fn a_teleport_drops_a_click_walk_that_waits() -> TestResult {
    for (x, dropped) in [(101, false), (110, true)] {
        let mut view = standing([300; 8], &[])?;
        view.click(TileCoord::new(104, 200))?;
        assert_eq!(view.inputs.len(), 1);
        view.place(at(x, 200, 7));
        assert_eq!(view.inputs.is_empty(), dropped, "moved to {x}");
    }
    Ok(())
}

/// A keypad diagonal that sends no step still ends the walk the server is on.
#[test]
fn a_blocked_diagonal_key_stops_the_route_of_the_server() -> TestResult {
    use crate::combat_input::PlayCommand;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    for (beside, stops) in [(at(99, 199, 7), true), (at(101, 201, 7), false)] {
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.target_move_initialize(true);
        outbox.diagonal_movement_initialize(true);
        let mut view = standing([300; 8], &[actor(OLD, beside, 0)])?;
        let northwest = [NormalizedInputEvent::Key {
            code: KeyCode::new(95)?,
            modifiers: Modifiers::NONE,
            state: ButtonState::Pressed,
            repeat: false,
        }];
        assert!(!view.target_move_input(&link, &northwest));
        let stopped = matches!(commands.try_recv(), Ok(PlayCommand::ServerMechanic(_)));
        assert_eq!(stopped, stops);
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn no_step_goes_out_while_the_server_asks_something() -> TestResult {
    let (link, mut commands, _) = crate::play::play_channel();
    let mut view = view()?;
    let dialog = link.bevy_server_modal_fixture();
    view.arrow(StepDir::North);
    view.tick(&link).map_err(|_| "tick")?;
    while let Ok(command) = commands.try_recv() {
        assert_eq!(link.fixture_step_command(command), None);
    }
    assert_eq!(
        view.steps.wanted, None,
        "the press does not wait for the answer"
    );
    drop(dialog);
    Ok(())
}

/// The repeat of a held key fails while container contents move; letting the key go ends it.
#[test]
fn a_key_released_during_a_transfer_walks_no_further() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    use oteryn_session::container_tree::{ContainerView, ContainerViews};
    let (link, mut commands, outbox) = crate::play::play_channel();
    let container = |view_id, handle: u64, entries| -> Result<_, Box<dyn std::error::Error>> {
        Ok(ContainerView {
            view_id,
            container_handle: handle.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries,
            browse: None,
        })
    };
    let item = oteryn_session::ItemEntry {
        appearance_id: 0,
        handle: 11.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 7.try_into()?,
        sub_type: 0,
    };
    outbox.container_initialize(Some(ContainerViews {
        views: vec![container(0, 10, vec![item])?, container(1, 20, vec![])?],
    }));
    let mut view = standing([100; 8], &[])?;
    let key = |view: &mut PlayView, state| {
        let events = [NormalizedInputEvent::Key {
            code: KeyCode::ARROW_RIGHT,
            modifiers: Modifiers::NONE,
            state,
            repeat: false,
        }];
        view.observe_arrow_releases(&events);
        view.walk_input(&link, &events);
    };
    key(&mut view, ButtonState::Pressed);
    view.tick(&link).map_err(|_| "tick")?;
    let step = commands.try_recv()?;
    assert_eq!(link.fixture_step_command(step), Some(StepDir::East));
    outbox.stepped(moved_to(101, 200, 7));
    assert!(link.container_activate(0));
    assert!(link.container_move_all_to(1));
    // Long enough for the walk to end and the held key to repeat.
    std::thread::sleep(std::time::Duration::from_millis(900));
    for _ in 0..3 {
        view.tick(&link).map_err(|_| "tick")?;
    }
    key(&mut view, ButtonState::Released);
    outbox.item_move_result(Some(oteryn_client_runtime::inventory::MoveResponse {
        outcome: oteryn_client_runtime::inventory::ItemMoveOutcome::Moved,
        detail: None,
    }));
    for _ in 0..3 {
        view.tick(&link).map_err(|_| "tick")?;
    }
    while let Ok(command) = commands.try_recv() {
        assert_eq!(link.fixture_step_command(command), None);
    }
    Ok(())
}

#[test]
fn a_step_that_waits_does_not_go_after_the_window_lost_its_keyboard() -> TestResult {
    use oteryn_input_actions::NormalizedInputEvent as Event;
    // The route gives the view the last one while the window has no focus.
    for (events, expected) in [
        (vec![], Some(StepDir::North)),
        (vec![Event::FocusChanged { focused: false }], None),
        (vec![Event::DeviceLost], None),
    ] {
        let mut view = standing([300; 8], &[])?;
        view.arrow(StepDir::East);
        assert_eq!(view.send_step()?, Some(StepDir::East));
        view.arrow(StepDir::North);
        view.observe_arrow_releases(&events);
        view.apply(&moved_to(101, 200, 7))?;
        std::thread::sleep(std::time::Duration::from_millis(650));
        assert_eq!(view.send_step()?, expected);
    }
    Ok(())
}

#[test]
fn a_joystick_against_a_creature_stops_the_route_of_the_server_once() -> TestResult {
    use crate::play::feature_0233_touch_controls::state::{Layout, Phase};
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.target_move_initialize(true);
    let mut view = standing(
        [300, 0, 300, 300, 300, 300, 300, 300],
        &[actor(OLD, at(101, 200, 7), 0)],
    )?;
    let center = Layout::new(view.scene().view()).center;
    view.touch_input(&link, 1, Phase::Started, center)?;
    view.touch_input(&link, 1, Phase::Moved, [center[0] + 48., center[1]])?;
    for _ in 0..3 {
        view.tick(&link).map_err(|_| "tick")?;
    }
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert!(
        matches!(
            sent.as_slice(),
            [crate::combat_input::PlayCommand::ServerMechanic(stop)]
                if stop.capability == 64 && stop.payload == [16, 1]
        ),
        "{sent:?}"
    );
    Ok(())
}

#[test]
fn a_step_without_an_answer_lets_the_player_walk_again() -> TestResult {
    use oteryn_session::SessionError;
    let (link, mut commands, outbox) = crate::play::play_channel();
    let mut view = standing([0; 8], &[])?;
    view.arrow(StepDir::East);
    view.tick(&link).map_err(|_| "tick")?;
    let crate::combat_input::PlayCommand::RegisteredExchange { epoch, serial } =
        commands.try_recv()?
    else {
        return Err("no step".into());
    };
    let step = outbox
        .take_ordered_exchange(epoch, serial)
        .ok_or("the step")?;
    let given_up =
        outbox.hold_registered_reply(step.id, Err(SessionError::LogoutInterrupted { sent: true }));
    assert!(given_up.is_err());
    view.tick(&link).map_err(|_| "tick")?;
    assert!(!view.in_flight, "the step still waits for an answer");
    view.steps.unlock();
    view.arrow(StepDir::South);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(StepDir::South)
    );
    Ok(())
}
