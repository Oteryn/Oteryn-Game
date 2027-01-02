//! The movement spells of the Public Channels window: each button says its own words once.
use super::{captioned, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::PlayerKey, scenario},
    game_ui::live_client_tests::{Live, batch17_script::fault},
};
use oteryn_session::{
    ChatDisposition, ChatIntent, ChatRoomSet, ChatSpeechMode,
    test_support::wire::{
        CommandStatus, DomainSnapshot,
        chat::{self, ChatIntentResult},
    },
};

/// The spells and the words the player would type for them.
const SPELLS: [(&str, &str); 3] = [
    ("Levitate Up", "exani hur \"up"),
    ("Levitate Down", "exani hur \"down"),
    ("Magic Rope", "exani tera"),
];

/// The server answers a spoken line with this disposition. Only `Rejected` comes with the
/// rejected status: `check_status_pairing` of the session ends the link on any other pair.
fn answered(
    live: &mut Live,
    id: u64,
    disposition: ChatDisposition,
    wait_seconds: u32,
) -> TestResult {
    let result = chat::encode_chat_intent_result(&ChatIntentResult {
        disposition,
        wait_seconds,
    })
    .map_err(fault)?;
    let status = if disposition == ChatDisposition::Rejected {
        CommandStatus::Rejected
    } else {
        CommandStatus::Accepted
    };
    live.reply(id, status, &result)?;
    live.client.wait("the answer", |app| {
        Live::play(app).is_some_and(|play| !play.link.chat_public_panel().pending)
    })
}

/// The next command of the session says exactly these words.
fn says(live: &mut Live, id: u64, words: &str) -> TestResult {
    let intent = chat::encode_chat_intent(&ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text: words.into(),
    })
    .map_err(fault)?;
    live.server
        .command(id, chat::COMMAND_TYPE_CHAT_INTENT, &intent)
}

#[test]
fn each_movement_spell_says_its_words_once_while_the_answer_waits() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
            let mut live = Live::new(
                size,
                &[chat::CAPABILITY_CHAT_V1],
                &[DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &rooms,
                }],
            )?;
            live.client.wait("the speech of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_public_panel().speech_selected)
            })?;
            // The chat field copies with Ctrl+C while the chat is on; Escape turns it off.
            live.client.player_key(PlayerKey::ESCAPE)?;
            live.client.wait("the keyboard back with the game", |app| {
                app.world()
                    .resource::<bevy::input_focus::InputFocus>()
                    .get()
                    .is_none()
            })?;
            live.client.press_chord("CTRL+C")?;

            for (id, (caption, words)) in (1..).zip(SPELLS) {
                press(&mut live.client, caption)?;
                says(&mut live, id, words)?;
                // The server has not answered: neither this spell nor another one is cast.
                for (again, _) in SPELLS {
                    let (_, place) = live.client.shown(again, |app| captioned(app, again))?;
                    live.client.player_click_at(place.center())?;
                    live.client.app.update();
                }
                // What was clicked meanwhile would be the next command, before the next spell.
                answered(&mut live, id, ChatDisposition::Ok, 0)?;
            }

            press(&mut live.client, "Magic Rope")?;
            says(&mut live, 4, "exani tera")?;
            answered(&mut live, 4, ChatDisposition::Rejected, 0)?;
            reads(&mut live.client, "The server rejected the chat command")?;
            press(&mut live.client, "Levitate Down")?;
            says(&mut live, 5, "exani hur \"down")?;
            answered(&mut live, 5, ChatDisposition::Exhausted, 2)?;
            reads(&mut live.client, "Wait 2 seconds before speaking")?;
        }
        Ok(())
    })
}
