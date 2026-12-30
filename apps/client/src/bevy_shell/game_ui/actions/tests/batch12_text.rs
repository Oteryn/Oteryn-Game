//! The player gives a slot a text to say, over the whole client on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult,
        player_keys::{PlayerKey, button_captioned},
        scenario,
    },
    game_ui::live_client_tests::Live,
};
use bevy::text::EditableText;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{self, ChatDisposition, ChatIntent, ChatIntentResult, ChatRoomSet, ChatSpeechMode},
};

const WORDS: &str = "utevo lux";

/// The editor below the "Text:" label of the assignment window.
fn text_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    let labels: Vec<(Entity, Entity)> = world
        .query::<(Entity, &Text, &ChildOf)>()
        .iter(world)
        .filter(|(_, text, _)| text.0 == "Text:")
        .map(|(label, _, parent)| (label, parent.parent()))
        .collect();
    labels.into_iter().find_map(|(label, parent)| {
        let siblings = world.get::<Children>(parent)?;
        let at = siblings.iter().position(|child| child == label)?;
        let frame = siblings.iter().nth(at + 1)?;
        world
            .get::<Children>(frame)?
            .iter()
            .find(|child| world.get::<EditableText>(*child).is_some())
    })
}

/// The server hears the words as the next command, says so and answers it.
fn said(live: &mut Live, id: u64) -> TestResult {
    let say = chat::encode_chat_intent(&ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text: WORDS.into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server
        .command(id, chat::COMMAND_TYPE_CHAT_INTENT, &say)?;
    let accepted = chat::encode_chat_intent_result(&ChatIntentResult {
        disposition: ChatDisposition::Ok,
        wait_seconds: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &accepted)?;
    live.client.wait("the answered line", |app| {
        Live::play(app).is_some_and(|play| !play.link.chat_panel().pending)
    })
}

/// OTClient's "Assign Text" with "Send automatically" (`game_actionbar`, `onExecuteAction`).
/// The first command of the session is the first press, so the assignment itself says nothing.
#[test]
fn a_text_assigned_to_a_slot_is_said_by_a_click_and_by_the_slot_key() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
            let mut live = Live::new(
                size,
                &[6, chat::CAPABILITY_CHAT_V1],
                &[DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &rooms,
                }],
            )?;
            live.client.wait("the chat", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_panel().selected)
            })?;
            let link = live.client.link()?;
            assert!(link.bar_gesture(BarGesture::Configure {
                bar: 0,
                dock: crate::play::BarDock::Bottom,
                enabled: true,
                locked: false,
            }));
            assert!(link.bind_action_key(1, "F5"));

            live.client
                .player_right_click("slot 2", |app| slot(app, 1).ok())?;
            live.client
                .click("Assign Text", |app| button_captioned(app, "Assign Text"))?;
            live.client.option_type("the text", text_field, WORDS)?;
            live.client.option_press("Send automatically", |app| {
                button_captioned(app, "Send automatically")
            })?;
            live.client
                .option_press("Ok", |app| button_captioned(app, "Ok"))?;
            live.client.wait("the editor closed", |app| {
                !app.world().resource::<editor::EditorState>().active()
            })?;

            live.client.click("slot 2", |app| slot(app, 1).ok())?;
            said(&mut live, 1)?;
            live.client.player_key(PlayerKey::F5)?;
            said(&mut live, 2)?;
        }
        Ok(())
    })
}
