//! S115: every registered default key, pressed in the whole client, opens its window and no
//! other. The loop runs over the registration table, so a new key needs its window in
//! `window_of` before this passes.
use super::{batch26_every_button::windows, *};
use crate::{
    bevy_shell::{
        click_harness::{options_page::named, player_keys::PlayerKey},
        input::ChatComposer,
    },
    play::{FeatureForm, feature_0007_chat::protocol::bevy_chat_fixture, preference_bindings},
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    input_focus::InputFocus,
};
use oteryn_session::ChatRoomSet;
use std::collections::BTreeSet;

const PARTS: usize = 6;
/// The frames in which a second window could still follow the first one.
const AFTER: usize = 5;

/// Keys that act on the game, the chat, the sound or the map and open no window.
const NO_WINDOW: &[&str] = &[
    // Talks to the selected NPC; here nobody is selected.
    "0003-npc-service-open",
    "0007-chat-",
    "0013-paced-movement-",
    // `controls/tests.rs` opens the selected container of the ground with this key.
    "0014-container-tree-ground-open",
    // `hud/tests/pvp_pointer.rs` follows the expert controls of a session that has them.
    // Logs out at once, as OTClient's key does; `pointer_tests.rs` follows the command.
    "0021-logout-logout-",
    "0087-pvp-expert-open",
    "0098-quick-loot-nearby",
    "0371-diagonal-movement-",
    "audio-",
    // `minimap/marker_editor_tests.rs` follows the editor these keys open.
    "local-minimap-create-mark",
    "local-minimap-editor-open",
    "local-spell-action-bar-spell-",
];

/// The window a key names: the title of a form, or the name `opened` gives it.
pub(super) fn window_of(id: &str) -> Option<&'static str> {
    Some(match id {
        "0008-achievement-notices-open" => "Achievement Notices — Ctrl+Shift+M",
        "0010-analyser-open" => "analyser report",
        "0016-quest-log-open" => "shell.quests",
        "0016-quest-log-tracker-open" => "tibia.quest_tracker",
        "0017-battle-toggle" => "battle",
        "0025-appearance-open" => "outfit",
        "0031-tutorial-notices-open" => "shell.notices",
        "0037-depot-open" => "shell.depot",
        "0039-timed-item-open" => "Timed items",
        "0040-guild-open" => "Guild",
        "0042-party-open" => "shell.party",
        "0053-world-event-open" => "World events",
        "0054-training-open" => "Training",
        "0055-guild-bank-open" => "Guild bank",
        "0057-cyclopedia-map-open" => "shell.cyclopedia_map",
        "0059-house-move-out-open" => "House move-out",
        "0062-stash-open" => "stash",
        "0063-coin-market-open" => "coin market",
        "0067-bestiary-charm-progression-open" => "bestiary",
        "0068-imbue-open" => "imbuing",
        "0068-imbue-tracker-open" => "tibia.imbuement_tracker",
        "0072-task-board-open" | "0072-task-board-soulseals" => "tasks",
        "0076-player-report-open" => "report",
        "0086-house-transfer-open" => "House transfer",
        "0097-character-info-open" => "Character information",
        "0097-character-info-titles-open" => "Character titles — Ctrl+Alt+Shift+Y",
        "0098-quick-loot-open" => "shell.loot",
        "0099-guildhall-open" => "Guildhall leadership",
        "0103-guild-war-open" => "Guild wars",
        "0115-mail-open" => "Writing and mail",
        "0117-boss-encounter-cooldowns-open" => FeatureForm::COOLDOWN_TRACKER_TITLE,
        "0117-boss-encounter-open" => "bosstiary",
        "0132-inspection-open" => "shell.inspection",
        "0134-party-skull-open" => "shell.unjustified_points",
        "0146-container-sort-open" => "Container Sort",
        "0148-wheel-allocation-open" => "wheel",
        "0149-raid-schedule-open" => "Raid schedule",
        "0150-house-podium-open" => "House podium",
        "0151-daily-boost-open" => "Daily boost (Ctrl+Alt+Shift+D)",
        "0152-item-forge-open" => "forge",
        "0153-depot-search-open" => "Depot Search",
        // The purchases are a page of the Store.
        "0154-store-open" | "0285-store-purchase-history-open" => "Store",
        "0165-hireling-open" => "Banker Hireling",
        "0168-animus-mastery-open" => "Animus Mastery — Ctrl+Alt+Shift+A",
        "0170-arena-open" => "Arenas — Ctrl+Shift+Z",
        "0179-hotkey-equip-open" => "Item hotkeys — Ctrl+Shift+E",
        "0182-daily-reward-open" => "rewards",
        "0195-weapon-proficiency-open" => "proficiency",
        "0197-cyclopedia-tracker-open" => "Cyclopedia tracker",
        "0199-blessings-open" => "blessings",
        "0199-cyclopedia-character-open" => "cyclopedia",
        "0207-house-furniture-wrap-open" => "House furniture",
        "0224-boss-rewards-open" => "Boss rewards",
        "0230-browse-field-open" => "Browse Field",
        "0232-team-finder-members-open" => "shell.social",
        "0240-chat-party-room-open" => "Party Chat",
        "0258-vip-presence-open" => "vip",
        "0259-chat-public-channels-open" => "Public Channels",
        "0276-condition-status-open" => "Conditions — Ctrl+Alt+Shift+C",
        "0277-rest-status-open" => "Rest and stamina",
        "0278-battle-instinct-status-open" => "Battle Instinct — Ctrl+Alt+Shift+B",
        "0279-skill-progress-open" => "shell.skills",
        "0280-party-effects-open" => "Party effects — Ctrl+Alt+Shift+P",
        "0287-actor-spell-catalog-open" | "0287-actor-spell-catalog-toggle" => "spellbook",
        "0290-cast-control-open" => "Cast settings",
        "0291-cast-chat-open" => "Live cast chat",
        "0330-staff-tools-open" => "Staff authorized actions",
        "0381-potion-durations-open" => "Potion durations — Ctrl+Alt+Shift+T",
        "0384-mechanics-status-open" => "Character effects — Ctrl+Alt+Shift+U",
        "0445-house-furniture-rotation-open" => "Rotate house furniture",
        "local-account-achievements-keybindings" => "Account achievements — Ctrl+Shift+A",
        // The key shows and hides the bars, which stand on the screen from the start.
        "local-spell-action-bar-open" => "bars",
        "local-reference-preferences-open" => "Options",
        _ => return None,
    })
}

/// Every window that is open: the toolbar's, the forms and those only a key opens.
pub(super) fn opened(app: &mut App) -> BTreeSet<&'static str> {
    let mut open: BTreeSet<_> = windows(app)
        .into_iter()
        // A form counts once, under its title and not under the name of its button.
        .filter(|(id, _)| {
            FeatureForm::of_button(id).is_none()
                || matches!(*id, "premium" | "private" | "tibia.friends")
        })
        .filter_map(|(id, open)| open.then_some(id))
        .collect();
    for tool in ["Browse Field", "Container Sort", "Depot Search"] {
        if named(app, tool).is_some() {
            open.insert(tool);
        }
    }
    let owner = app.world().non_send::<HostOwner>();
    if owner.dialogs.active() {
        open.insert("logout");
    } else if owner.modal_active() {
        open.insert("Options");
    }
    let Some(play) = &owner.play else {
        return open;
    };
    let link = &play.link;
    if link.blessings_panel().open {
        open.insert("blessings");
    }
    // The button of the spells opens the list beside the game, the keys the whole spellbook.
    if link.spellbook_window_open() {
        open.insert("spellbook");
    }
    if link.market_panel().coins.open {
        open.insert("coin market");
    }
    for form in FeatureForm::all() {
        let title = form.title(link);
        // The toolbar's own names stand for these.
        let named = ["Account Friends", "Oteryn Premium", "Private channels"]
            .iter()
            .any(|start| title.starts_with(start));
        if !named && link.feature_form_view(*form).open {
            open.insert(title);
        }
    }
    open
}

const LETTERS: [KeyCode; 26] = [
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];

/// Presses the chord on both ways a key reaches the client: the game's router, and for a letter
/// with its modifiers held, the messages the windows read.
fn press(client: &mut Client, chord: &str) -> TestResult {
    let (held, last) = chord.rsplit_once('+').unwrap_or(("", chord));
    let modifiers: Vec<_> = held
        .split('+')
        .filter_map(|part| match part {
            "CTRL" => Some((KeyCode::ControlLeft, Key::Control)),
            "SHIFT" => Some((KeyCode::ShiftLeft, Key::Shift)),
            "ALT" => Some((KeyCode::AltLeft, Key::Alt)),
            _ => None,
        })
        .collect();
    let letter = match last.as_bytes() {
        [byte @ b'A'..=b'Z'] => LETTERS.get(usize::from(*byte - b'A')).copied(),
        _ => None,
    };
    for (code, key) in &modifiers {
        client.key(*code, key.clone(), ButtonState::Pressed)?;
    }
    client.press_chord(chord)?;
    if let Some(code) = letter {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            client.key(code, Key::Character(last.to_lowercase().into()), state)?;
        }
    }
    for (code, key) in modifiers {
        client.key(code, key, ButtonState::Released)?;
    }
    Ok(())
}

/// The registered keys and the chords they have on a fresh profile.
pub(super) fn defaults() -> TestResult<Vec<(&'static str, &'static str)>> {
    Ok(preference_bindings()
        .map_err(|error| format!("{error:?}"))?
        .into_iter()
        .map(|binding| (binding.id, binding.default_chord))
        .filter(|(_, chord)| !chord.is_empty() && !chord.starts_with("MOUSE"))
        .collect())
}

fn game() -> TestResult<Client> {
    Client::new(SIZES[1], |_, outbox| {
        bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
        outbox.bevy_report_selected(true);
        outbox.bevy_market_initialize(true);
        Ok(())
    })
}

/// Presses one default key in a new client.
fn opens_its_own(id: &str, chord: &str) -> TestResult {
    let mut client = game()?;
    if edits(chord) {
        // The chat field keeps these keys while the chat is on; Escape turns it off.
        client.player_key(PlayerKey::ESCAPE)?;
        client.wait("the keyboard back with the game", |app| {
            app.world().resource::<InputFocus>().get().is_none()
        })?;
    } else {
        client.app.world_mut().resource_mut::<InputFocus>().clear();
    }
    let wanted = window_of(id);
    if let Some(window) = wanted
        && opened(&mut client.app).contains(window)
    {
        // The battle list, the action bars and the skills stand on the screen from the start;
        // a key puts them away first. The skill progress key only opens; Alt+S does both.
        client.press_chord(if window == "shell.skills" {
            "ALT+S"
        } else {
            chord
        })?;
        client.wait("the window to close", |app| !opened(app).contains(window))?;
    }
    let before = opened(&mut client.app);
    if let Some(window) = wanted
        && before.contains(window)
    {
        return Err(format!("{window} is open before the key").into());
    }
    press(&mut client, chord)?;
    let opens = if let Some(window) = wanted {
        client
            .wait("its window to open", |app| opened(app).contains(window))
            .is_ok()
    } else {
        NO_WINDOW.iter().any(|start| id.starts_with(start))
    };
    for _ in 0..AFTER {
        client.app.update();
    }
    let after = opened(&mut client.app);
    let changed: Vec<_> = after.symmetric_difference(&before).copied().collect();
    if !opens || changed != wanted.into_iter().collect::<Vec<_>>() {
        return Err(format!("changed {changed:?}, expected {wanted:?}").into());
    }
    Ok(())
}

fn part(part: usize) -> TestResult {
    scenario(move || {
        let faults: Vec<String> = defaults()?
            .into_iter()
            .skip(part)
            .step_by(PARTS)
            .filter_map(|(id, chord)| {
                let fault = opens_its_own(id, chord).err()?;
                Some(format!("{id} ({chord}): {fault}"))
            })
            .collect();
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}

#[test]
fn every_default_key_opens_its_own_window_part_1_of_6() -> TestResult {
    part(0)
}

#[test]
fn every_default_key_opens_its_own_window_part_2_of_6() -> TestResult {
    part(1)
}

#[test]
fn every_default_key_opens_its_own_window_part_3_of_6() -> TestResult {
    part(2)
}

#[test]
fn every_default_key_opens_its_own_window_part_4_of_6() -> TestResult {
    part(3)
}

#[test]
fn every_default_key_opens_its_own_window_part_5_of_6() -> TestResult {
    part(4)
}

#[test]
fn every_default_key_opens_its_own_window_part_6_of_6() -> TestResult {
    part(5)
}

fn chat_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(
            Entity,
            &ComputedNode,
            &InheritedVisibility,
            &bevy::text::TextReadWriteMode,
        ), With<ChatComposer>>()
        .iter(world)
        .find_map(|(entity, node, visible, mode)| {
            // The chat lines are read-only fields.
            (*mode == bevy::text::TextReadWriteMode::Editable
                && visible.get()
                && node.size().cmpgt(Vec2::ZERO).all())
            .then_some(entity)
        })
}

/// The chords the chat field of OTClient edits with (`uitextedit.cpp`, `onKeyPress`): Ctrl alone
/// and A, C, V or X. The other Ctrl and Alt chords stay hotkeys while the player writes.
fn edits(chord: &str) -> bool {
    ["CTRL+A", "CTRL+C", "CTRL+V", "CTRL+X"].contains(&chord)
}

#[test]
fn the_keys_of_the_chat_field_open_nothing_while_the_player_writes() -> TestResult {
    scenario(|| {
        let mut client = game()?;
        client.click("the chat field", chat_field)?;
        client.wait("the chat field to take the keyboard", |app| {
            let field = chat_field(app);
            field.is_some() && app.world().resource::<InputFocus>().get() == field
        })?;
        let before = opened(&mut client.app);
        let mut pressed = 0;
        for (id, chord) in defaults()? {
            if !edits(chord) {
                continue;
            }
            press(&mut client, chord)?;
            for _ in 0..AFTER {
                client.app.update();
            }
            let after = opened(&mut client.app);
            if after != before {
                return Err(format!("{id} ({chord}) opened {after:?} over {before:?}").into());
            }
            pressed += 1;
        }
        if pressed == 0 {
            return Err("no default key edits text".into());
        }
        Ok(())
    })
}
