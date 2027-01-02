//! The Private channels window: a listed invitation is joined, written to and left.
use super::{fill, fits, pick, press, reads, row_reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::chat::{
    COMMAND_TYPE_CHAT_INTENT, ChatDisposition, ChatIntent, ChatIntentResult, ChatLine, ChatRoomSet,
    DELTA_TYPE_CHAT_LINE_V1, SNAPSHOT_TYPE_CHAT_V1, STATE_DOMAIN_CHAT, encode_chat_intent,
    encode_chat_intent_result, encode_chat_line, encode_chat_rooms,
    private_channel::{
        ChatChannelList, DELTA_TYPE_CHAT_CHANNEL_LIST_V1, InvitedChannel, PrivateChannelIntent,
        PrivateChannelLine, encode_channel_list,
    },
};
use oteryn_session::test_support::wire::DomainSnapshot;

#[test]
fn an_invitation_from_the_list_is_joined_written_to_and_left() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let none = encode_chat_rooms(ChatRoomSet::default());
            let rooms = DomainSnapshot {
                domain_id: STATE_DOMAIN_CHAT,
                revision: 0,
                snapshot_type: SNAPSHOT_TYPE_CHAT_V1,
                payload: &none,
            };
            let mut played = Played::new(size, &[6, 7, 80], &[rooms], |kind, _| {
                if kind != COMMAND_TYPE_CHAT_INTENT {
                    return Ok(Answer::reject(Vec::new()));
                }
                encode_chat_intent_result(&ChatIntentResult {
                    disposition: ChatDisposition::Ok,
                    wait_seconds: 0,
                })
                .map(Answer::accept)
                .map_err(fault)
            })?;
            played.client.wait("the chat of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_private_panel().selected)
            })?;
            let list = encode_channel_list(&ChatChannelList {
                public_rooms: ChatRoomSet::default(),
                own_channel: Some(100),
                invited: vec![InvitedChannel {
                    channel_id: 200,
                    owner_name: "Friend".into(),
                }],
            })
            .map_err(fault)?;
            played.push(STATE_DOMAIN_CHAT, 0, DELTA_TYPE_CHAT_CHANNEL_LIST_V1, list)?;
            played.client.link()?.chat_private_open();
            row_reads(&mut played.client, "Own channel", &["100"])?;
            fits(&mut played.client, 540.)?;

            let asked = |intent| encode_chat_intent(&ChatIntent::PrivateChannel(intent));
            let opening = asked(PrivateChannelIntent::List).map_err(fault)?;
            assert_eq!(played.sent(COMMAND_TYPE_CHAT_INTENT)?, opening);
            free(&mut played)?;

            let channel_id = 200;
            let text = String::from("Hello there");
            pick(&mut played.client, "Friend")?;
            for (button, intent) in [
                ("Join", PrivateChannelIntent::Join { channel_id }),
                ("Send", PrivateChannelIntent::Say { channel_id, text }),
                ("Leave", PrivateChannelIntent::Leave { channel_id }),
            ] {
                if button == "Send" {
                    fill(&mut played.client, 2, "Hello there")?;
                }
                press(&mut played.client, button)?;
                let expected = asked(intent).map_err(fault)?;
                assert_eq!(played.sent(COMMAND_TYPE_CHAT_INTENT)?, expected, "{button}");
                free(&mut played)?;
                if button == "Send" {
                    let said = encode_chat_line(&ChatLine::PrivateChannel(PrivateChannelLine {
                        channel_id: 200,
                        speaker_name: "Friend".into(),
                        text: "Welcome".into(),
                    }))
                    .map_err(fault)?;
                    played.push(STATE_DOMAIN_CHAT, 1, DELTA_TYPE_CHAT_LINE_V1, said)?;
                    reads(&mut played.client, "Friend: Welcome")?;
                }
            }
        }
        Ok(())
    })
}

/// The answered request no longer holds the window's buttons.
fn free(played: &mut Played) -> TestResult {
    played.client.wait("the answer", |app| {
        Live::play(app).is_some_and(|play| !play.link.chat_private_panel().pending)
    })
}
