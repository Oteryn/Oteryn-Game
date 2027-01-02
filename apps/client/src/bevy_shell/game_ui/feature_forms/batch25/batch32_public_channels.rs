//! The Public Channels window: opening, leaving and refused rooms, and a refused message.
use super::super::native::State;
use super::{button, fill, fits, pick, press, reads, row_reads, window};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::PlayerKey, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::chat::{
    COMMAND_TYPE_CHAT_INTENT, ChatDisposition, ChatIntent, ChatIntentResult, ChatRoom, ChatRoomSet,
    DELTA_TYPE_CHAT_ROOMS_V1, SNAPSHOT_TYPE_CHAT_V1, STATE_DOMAIN_CHAT, decode_chat_intent,
    encode_chat_intent, encode_chat_intent_result, encode_chat_rooms,
};
use oteryn_session::test_support::wire::DomainSnapshot;

/// Capability 259 requires capabilities 7 and 80.
const CAPABILITIES: [u32; 3] = [7, 80, 259];

/// `ChatRuntime::set_room` (`dispatch-core`, `chat_intent.rs`) refuses the room of a gamemaster,
/// and a muted speaker is told how long to wait.
fn answer(payload: &[u8]) -> Result<Answer, String> {
    let (disposition, wait_seconds) = match decode_chat_intent(payload).map_err(fault)? {
        ChatIntent::OpenRoom(ChatRoom::Gamemaster) => (ChatDisposition::NotAllowed, 0),
        ChatIntent::OpenRoom(_) | ChatIntent::CloseRoom(_) => (ChatDisposition::Ok, 0),
        ChatIntent::Room { .. } => (ChatDisposition::Muted, 5),
        other => return Err(format!("no room command: {other:?}")),
    };
    encode_chat_intent_result(&ChatIntentResult {
        disposition,
        wait_seconds,
    })
    .map(Answer::accept)
    .map_err(fault)
}

/// The next command must be this one.
fn asked(played: &mut Played, intent: &ChatIntent) -> TestResult {
    let expected = encode_chat_intent(intent).map_err(fault)?;
    assert_eq!(
        played.sent(COMMAND_TYPE_CHAT_INTENT)?,
        expected,
        "{intent:?}"
    );
    Ok(())
}

#[test]
fn rooms_open_and_close_from_the_list_and_a_refusal_is_shown() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let none = encode_chat_rooms(ChatRoomSet::default());
            let rooms = DomainSnapshot {
                domain_id: STATE_DOMAIN_CHAT,
                revision: 0,
                snapshot_type: SNAPSHOT_TYPE_CHAT_V1,
                payload: &none,
            };
            let mut played = Played::new(size, &CAPABILITIES, &[rooms], |kind, payload| {
                if kind != COMMAND_TYPE_CHAT_INTENT {
                    return Err("no chat command".into());
                }
                answer(payload)
            })?;
            played.client.wait("the rooms of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_public_panel().selected)
            })?;
            // The chat field copies with Ctrl+C while the chat is on; Escape turns it off.
            played.client.player_key(PlayerKey::ESCAPE)?;
            played
                .client
                .wait("the keyboard back with the game", |app| {
                    app.world()
                        .resource::<bevy::input_focus::InputFocus>()
                        .get()
                        .is_none()
                })?;
            played.client.press_chord("Ctrl+C")?;
            row_reads(&mut played.client, "Help", &["closed"])?;
            fits(&mut played.client, 540.)?;

            // The list has no such room; a request that names one is still refused.
            played
                .client
                .app
                .world_mut()
                .resource_mut::<State>()
                .draft(0, "9");
            press(&mut played.client, "Open")?;
            let unknown = "Enter a room number from the list";
            reads(&mut played.client, unknown)?;
            assert!(played.unread(COMMAND_TYPE_CHAT_INTENT).is_empty());

            pick(&mut played.client, "Gamemaster")?;
            press(&mut played.client, "Open")?;
            asked(&mut played, &ChatIntent::OpenRoom(ChatRoom::Gamemaster))?;
            reads(&mut played.client, "You are not allowed in this room")?;
            row_reads(&mut played.client, "Gamemaster", &["closed"])?;

            pick(&mut played.client, "Help")?;
            press(&mut played.client, "Open")?;
            asked(&mut played, &ChatIntent::OpenRoom(ChatRoom::Help))?;
            let mut open = ChatRoomSet::default();
            open.insert(ChatRoom::Help);
            let delta = encode_chat_rooms(open);
            played.push(STATE_DOMAIN_CHAT, 0, DELTA_TYPE_CHAT_ROOMS_V1, delta)?;
            row_reads(&mut played.client, "Help", &["open"])?;

            fill(&mut played.client, 1, "Where is the depot?")?;
            press(&mut played.client, "Send")?;
            let line = ChatIntent::Room {
                room: ChatRoom::Help,
                text: "Where is the depot?".into(),
            };
            asked(&mut played, &line)?;
            reads(&mut played.client, "Wait 5 seconds before speaking")?;

            // The room's button, not the window's own Close.
            played
                .client
                .option_press("leave the room", |app| button(app, Some(1)))?;
            asked(&mut played, &ChatIntent::CloseRoom(ChatRoom::Help))?;
            let delta = encode_chat_rooms(ChatRoomSet::default());
            played.push(STATE_DOMAIN_CHAT, 1, DELTA_TYPE_CHAT_ROOMS_V1, delta)?;
            row_reads(&mut played.client, "Help", &["closed"])?;

            played
                .client
                .option_press("the window's Close", |app| button(app, None))?;
            played
                .client
                .wait("the window closed", |app| window(app).is_none())?;
            assert!(played.unread(COMMAND_TYPE_CHAT_INTENT).is_empty());
        }
        Ok(())
    })
}
