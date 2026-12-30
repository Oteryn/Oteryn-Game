//! Walking with a held key, and the states that lock it: from the key event to the step command.
use super::{
    gestures::{Checked, FLOOR, sent},
    *,
};
use crate::input::StepDir;
use oteryn_session::{ActorVitals, AppliedDelta, SessionEvent};

const W: u16 = 26;

/// The keys W, A, S and D walk, as in the chat-off mode.
fn walking_with_wasd() -> Checked<Fixture> {
    let mut f = fixture_with(1., false, false, |_, _, _| Ok(()))?;
    f.app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .controls
        .movement = crate::play::MovementKeys::ArrowsAndWasd;
    Ok(f)
}

/// The steps that leave the client over several frames.
fn steps(f: &mut Fixture) -> Checked<Vec<StepDir>> {
    let mut steps = Vec::new();
    for _ in 0..4 {
        for command in sent(f)? {
            let owner = f.app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            steps.push(
                link.fixture_step_command(command)
                    .ok_or("a command other than a step left the client")?,
            );
        }
    }
    Ok(steps)
}

fn vitals(health: u32) -> Vec<SessionEvent> {
    let occurrence = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    vec![SessionEvent::ActorVitals(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ActorVitals {
            health,
            max_health: 150,
            death_occurrence_id: (health == 0).then_some(occurrence),
            ..Default::default()
        },
    })]
}

/// One whole key press that walks one tile; it proves that the key works.
fn walk_one_tile(f: &mut Fixture, y: i32) -> TestResult {
    press_key(f, key(W, true, false))?;
    press_key(f, key(W, false, false))?;
    assert_eq!(steps(f)?, [StepDir::North]);
    f.outbox.bevy_step_moved(100, y, FLOOR);
    assert!(steps(f)?.is_empty());
    Ok(())
}

/// Press, key repeat and release while nothing may walk.
fn hold_and_release(f: &mut Fixture) -> TestResult {
    press_key(f, key(W, true, false))?;
    press_key(f, key(W, true, true))?;
    press_key(f, key(W, false, false))
}

#[test]
fn a_held_key_walks_step_by_step_and_stops_on_release() -> TestResult {
    let mut f = walking_with_wasd()?;
    press_key(&mut f, key(W, true, false))?;
    assert_eq!(steps(&mut f)?, [StepDir::North]);
    // A tap walks one tile: the key repeats only after OTClient's 200 ms.
    std::thread::sleep(std::time::Duration::from_millis(210));
    for y in [99, 98] {
        press_key(&mut f, key(W, true, true))?;
        assert!(steps(&mut f)?.is_empty(), "one step waits for its answer");
        f.outbox.bevy_step_moved(100, y, FLOOR);
        assert_eq!(steps(&mut f)?, [StepDir::North], "the key is still held");
    }
    f.outbox.bevy_step_moved(100, 97, FLOOR);
    press_key(&mut f, key(W, false, false))?;
    // As in OTClient, the step the held key asked for during the last one still goes out.
    assert_eq!(steps(&mut f)?, [StepDir::North]);
    f.outbox.bevy_step_moved(100, 96, FLOOR);
    assert!(steps(&mut f)?.is_empty(), "a step left after the release");
    walk_one_tile(&mut f, 95)
}

#[test]
fn a_held_key_walks_on_without_platform_repeats_and_falls_back_to_the_older_key() -> TestResult {
    const D: u16 = 7;
    let mut f = walking_with_wasd()?;
    press_key(&mut f, key(W, true, false))?;
    assert_eq!(steps(&mut f)?, [StepDir::North]);
    press_key(&mut f, key(D, true, false))?;
    std::thread::sleep(std::time::Duration::from_millis(210));
    f.outbox.bevy_step_moved(100, 99, FLOOR);
    assert_eq!(steps(&mut f)?, [StepDir::East], "the newest key walks");
    press_key(&mut f, key(D, false, false))?;
    f.outbox.bevy_step_moved(101, 99, FLOOR);
    assert_eq!(steps(&mut f)?, [StepDir::North], "the older key is held");
    press_key(&mut f, key(W, false, false))?;
    f.outbox.bevy_step_moved(101, 98, FLOOR);
    // As in OTClient, the step the held key asked for during the last one still goes out.
    assert_eq!(steps(&mut f)?, [StepDir::North]);
    f.outbox.bevy_step_moved(101, 97, FLOOR);
    assert!(steps(&mut f)?.is_empty(), "a step left after the release");
    Ok(())
}

#[test]
fn a_key_that_the_player_bound_to_a_direction_stops_walking_on_release() -> TestResult {
    const I: u16 = 12;
    let mut f = fixture_with(1., false, false, |_, _, _| Ok(()))?;
    {
        let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
        let mut preferences = owner.settings.preferences.clone();
        preferences.rebind("0013-paced-movement-move-north", "I")?;
        owner.settings.apply(preferences);
    }
    press_key(&mut f, key(I, true, false))?;
    assert_eq!(steps(&mut f)?, [StepDir::North]);
    press_key(&mut f, key(I, false, false))?;
    std::thread::sleep(std::time::Duration::from_millis(210));
    for y in [99, 98] {
        f.outbox.bevy_step_moved(100, y, FLOOR);
        assert!(steps(&mut f)?.is_empty(), "a step left after the release");
    }
    Ok(())
}

#[test]
fn alt_and_an_arrow_turn_the_character_while_the_player_writes() -> TestResult {
    use crate::{bevy_shell::input::route_keyboard, combat_input::PlayCommand};
    use oteryn_input_actions::{Modifier, Modifiers};
    for (name, turns) in [("ALT", 1), ("CTRL", 0)] {
        let mut f = fixture_with(1., false, false, |outbox, _, _| {
            outbox.bevy_target_walk_selected();
            Ok(())
        })?;
        {
            let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
            let mut preferences = owner.settings.preferences.clone();
            preferences.rotation_modifier = name.into();
            owner.settings.apply(preferences.clone());
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.set_preferences(preferences)?;
            for pressed in [true, false] {
                let event = chord(82, Modifiers::one(Modifier::Alt), pressed, false)?;
                route_keyboard(&mut owner, event, false, Some(true));
            }
        }
        let mut seen = 0;
        for command in sent(&mut f)? {
            let PlayCommand::ServerMechanic(turn) = command else {
                return Err("a command other than a turn left the client".into());
            };
            assert_eq!(turn.payload, [26, 2, 8, 1], "a turn to the north");
            seen += 1;
        }
        assert_eq!(seen, turns, "{name}");
    }
    Ok(())
}

#[test]
fn an_arrow_with_shift_or_alt_does_not_walk() -> TestResult {
    use oteryn_input_actions::{Modifier, Modifiers};
    let mut f = fixture_with(1., false, false, |_, _, _| Ok(()))?;
    for modifier in [Modifier::Shift, Modifier::Alt] {
        for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
            press_key(&mut f, chord(82, Modifiers::one(modifier), pressed, repeat))?;
        }
        assert!(steps(&mut f)?.is_empty(), "{modifier:?}+Up walked");
    }
    Ok(())
}

#[test]
fn a_dead_character_does_not_walk_and_the_keys_are_not_replayed() -> TestResult {
    let mut f = walking_with_wasd()?;
    walk_one_tile(&mut f, 99)?;
    f.outbox.push(vitals(0));
    assert!(steps(&mut f)?.is_empty());
    hold_and_release(&mut f)?;
    assert!(steps(&mut f)?.is_empty(), "a dead character walked");
    assert!(f.outbox.bevy_next_death_query(&mut f.commands).is_err());

    f.outbox.push(vitals(150));
    assert!(steps(&mut f)?.is_empty());
    // The death window is still open.
    hold_and_release(&mut f)?;
    assert!(
        steps(&mut f)?.is_empty(),
        "walked behind the open death window"
    );
    {
        let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        assert!(play.view.acknowledge_death(&play.link));
    }
    assert!(
        steps(&mut f)?.is_empty(),
        "a key from the time of death was replayed"
    );
    walk_one_tile(&mut f, 98)
}

#[test]
fn an_open_server_dialog_locks_walking() -> TestResult {
    let mut f = walking_with_wasd()?;
    walk_one_tile(&mut f, 99)?;
    let _dialog = {
        let owner = f.app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        let dialog = play.link.bevy_server_modal_fixture();
        assert!(owner.modal_active());
        dialog
    };
    hold_and_release(&mut f)?;
    assert!(
        steps(&mut f)?.is_empty(),
        "a step left behind an open dialog"
    );
    Ok(())
}
