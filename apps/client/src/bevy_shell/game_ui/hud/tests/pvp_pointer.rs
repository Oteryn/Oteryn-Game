//! The PvP mode buttons of the inventory widget under a real pointer in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use oteryn_client_runtime::pvp_expert::{
    CAPABILITY_PVP_EXPERT_V1, COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT, ExpertFightModes, ExpertMode,
    decode_expert_fight_modes,
};
use oteryn_session::{ActorCombatState, FightModes};

/// Tells one mode button from the others.
type Button = fn(Command) -> bool;

fn find(app: &mut App, wanted: Button) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action.command).then_some(entity))
}

fn client(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |_, outbox| {
        outbox.bevy_pvp_expert_confirmed(ExpertFightModes::default());
        Ok(())
    })
}

/// The next PvP mode request, decoded.
fn modes(client: &mut Client) -> TestResult<ExpertFightModes> {
    let payload = client.command("PvP mode", |command| match command {
        PlayCommand::Feature(command)
            if (command.capability, command.kind)
                == (
                    CAPABILITY_PVP_EXPERT_V1,
                    COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
                ) =>
        {
            Some(command.payload)
        }
        _ => None,
    })?;
    Ok(decode_expert_fight_modes(&payload).map_err(|error| format!("{error:?}"))?)
}

#[test]
fn secure_mode_click_queues_the_opposite_secure_mode() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = client(size)?;
            let mut wanted = ExpertFightModes::default();
            wanted.modes.secure = !wanted.modes.secure;
            client.click("Secure mode", |app| {
                find(app, |command| matches!(command, Command::Secure(_)))
            })?;
            assert_eq!(modes(&mut client)?, wanted);
        }
        Ok(())
    })
}

/// OTClient's `onSetSafeFight` cancels the attack whenever secure mode goes on, a monster too.
#[test]
fn turning_secure_mode_on_ends_the_attack_on_a_monster() -> TestResult {
    scenario(|| {
        let monster = row(7);
        let open = FightModes {
            secure: false,
            ..FightModes::DEFAULT
        };
        let mut client = Client::new(SIZES[1], |_, outbox| {
            outbox.bevy_pvp_expert_confirmed(ExpertFightModes {
                modes: open,
                ..ExpertFightModes::default()
            });
            outbox.battle_publish(
                Some(ActorCombatState {
                    target: Some(monster.entity),
                    modes: open,
                    in_fight: true,
                }),
                Some(7),
                &[monster],
            );
            Ok(())
        })?;
        client.click("Secure mode", |app| {
            find(app, |command| matches!(command, Command::Secure(_)))
        })?;
        assert!(modes(&mut client)?.modes.secure);
        let stopped = client.command("stop attacking", |command| match command {
            PlayCommand::StopAttacking(target) => Some(target),
            _ => None,
        })?;
        assert_eq!(stopped, monster.entity);
        Ok(())
    })
}

#[test]
fn expert_mode_clicks_queue_each_opened_mode() -> TestResult {
    let choices: [(ExpertMode, Button); 3] = [
        (ExpertMode::WhiteHand, |command| {
            matches!(command, Command::Expert(1))
        }),
        (ExpertMode::YellowHand, |command| {
            matches!(command, Command::Expert(2))
        }),
        (ExpertMode::RedFist, |command| {
            matches!(command, Command::Expert(3))
        }),
    ];
    scenario(move || {
        for size in SIZES {
            for (expert, button) in choices {
                let mut client = client(size)?;
                client.click("Show expert PvP controls", |app| {
                    find(app, |command| matches!(command, Command::ToggleExpert))
                })?;
                client.click(&format!("{expert:?}"), |app| find(app, button))?;
                assert_eq!(
                    modes(&mut client)?,
                    ExpertFightModes {
                        expert,
                        ..ExpertFightModes::default()
                    }
                );
            }
        }
        Ok(())
    })
}

#[test]
fn the_expert_key_shows_and_hides_the_expert_controls() -> TestResult {
    fn shown(app: &mut App) -> bool {
        let world = app.world_mut();
        world
            .query_filtered::<&Node, With<ExpertControls>>()
            .iter(world)
            .any(|node| node.display == Display::Grid)
    }
    scenario(|| {
        let mut client = client(SIZES[1])?;
        assert!(!shown(&mut client.app));
        client.press_chord("CTRL+ALT+E")?;
        client.wait("the expert controls", shown)?;
        client.press_chord("CTRL+ALT+E")?;
        client.wait("the expert controls to go", |app| !shown(app))
    })
}
