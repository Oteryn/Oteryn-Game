//! Every default key that opens no window, pressed in the whole client, does its own work: the
//! steps, the chat, the loot, the spells of the first bar and the talk with an NPC.
use super::{batch26_default_keys::defaults, *};
use crate::{
    bevy_shell::click_harness::{actor, show_actors},
    combat_input::CombatCommand,
    input::StepDir,
    play::preference_bindings,
};
use bevy::input_focus::InputFocus;
use oteryn_client_runtime::spell::ACTION_BAR_SLOTS;
use oteryn_client_ui::chat::{ComposerMode, ConsoleTab};
use oteryn_session::{EntityKind, EntityRef};

const SPELLS: [u32; 4] = [71, 72, 73, 74];

/// What a key has to do.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    Step(StepDir),
    Logout,
    OpensChat,
    SelectsLocalChat,
    TurnsChatOn,
    LootsNearby,
    Casts(u32),
    GreetsNpc,
    Mutes,
    Quieter,
    Louder,
    OpensTrade,
    /// Another test of the whole client presses this key; the text names it.
    Tested(&'static str),
}

/// A new default key without a window needs its effect here before the guard below passes.
fn effect(id: &str) -> Option<Does> {
    use StepDir::{East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West};
    Some(match id {
        "0003-npc-service-open" => Does::GreetsNpc,
        "0007-chat-default-channel" => Does::SelectsLocalChat,
        "0007-chat-keybindings" => Does::OpensChat,
        "0007-chat-temporary-on" => Does::TurnsChatOn,
        "0013-paced-movement-keypad-east" | "0013-paced-movement-move-east" => Does::Step(East),
        "0013-paced-movement-keypad-north" | "0013-paced-movement-move-north" => Does::Step(North),
        "0013-paced-movement-keypad-south" | "0013-paced-movement-move-south" => Does::Step(South),
        "0013-paced-movement-keypad-west" | "0013-paced-movement-move-west" => Does::Step(West),
        "0021-logout-logout-l" | "0021-logout-logout-q" => Does::Logout,
        "0098-quick-loot-nearby" => Does::LootsNearby,
        "0371-diagonal-movement-move-northeast" => Does::Step(NorthEast),
        "0371-diagonal-movement-move-northwest" => Does::Step(NorthWest),
        "0371-diagonal-movement-move-southeast" => Does::Step(SouthEast),
        "0371-diagonal-movement-move-southwest" => Does::Step(SouthWest),
        "local-spell-action-bar-spell-1" => Does::Casts(SPELLS[0]),
        "local-spell-action-bar-spell-2" => Does::Casts(SPELLS[1]),
        "local-spell-action-bar-spell-3" => Does::Casts(SPELLS[2]),
        "local-spell-action-bar-spell-4" => Does::Casts(SPELLS[3]),
        "0014-container-tree-ground-open" => Does::Tested("controls/tests.rs"),
        "0060-player-trade-open" => Does::OpensTrade,
        "0087-pvp-expert-open" => Does::Tested("hud/tests/pvp_pointer.rs"),
        "local-minimap-create-mark" => Does::Tested("minimap/tests/batch33_mark_editor.rs"),
        "local-minimap-editor-open" => Does::Tested("minimap/marker_editor_tests.rs"),
        "audio-down" => Does::Quieter,
        "audio-mute" => Does::Mutes,
        "audio-up" => Does::Louder,
        _ => return None,
    })
}

fn game() -> TestResult<Client> {
    let mut client = Client::new(SIZES[1], |owner, outbox| {
        let npc = actor(
            EntityKind::Npc,
            EntityRef {
                identity: [9; 16],
                generation: 1,
            },
            "Norma",
            [102, 100],
        );
        show_actors(owner, vec![npc])?;
        let mut preferences = owner.settings.preferences.clone();
        preferences.audio.master_volume = 50;
        owner.settings.apply(preferences.clone());
        outbox.bevy_npc_dialogue_supported();
        outbox.bevy_quick_loot_selected(true);
        outbox.bevy_trade_initialize(None);
        outbox.bevy_diagonal_movement_selected(true);
        let play = owner.play.as_mut().ok_or("play")?;
        play.view
            .set_preferences(preferences)
            .map_err(|_| "the settings are refused")?;
        play.view
            .bevy_select_actor(oteryn_renderer::TileCoord::new(102, 100))
            .map_err(|_| "the NPC is not selected")?;
        if !play
            .link
            .spell_bar_bind(&SPELLS.map(|spell| spell.to_string()))
        {
            return Err("the spells are not on the bar".into());
        }
        Ok(())
    })?;
    client.app.world_mut().resource_mut::<InputFocus>().clear();
    client.app.update();
    client.drain();
    Ok(client)
}

/// The sound as the game and the options have it.
fn sound(client: &Client) -> TestResult<(bool, u8)> {
    let owner = client.app.world().non_send::<HostOwner>();
    let audio = &owner.play.as_ref().ok_or("play")?.view.preferences().audio;
    Ok((audio.muted, audio.master_volume))
}

/// Presses the key that the player gave to `id`, or its default key.
fn does_its_own(id: &str, chord: &str, does: Does) -> TestResult {
    let mut client = game()?;
    let before = sound(&client)?;
    let link = client.link()?;
    match does {
        Does::SelectsLocalChat => {
            link.chat_console_tab(ConsoleTab::Guild);
        }
        // The keypad writes numbers while the chat is on.
        _ if does == Does::TurnsChatOn || chord.starts_with("NUMPAD") => {
            link.chat_set_mode(ComposerMode::Off);
            client.app.world_mut().resource_mut::<InputFocus>().clear();
            client.wait("the chat to let go of the keyboard", |app| {
                app.world().resource::<InputFocus>().get().is_none()
            })?;
        }
        _ => {}
    }
    if chord.is_empty() {
        client.press_own_key(id)?;
    } else {
        client.press_chord(chord)?;
    }
    if matches!(does, Does::Mutes | Does::Quieter | Does::Louder) {
        let after = sound(&client)?;
        let done = match does {
            Does::Mutes => after == (!before.0, before.1),
            Does::Quieter => after.1 < before.1,
            _ => after.1 > before.1,
        };
        return if done {
            Ok(())
        } else {
            Err(format!("the sound went from {before:?} to {after:?}").into())
        };
    }
    if let Does::Step(wanted) = does {
        let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
        let step = owner.play.as_mut().ok_or("play")?.view.next_step();
        return if step == Some(wanted) {
            Ok(())
        } else {
            Err(format!("the step is {step:?}").into())
        };
    }
    if matches!(
        does,
        Does::OpensChat | Does::SelectsLocalChat | Does::TurnsChatOn
    ) {
        let chat = client.link()?.chat_panel();
        let done = match does {
            Does::OpensChat => chat.open,
            Does::SelectsLocalChat => chat.open && chat.console.tab == ConsoleTab::All,
            _ => chat.open && chat.console.mode == ComposerMode::On,
        };
        return if done {
            Ok(())
        } else {
            Err("the chat did not follow".into())
        };
    }
    if does == Does::OpensTrade {
        return client.wait("the trade window", |app| {
            let world = app.world_mut();
            let mut parts = world.query::<&crate::bevy_shell::game_ui::trade::Action>();
            parts.iter(world).count() > 0
        });
    }
    client.command("effect of the key", |command| {
        match (does, command) {
            (Does::Logout, PlayCommand::Logout) | (Does::GreetsNpc, PlayCommand::NpcTalk(_)) => {
                true
            }
            (Does::LootsNearby, PlayCommand::ServerMechanic(sent)) => sent.capability == 98,
            (Does::Casts(spell), PlayCommand::Combat(CombatCommand::Cast(sent))) => {
                sent.get() == spell
            }
            _ => false,
        }
        .then_some(())
    })
}

#[test]
fn every_default_key_without_a_window_does_its_own_work() -> TestResult {
    scenario(|| {
        let mut faults = Vec::new();
        let mut pressed = 0;
        for (id, chord) in defaults()? {
            if batch26_default_keys::window_of(id).is_some() {
                continue;
            }
            let fault = match effect(id) {
                None => "no test knows what it does".into(),
                Some(Does::Tested(_)) => continue,
                Some(does) => {
                    pressed += 1;
                    match does_its_own(id, chord, does) {
                        Ok(()) => continue,
                        Err(error) => format!("{does:?}: {error}"),
                    }
                }
            };
            faults.push(format!("{id} ({chord}): {fault}"));
        }
        assert!(pressed >= 20, "only {pressed} keys were pressed");
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}

/// The actions that have no key until the player gives them one.
#[test]
fn every_key_of_the_players_own_choice_does_its_work() -> TestResult {
    scenario(|| {
        let mut faults = Vec::new();
        let mut pressed = 0;
        let rows = preference_bindings().map_err(|error| format!("{error:?}"))?;
        for row in rows {
            // `batch27_utilities.rs` presses the utility actions.
            // The options do not offer the key of the typing sign: it opens nothing.
            // The test below presses the slots of the action bars.
            if !row.default_chord.is_empty()
                || row.utility_default().is_some()
                || row.is_extra_action_bar_slot()
                || row.id == "0233-player-typing-open"
            {
                continue;
            }
            pressed += 1;
            let result = match effect(row.id) {
                Some(does) => does_its_own(row.id, "", does),
                None => opens_one_window(row.id),
            };
            if let Err(error) = result {
                faults.push(format!("{}: {error}", row.id));
            }
        }
        assert!(pressed >= 15, "only {pressed} keys were pressed");
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}

/// The first and the last slot of each of the nine action bars casts with a key of its own.
#[test]
fn every_action_bar_answers_to_its_keys() -> TestResult {
    const BAR: usize = 50;
    scenario(|| {
        let slots: Vec<_> = (BAR..=ACTION_BAR_SLOTS)
            .step_by(BAR)
            .flat_map(|last| [last - BAR + 1, last])
            .collect();
        assert_eq!(slots.len(), 18);
        let mut faults = Vec::new();
        for slot in slots {
            let mut client = game()?;
            let mut spells = vec![String::new(); ACTION_BAR_SLOTS];
            spells[slot - 1] = SPELLS[0].to_string();
            if !client.link()?.spell_bar_bind(&spells) {
                return Err(format!("slot {slot} takes no spell").into());
            }
            client.press_own_key(&format!("local-spell-action-bar-spell-{slot}"))?;
            let cast = client.command("the spell of the slot", |command| {
                matches!(command, PlayCommand::Combat(CombatCommand::Cast(sent)) if sent.get() == SPELLS[0])
                    .then_some(())
            });
            if let Err(error) = cast {
                faults.push(format!("slot {slot}: {error}"));
            }
        }
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}

/// The window of a key that the player has to choose himself.
fn own_window(id: &str) -> Option<&'static str> {
    Some(match id {
        "0009-highscores-open" => "highscores",
        "0043-vip-open" => "vip",
        "0063-market-open" => "shell.market",
        "0140-prey-open" => "prey",
        "0147-exiva-settings-open" => "Exiva permissions",
        "0225-boss-difficulty-open" => "Boss difficulty",
        "0274-loyalty-skills-open" => "shell.skills",
        _ => return batch26_default_keys::window_of(id),
    })
}

fn opens_one_window(id: &str) -> TestResult {
    let mut client = game()?;
    let before = batch26_default_keys::opened(&mut client.app);
    client.press_own_key(id)?;
    for _ in 0..30 {
        client.app.update();
    }
    let after = batch26_default_keys::opened(&mut client.app);
    let changed: Vec<_> = after.symmetric_difference(&before).copied().collect();
    if changed.len() == 1 && own_window(id) == changed.first().copied() {
        Ok(())
    } else {
        Err(format!("changed {changed:?}, expected {:?}", own_window(id)).into())
    }
}
