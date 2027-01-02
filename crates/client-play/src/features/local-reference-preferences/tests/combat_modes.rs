use super::*;
use crate::combat_input::{CombatCommand, PlayCommand};
use crate::play::SettingsState;
use oteryn_session::{ActorCombatState, ChaseMode, FightMode, FightModes};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const CHOSEN: FightModes = FightModes {
    fight_mode: FightMode::Offensive,
    chase: ChaseMode::Chase,
    secure: false,
};

fn confirm(outbox: &crate::play::Outbox, modes: FightModes) {
    outbox.battle_publish(
        Some(ActorCombatState {
            target: None,
            modes,
            in_fight: false,
        }),
        Some(7),
        &[],
    );
}

/// The player's modes come back at the next login, as OTClient's `LastCombatControls`.
#[test]
fn a_character_fights_on_in_its_own_modes_after_a_new_login() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("modes.json");
    let (link, mut commands, outbox) = play_channel();
    let mut settings = SettingsState::new(Some(path.clone()));
    settings.select_character(Some([1; 16]));
    settings.sync_combat_modes(&link);
    confirm(&outbox, FightModes::DEFAULT);
    settings.sync_combat_modes(&link);
    assert_eq!(
        settings.preferences.combat_modes, None,
        "the server's own modes are no choice of the player"
    );
    confirm(&outbox, CHOSEN);
    settings.sync_combat_modes(&link);
    assert!(commands.try_recv().is_err(), "nothing to restore yet");

    let (link, mut commands, outbox) = play_channel();
    let mut settings = SettingsState::new(Some(path));
    settings.select_character(Some([1; 16]));
    settings.sync_combat_modes(&link);
    assert!(
        commands.try_recv().is_err(),
        "the server's modes are unknown"
    );
    confirm(&outbox, FightModes::DEFAULT);
    settings.sync_combat_modes(&link);
    settings.sync_combat_modes(&link);
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Battle(CombatCommand::Modes(CHOSEN))
    );
    assert!(commands.try_recv().is_err(), "the modes are asked once");

    // Another character keeps the server's modes.
    let (link, mut commands, outbox) = play_channel();
    settings.select_character(Some([2; 16]));
    confirm(&outbox, FightModes::DEFAULT);
    settings.sync_combat_modes(&link);
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_saved_pvp_mode_is_asked_with_the_other_modes() -> TestResult {
    use oteryn_client_runtime::pvp_expert::{
        ExpertFightModes, ExpertMode, decode_expert_fight_modes,
    };
    let (link, mut commands, outbox) = play_channel();
    let fixture = tempfile::tempdir()?;
    let mut settings = SettingsState::new(Some(fixture.path().join("modes.json")));
    settings.select_character(Some([1; 16]));
    outbox.bevy_pvp_expert_confirmed(ExpertFightModes::default());
    settings.sync_combat_modes(&link);
    let chosen = ExpertFightModes {
        modes: CHOSEN,
        expert: ExpertMode::YellowHand,
    };
    outbox.bevy_pvp_expert_confirmed(chosen);
    settings.sync_combat_modes(&link);

    let (link, mut next, outbox) = play_channel();
    outbox.bevy_pvp_expert_confirmed(ExpertFightModes::default());
    settings.sync_combat_modes(&link);
    let PlayCommand::Feature(command) = next.try_recv()? else {
        return Err("the PvP mode request was not sent".into());
    };
    assert_eq!(
        decode_expert_fight_modes(&command.payload).ok(),
        Some(chosen)
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
