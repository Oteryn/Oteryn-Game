//! Walking by hand ends the chase of the attacked creature, with the settings of a new player.
//! OTClient `data_options.lua`: `autoChaseOverride` starts switched on.
use super::{
    gestures::{FLOOR, position, press, release, sent},
    *,
};
use crate::{combat_input::CombatCommand, input::StepDir};
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_session::{
    ActorCombatState, ChaseMode, EntityRef, FightModes,
    target_move::{
        CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
        encode_target_move_intent,
    },
};

const UP: u16 = 82;

/// The server's combat state: a creature is attacked in this chase mode.
fn fights(outbox: &crate::play::Outbox, chase: ChaseMode) {
    outbox.battle_publish(
        Some(ActorCombatState {
            target: Some(EntityRef {
                identity: [7; 16],
                generation: 1,
            }),
            modes: FightModes {
                chase,
                ..FightModes::DEFAULT
            },
            in_fight: true,
        }),
        Some(FLOOR),
        &[],
    );
}

fn chasing(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    _: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    fights(outbox, ChaseMode::Chase);
    Ok(())
}

fn stand() -> PlayCommand {
    PlayCommand::Combat(CombatCommand::Modes(FightModes {
        chase: ChaseMode::Stand,
        ..FightModes::DEFAULT
    }))
}

/// A walking key ends a click walk or a follow before its step, as OTClient's `walk.lua` does.
fn stop_route() -> Result<PlayCommand, Box<dyn std::error::Error>> {
    Ok(PlayCommand::ServerMechanic(ServerMechanicCommand {
        capability: CAPABILITY_TARGET_MOVE_V1,
        command_type: COMMAND_TYPE_TARGET_MOVE_INTENT,
        payload: encode_target_move_intent(TargetMoveIntent::Stop)
            .map_err(|error| format!("{error:?}"))?,
    }))
}

/// One key press; the commands are taken while the key is down.
fn step(f: &mut Fixture) -> Result<Vec<PlayCommand>, Box<dyn std::error::Error>> {
    press_key(f, key(UP, true, false))?;
    let commands = sent(f)?;
    press_key(f, key(UP, false, false))?;
    Ok(commands)
}

#[test]
fn a_step_by_hand_stops_the_chase_first_and_only_once() -> TestResult {
    let mut f = fixture_with(1., false, false, chasing)?;
    let mut commands = step(&mut f)?.into_iter();
    assert_eq!(commands.next(), Some(stop_route()?));
    assert_eq!(commands.next(), Some(stand()));
    let walked = commands.next().ok_or("the step did not leave")?;
    assert_eq!(f.outbox.fixture_step_command(walked), Some(StepDir::North));
    assert_eq!(commands.next(), None);

    fights(&f.outbox, ChaseMode::Stand);
    f.outbox.bevy_step_moved(100, 99, FLOOR);
    assert!(sent(&mut f)?.is_empty(), "the key is up");
    let mut commands = step(&mut f)?.into_iter();
    assert_eq!(commands.next(), Some(stop_route()?));
    let walked = commands.next().ok_or("the second step did not leave")?;
    assert_eq!(f.outbox.fixture_step_command(walked), Some(StepDir::North));
    assert_eq!(commands.next(), None);
    Ok(())
}

#[test]
fn a_click_walk_stops_the_chase_first() -> TestResult {
    let mut f = fixture_with(1., false, false, chasing)?;
    press(&mut f, (103, 100), MouseButton::Left)?;
    release(&mut f, (103, 100), MouseButton::Left)?;
    assert_eq!(
        sent(&mut f)?,
        [stand(), PlayCommand::TargetWalk(position(103, 100))]
    );
    Ok(())
}
