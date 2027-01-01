use super::*;

#[test]
fn gameplay_options_cancel_chase_before_manual_step() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand};
    use crate::play::play_channel;
    use oteryn_session::{ActorCombatState, ChaseMode, FightModes};
    let (link, mut commands, outbox) = play_channel();
    outbox.battle_publish(
        Some(ActorCombatState {
            target: Some(oteryn_session::EntityRef {
                identity: [7; 16],
                generation: 1,
            }),
            modes: FightModes {
                chase: ChaseMode::Chase,
                ..FightModes::DEFAULT
            },
            in_fight: true,
        }),
        Some(0),
        &[],
    );
    let mut play = view()?;
    let mut preferences = play.preferences().clone();
    preferences.gameplay.cancel_chase_on_walk = true;
    play.set_preferences(preferences)?;
    play.arrow(crate::input::StepDir::North);
    play.tick(&link).map_err(|_| "tick failed")?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Combat(CombatCommand::Modes(modes)) if modes.chase == ChaseMode::Stand)
    );
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(crate::input::StepDir::North)
    );
    Ok(())
}

#[test]
fn manual_step_keeps_chase_without_an_attack_target() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ActorCombatState, ChaseMode, FightModes};
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.battle_publish(
        Some(ActorCombatState {
            target: None,
            modes: FightModes {
                chase: ChaseMode::Chase,
                ..FightModes::DEFAULT
            },
            in_fight: false,
        }),
        Some(0),
        &[],
    );
    let mut play = view()?;
    let mut preferences = play.preferences().clone();
    preferences.gameplay.cancel_chase_on_walk = true;
    play.set_preferences(preferences)?;
    play.arrow(crate::input::StepDir::North);
    play.tick(&link).map_err(|_| "tick failed")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(crate::input::StepDir::North)
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_waiting_step_cancels_the_chase_once() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::{CombatCommand, PlayCommand};
    use crate::play::play_channel;
    use oteryn_session::{ActorCombatState, ChaseMode, FightModes};
    let (link, mut commands, outbox) = play_channel();
    outbox.battle_publish(
        Some(ActorCombatState {
            target: Some(oteryn_session::EntityRef {
                identity: [7; 16],
                generation: 1,
            }),
            modes: FightModes {
                chase: ChaseMode::Chase,
                ..FightModes::DEFAULT
            },
            in_fight: true,
        }),
        Some(0),
        &[],
    );
    let mut play = view()?;
    let mut preferences = play.preferences().clone();
    preferences.gameplay.cancel_chase_on_walk = true;
    play.set_preferences(preferences)?;
    assert!(link.try_ordered_step(crate::input::StepDir::North));
    play.arrow(crate::input::StepDir::East);
    for _ in 0..3 {
        play.tick(&link).map_err(|_| "tick failed")?;
    }
    let mut cancels = 0;
    while let Ok(command) = commands.try_recv() {
        cancels += usize::from(matches!(
            command,
            PlayCommand::Combat(CombatCommand::Modes(_))
        ));
    }
    assert_eq!(cancels, 1, "the step waited three ticks behind another one");
    Ok(())
}

#[test]
fn gameplay_mouse_loot_uses_negotiated_caller_and_saved_choices()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{PreferenceStore, SettingsState, mailbox::lock, play_channel};
    let (link, mut commands, _outbox) = play_channel();
    let mut play = view()?;
    assert!(!play.gameplay_secondary_click(&link));
    let fixture = crate::play::screenshot::TestDir::new()?;
    let path = fixture.join("t069-settings.json");
    let mut state = SettingsState::new(Some(path.clone()));
    let mut preferences = state.preferences.clone();
    preferences.gameplay.secondary_click_loots_nearby = true;
    preferences.gameplay.inspect_context_menu = false;
    state.apply(preferences.clone());
    assert_eq!(
        PreferenceStore::load(path.clone())?.preferences(),
        &preferences
    );
    play.set_preferences(preferences)?;
    assert!(play.gameplay_secondary_click(&link));
    assert!(commands.try_recv().is_err());
    lock(&link.mailbox).discovery.loot.selected = true;
    assert!(play.gameplay_secondary_click(&link));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::ServerMechanic(command) if command.capability == 98)
    );
    assert!(commands.try_recv().is_err());
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn shifted_loot_click_names_only_the_pointed_corpse() -> Result<(), Box<dyn std::error::Error>> {
    assert_shifted_loot_click(false)
}

#[test]
fn shifted_loot_click_uses_the_negotiated_corpse_handle() -> Result<(), Box<dyn std::error::Error>>
{
    assert_shifted_loot_click(true)
}

fn assert_shifted_loot_click(handles_selected: bool) -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
    let (link, mut commands, outbox) = play_channel();
    let mut play = view()?;
    let mut preferences = play.preferences().clone();
    preferences.gameplay.loot_click = 2;
    play.set_preferences(preferences)?;
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.discovery.loot.selected = true;
        mailbox.discovery.loot.handles_selected = handles_selected;
    }
    use oteryn_client_ui::quick_loot as wire;
    let corpse_handle = oteryn_session::ItemHandle::new(42).ok_or("corpse item handle")?;
    let id = [1, 144, 0, 0, 0, 0, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1];
    let tile = play.scene().view().origin();
    outbox.entities(vec![WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Corpse,
        entity: EntityRef {
            identity: id,
            generation: 0,
        },
        position: ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: play.satellite_player().2,
        },
        detail: EntityDetail::Object {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: handles_selected.then_some(corpse_handle),
        },
    }]);
    play.tick(&link).map_err(|_| "tick")?;
    assert!(!play.loot_click(&link, tile, true, None, crate::play::MouseScheme::Regular));
    crate::play::mailbox::lock(&link.mailbox).hireling_picking = true;
    assert!(!play.loot_click(
        &link,
        tile,
        true,
        Some(oteryn_input_actions::Modifier::Shift), crate::play::MouseScheme::Regular
    ));
    crate::play::mailbox::lock(&link.mailbox).hireling_picking = false;
    assert!(play.loot_click(
        &link,
        tile,
        true,
        Some(oteryn_input_actions::Modifier::Shift), crate::play::MouseScheme::Regular
    ));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("loot command".into());
    };
    if handles_selected {
        assert_eq!(
            command.capability,
            wire::CAPABILITY_QUICK_LOOT_TARGET_HANDLES
        );
        assert_eq!(command.command_type, wire::COMMAND_TYPE_QUICK_LOOT_V2);
        let (version, request) = wire::decode_quick_loot_target_request(&command.payload)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(version, wire::QuickLootTargetVersion::V1);
        assert_eq!(request.action, wire::QuickLootAction::Click);
        assert_eq!(
            request.corpse,
            Some(wire::encode_target_handle(corpse_handle))
        );
    } else {
        let request =
            wire::decode_quick_loot_request(&command.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(command.capability, wire::CAPABILITY_QUICK_LOOT_V1);
        assert_eq!(command.command_type, wire::COMMAND_TYPE_QUICK_LOOT);
        assert_eq!(request.action, wire::QuickLootAction::Click);
        assert_eq!(request.corpse, Some(id));
    }
    // A second click while the server handles the first still belongs to looting.
    assert!(play.loot_click(
        &link,
        tile,
        true,
        Some(oteryn_input_actions::Modifier::Shift), crate::play::MouseScheme::Regular
    ));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn loot_click_finds_the_corpse_under_a_creature() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
    let (link, _commands, outbox) = play_channel();
    let mut play = view()?;
    let mut preferences = play.preferences().clone();
    preferences.gameplay.loot_click = 2;
    play.set_preferences(preferences)?;
    crate::play::mailbox::lock(&link.mailbox).discovery.loot.selected = true;
    let tile = play.scene().view().origin();
    let floor = play.satellite_player().2;
    let row = |number: u8, kind| WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind,
        entity: EntityRef {
            identity: [1, 144, 0, 0, 0, 0, 112, 0, 128, 0, 0, 0, 0, 0, 0, number],
            generation: 0,
        },
        position: ActorPosition {
            x: tile.x,
            y: tile.y,
            floor,
        },
        detail: EntityDetail::Object {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: None,
        },
    };
    outbox.entities(vec![row(1, EntityKind::Corpse), row(2, EntityKind::Creature)]);
    play.tick(&link).map_err(|_| "tick")?;
    assert!(play.loot_click(&link, tile, true, Some(oteryn_input_actions::Modifier::Shift), crate::play::MouseScheme::Regular));
    Ok(())
}

#[test]
fn stow_prompt_defaults_on_for_old_files_and_round_trips_off()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::ReferencePreferences;
    let mut old = serde_json::to_value(ReferencePreferences::default())?;
    old["gameplay"]
        .as_object_mut()
        .ok_or("gameplay")?
        .remove("confirm_stow_container");
    let mut loaded: ReferencePreferences = serde_json::from_value(old)?;
    assert!(loaded.gameplay.confirm_stow_container);
    loaded.gameplay.confirm_stow_container = false;
    let saved: ReferencePreferences = serde_json::from_value(serde_json::to_value(&loaded)?)?;
    assert!(!saved.gameplay.confirm_stow_container);
    Ok(())
}

#[test]
fn the_later_options_default_on_for_old_files_and_round_trip_off()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::ReferencePreferences;
    let mut old = serde_json::to_value(ReferencePreferences::default())?;
    for (group, field) in [
        ("gameplay", "confirm_managed_move"),
        ("game_window", "potion_messages"),
        ("audio", "local_chat"),
    ] {
        let group = old[group].as_object_mut().ok_or(group)?;
        assert!(group.remove(field).is_some(), "{field}");
    }
    let mut loaded: ReferencePreferences = serde_json::from_value(old)?;
    assert_eq!(loaded, ReferencePreferences::default());
    loaded.gameplay.confirm_managed_move = false;
    loaded.game_window.potion_messages = false;
    loaded.audio.local_chat = false;
    let saved: ReferencePreferences = serde_json::from_value(serde_json::to_value(&loaded)?)?;
    assert_eq!(saved, loaded);
    Ok(())
}

/// Walking stops the chase with a command that names every mode; it must not undo a newer one.
#[test]
fn a_walk_keeps_the_secure_mode_that_waits_for_its_answer() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::combat_input::{CombatCommand, PlayCommand};
    use oteryn_session::{ActorCombatState, ChaseMode, FightModes};
    let (link, mut commands, outbox) = crate::play::play_channel();
    let modes = FightModes {
        chase: ChaseMode::Chase,
        secure: true,
        ..FightModes::DEFAULT
    };
    outbox.battle_publish(
        Some(ActorCombatState {
            target: Some(oteryn_session::EntityRef {
                identity: [7; 16],
                generation: 1,
            }),
            modes,
            in_fight: true,
        }),
        Some(0),
        &[],
    );
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.properties.pvp_expert.selected = true;
        mailbox.properties.pvp_expert.fields = [
            (modes.fight_mode as u32).to_string(),
            (modes.chase as u32).to_string(),
            "0".into(),
            "0".into(),
        ];
    }
    link.pvp_expert_request(oteryn_client_ui::pvp_expert::Intent::Apply);
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
    let mut play = view()?;
    play.arrow(crate::input::StepDir::North);
    play.tick(&link).map_err(|_| "tick failed")?;
    let PlayCommand::Combat(CombatCommand::Modes(sent)) = commands.try_recv()? else {
        return Err("the walk did not stop the chase".into());
    };
    assert_eq!(
        sent,
        FightModes {
            chase: ChaseMode::Stand,
            secure: false,
            ..modes
        }
    );
    assert_eq!(
        link.battle_panel().combat.map(|combat| combat.modes.chase),
        Some(ChaseMode::Stand),
        "the next mode button would bring the chase back"
    );
    Ok(())
}
