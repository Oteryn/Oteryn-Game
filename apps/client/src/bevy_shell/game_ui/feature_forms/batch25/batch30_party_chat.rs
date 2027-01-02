//! The Party chat window: one typed line goes to the party's room, once.
use super::{field, fill, fits, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use bevy::{prelude::App, text::EditableText};
use oteryn_session::{
    party::{self, PartyDisposition, PartyEntry, PartyResult},
    test_support::wire::{
        DomainSnapshot,
        chat::{
            self, COMMAND_TYPE_CHAT_INTENT, ChatDisposition, ChatIntent, ChatIntentResult,
            ChatLine, ChatRoomSet,
        },
    },
};

fn entry(handle: u64, name: &str, leader: bool) -> PartyEntry {
    PartyEntry {
        list: Vec::new(),
        handle,
        name: name.into(),
        leader,
        expires_at: 0,
        party_spell_remaining_ms: None,
        channel: None,
    }
}

/// Whether the message field holds exactly this.
fn typed(wanted: &'static str) -> impl Fn(&mut App) -> bool {
    move |app| {
        field(app, 0)
            .and_then(|field| app.world().get::<EditableText>(field))
            .is_some_and(|field| field.value() == wanted)
    }
}

#[test]
fn one_line_goes_to_the_party_once_and_a_refused_one_stays_typed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let snapshot = chat::encode_chat_rooms(ChatRoomSet::default());
            let mut refused = false;
            let mut played = Played::new(
                size,
                &[
                    6,
                    chat::CAPABILITY_CHAT_V1,
                    party::CAPABILITY_PARTY_V1,
                    chat::party_room::CAPABILITY_CHAT_PARTY_ROOM_V1,
                ],
                &[DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &snapshot,
                }],
                move |kind, _| match kind {
                    party::COMMAND_TYPE_PARTY_QUERY => {
                        let mut party = PartyResult::refused(PartyDisposition::Ok);
                        party.members = vec![entry(5, "Knight", true), entry(6, "Elane", false)];
                        party::encode_party_result(&party)
                            .map(Answer::accept)
                            .map_err(fault)
                    }
                    // `guild_chat/party.rs` of `dispatch-social`; `NotAllowed` is its answer to
                    // a character who has just left the party.
                    COMMAND_TYPE_CHAT_INTENT => {
                        let disposition = if std::mem::replace(&mut refused, true) {
                            ChatDisposition::Ok
                        } else {
                            ChatDisposition::NotAllowed
                        };
                        chat::encode_chat_intent_result(&ChatIntentResult {
                            disposition,
                            wait_seconds: 0,
                        })
                        .map(Answer::accept)
                        .map_err(fault)
                    }
                    _ => Ok(Answer::reject(Vec::new())),
                },
            )?;
            let line = "Pull the next group";
            let expected = chat::encode_chat_intent(&ChatIntent::Party { text: line.into() })
                .map_err(fault)?;
            played.client.press_chord("Ctrl+Shift+R")?;
            reads(&mut played.client, "Party Chat")?;
            fits(&mut played.client, 420.)?;

            press(&mut played.client, "Send")?;
            reads(&mut played.client, "Enter a message of at most 1,020 bytes")?;
            assert!(played.unread(COMMAND_TYPE_CHAT_INTENT).is_empty());

            fill(&mut played.client, 0, line)?;
            press(&mut played.client, "Send")?;
            assert_eq!(played.sent(COMMAND_TYPE_CHAT_INTENT)?, expected);
            reads(
                &mut played.client,
                "You are not allowed in this room (No party)",
            )?;
            played.client.wait("the line to try again", typed(line))?;

            press(&mut played.client, "Send")?;
            assert_eq!(played.sent(COMMAND_TYPE_CHAT_INTENT)?, expected);
            played.client.wait("the empty field", typed(""))?;

            let said = chat::encode_chat_line(&ChatLine::Party {
                speaker_name: "Knight".into(),
                text: line.into(),
            })
            .map_err(fault)?;
            played.push(
                chat::STATE_DOMAIN_CHAT,
                0,
                chat::DELTA_TYPE_CHAT_LINE_V1,
                said,
            )?;
            reads(&mut played.client, "Knight: Pull the next group")?;
            assert!(played.unread(COMMAND_TYPE_CHAT_INTENT).is_empty());
        }
        Ok(())
    })
}
