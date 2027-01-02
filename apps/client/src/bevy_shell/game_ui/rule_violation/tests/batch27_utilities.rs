//! Every utility action that a player can bind to a key, in the whole client: silent while he
//! types in a text field of a window, and with its effect in the game.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::hud_panes::{SidebarWidgets, Widget},
    },
    combat_input::PlayCommand,
    play::{CustomAction, PlayLink, UtilityAction, feature_0007_chat::protocol::bevy_chat_fixture},
};
use bevy::window::{PrimaryWindow, WindowMode};
use oteryn_client_ui::chat::ComposerMode;
use oteryn_session::{ActorPosition, ChatLine, ChatRoom, ChatRoomSet, ChatSpeaker, ChatSpeechMode};

const KEY: &str = "CTRL+SHIFT+F9";

fn comment(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == 4).then_some(entity))
}

/// The client in the game with the action on the key, and with all that the actions work on:
/// a chat line, the Help channel, two conversations, a second preset and the server's features.
fn client(action: UtilityAction) -> TestResult<Client> {
    let mut client = Client::new(SIZES[0], |owner, outbox| {
        let mut preferences = owner.settings.preferences.clone();
        preferences.add_hotkey_profile("Zeta")?;
        preferences.custom_hotkeys.remove(KEY);
        preferences.assign_custom_hotkey(KEY, CustomAction::Utility { action })?;
        owner.settings.apply(preferences);
        let mut rooms = ChatRoomSet::default();
        rooms.insert(ChatRoom::Help);
        bevy_chat_fixture(
            outbox,
            rooms,
            vec![ChatLine::Local {
                speaker: ChatSpeaker {
                    identity: [1; 16],
                    generation: std::num::NonZeroU64::MIN,
                },
                speaker_name: "Bandit".into(),
                mode: ChatSpeechMode::Say,
                text: "hi".into(),
                position: ActorPosition {
                    x: 101,
                    y: 100,
                    floor: 7,
                },
            }],
        );
        outbox.bevy_report_selected(true);
        outbox.bevy_quick_loot_selected(true);
        outbox.bevy_prey_initialize(true);
        PlayLink::bevy_manual_sort_fixture(outbox, true);
        Ok(())
    })?;
    let link = client.link()?;
    for name in ["Bryn", "Ana"] {
        assert!(link.chat_open_conversation(name));
    }
    // With the chat on, the overlay key belongs to the chat input.
    link.chat_set_mode(ComposerMode::Off);
    for _ in 0..5 {
        client.app.update();
    }
    client.drain();
    Ok(client)
}

fn sent(client: &mut Client, wanted: impl Fn(&PlayCommand) -> bool) -> bool {
    let mut found = false;
    while let Ok(command) = client.commands.try_recv() {
        found |= wanted(&command);
    }
    found
}

fn sidebar(app: &App, widget: Widget) -> bool {
    app.world()
        .resource::<SidebarWidgets>()
        .entry(widget)
        .is_some_and(|entry| entry.open)
}

/// The part of the client that the action changes. A new action does not compile without one.
fn seen(client: &mut Client, action: UtilityAction) -> TestResult<String> {
    let channel = |client: &Client| -> TestResult<String> {
        let current = client.link()?.chat_panel().console.current;
        Ok(current.map_or_else(|| "Local Chat".into(), |tab| tab.label()))
    };
    let owner = client.app.world().non_send::<HostOwner>();
    let preferences = &owner.settings.preferences;
    let on = match action {
        UtilityAction::ToggleCreatureHuds => preferences.creature_bars,
        UtilityAction::ToggleFpsLagIndicator => {
            let shown = preferences.render_performance();
            shown.show_fps && shown.show_latency
        }
        UtilityAction::ToggleDiagnosticsOverlay => preferences.diagnostics.overlay,
        UtilityAction::ToggleSound => preferences.audio.muted,
        UtilityAction::ToggleFullscreen => {
            let world = client.app.world_mut();
            let mut window = world.query_filtered::<&Window, With<PrimaryWindow>>();
            window.single(world)?.mode != WindowMode::Windowed
        }
        UtilityAction::NextHotkeyPreset => {
            return Ok(preferences.hotkey_contexts.selected.clone());
        }
        UtilityAction::ClearOldestMessage => sent(client, |command| {
            matches!(command, PlayCommand::ChatClearOldest)
        }),
        UtilityAction::ShowIgnoreList => client
            .link()?
            .chat_panel()
            .feedback
            .is_some_and(|text| text.contains("Blacklist")),
        UtilityAction::ToggleServerMessages => {
            client.link()?.chat_panel().console.show_server_messages
        }
        UtilityAction::ChangeCharacter => {
            sent(client, |command| matches!(command, PlayCommand::Logout))
        }
        UtilityAction::BugReport => client.link()?.player_report_panel().bug.open,
        UtilityAction::QuickLootArea => sent(
            client,
            |command| matches!(command, PlayCommand::ServerMechanic(sent) if sent.capability == 98),
        ),
        UtilityAction::CloseCurrentChannel => {
            let console = client.link()?.chat_panel().console;
            return Ok(console.tab_labels().join(", "));
        }
        UtilityAction::NextChannel
        | UtilityAction::PreviousChannel
        | UtilityAction::OpenHelpChannel => return channel(client),
        UtilityAction::OpenChannelList => client.link()?.chat_panel().console.dialog.open,
        UtilityAction::ToggleLensHelp => client.link()?.lens_active(),
        UtilityAction::ShowPrey => client.link()?.prey_panel().open,
        UtilityAction::ToggleVipWidget => {
            preferences.panel_visible("vip") || client.link()?.vip_is_open()
        }
        UtilityAction::ToggleSkillsWidget => sidebar(&client.app, Widget::Skills),
        UtilityAction::ShowOptionsHotkeys => owner.hotkey_options > 0 && owner.modal_active(),
        UtilityAction::ToggleManualSortMode => client.link()?.container_manual_sort_active(),
    };
    Ok(on.to_string())
}

/// What the client shows after the key, where another change would be wrong too.
fn wanted(action: UtilityAction) -> Option<&'static str> {
    match action {
        UtilityAction::NextHotkeyPreset
        | UtilityAction::ToggleCreatureHuds
        | UtilityAction::ToggleFpsLagIndicator
        | UtilityAction::ToggleDiagnosticsOverlay
        | UtilityAction::ToggleSound
        | UtilityAction::ToggleFullscreen
        | UtilityAction::ToggleServerMessages
        | UtilityAction::ToggleVipWidget
        | UtilityAction::ToggleSkillsWidget => None,
        UtilityAction::CloseCurrentChannel => Some("Local Chat, Help, Loot, Server Log, NPC, Bryn"),
        UtilityAction::NextChannel => Some("Local Chat"),
        UtilityAction::PreviousChannel => Some("Bryn"),
        UtilityAction::OpenHelpChannel => Some("Help"),
        _ => Some("true"),
    }
}

fn check(action: UtilityAction) -> TestResult {
    let mut client = client(action)?;
    let before = seen(&mut client, action)?;

    client.link()?.rule_violation_open("Other Player");
    client.option_type("the comment", comment, "spam")?;
    client.press_chord(KEY)?;
    for _ in 0..10 {
        client.app.update();
    }
    let typing = seen(&mut client, action)?;
    if typing != before {
        return Err(format!("fires while the player types: {before} -> {typing}").into());
    }

    client.link()?.rule_violation_close();
    client.wait("the closed report", |app| comment(app).is_none())?;
    client.app.world_mut().resource_mut::<InputFocus>().clear();
    client.app.update();
    client.press_chord(KEY)?;
    let mut after = seen(&mut client, action)?;
    for _ in 0..60 {
        if after != before {
            break;
        }
        client.app.update();
        after = seen(&mut client, action)?;
    }
    if after == before || wanted(action).is_some_and(|wanted| wanted != after) {
        return Err(format!("the key changes {before} to {after}").into());
    }
    Ok(())
}

fn check_all(actions: &'static [UtilityAction]) -> TestResult {
    scenario(move || {
        for action in actions {
            check(*action).map_err(|error| format!("{action:?}: {error}"))?;
        }
        Ok(())
    })
}

const ALL: &[UtilityAction] = &UtilityAction::ALL;

#[test]
fn the_first_utility_keys_act_in_the_game_and_never_while_typing() -> TestResult {
    check_all(&ALL[..8])
}

#[test]
fn the_middle_utility_keys_act_in_the_game_and_never_while_typing() -> TestResult {
    check_all(&ALL[8..16])
}

#[test]
fn the_last_utility_keys_act_in_the_game_and_never_while_typing() -> TestResult {
    check_all(&ALL[16..])
}
