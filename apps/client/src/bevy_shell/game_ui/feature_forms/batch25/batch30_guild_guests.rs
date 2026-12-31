//! The Guild window's chat buttons: a guest let in and put out by name, and the guild room.
use super::{
    fill,
    guild::{GUILD, Guild, REVISION},
    press, reads,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::{prelude::*, text::EditableText};
use oteryn_session::{
    guild_guest::{self, CAPABILITY_CHAT_GUILD_GUEST_V1, GuildGuestIntent},
    test_support::wire::{
        DomainSnapshot,
        chat::{
            self, COMMAND_TYPE_CHAT_INTENT, ChatDisposition, ChatIntentResult, ChatRoomSet,
            guild_room::{self, GuildChatSnapshot, GuildRoomState},
        },
        guild::{
            CAPABILITY_GUILD_BY_NAME_V1, CAPABILITY_GUILD_V1, COMMAND_TYPE_GUILD_INTENT,
            COMMAND_TYPE_GUILD_QUERY, GuildQuery, GuildQueryResult, GuildSummary,
            decode_guild_query, encode_guild_query_result,
        },
    },
};
use std::collections::VecDeque;

const REFUSED: &str = "The guild chat guests did not change. Check your guild rank, the name \
                       and whether that player is online.";

/// The Guild window of a leader; the server answers the guest changes in this order.
fn opened(size: [u32; 2], answers: &[ChatDisposition]) -> TestResult<Played> {
    let snapshot = guild_room::encode_snapshot(&GuildChatSnapshot {
        rooms: ChatRoomSet::default(),
        guild: GuildRoomState::Member {
            guild_id: GUILD,
            rank: 1,
            motd: "Hunt at 8".into(),
        },
    })
    .map_err(fault)?;
    let guild = Guild::new(2, 3);
    // The Guild window's own summary carries the message of the room.
    let own = encode_guild_query_result(&GuildQueryResult::Own(Some(GuildSummary {
        guild: GUILD,
        name: "Red Rose".into(),
        state: 1,
        revision: REVISION,
        own_rank: 1,
        title: String::new(),
        message: "Hunt at 8".into(),
        ranks: vec!["Leader".into(), "Vice".into(), "Member".into()],
    })))
    .map_err(fault)?;
    let mut answers = VecDeque::from(answers.to_vec());
    let mut played = Played::new(
        size,
        &[
            6,
            chat::CAPABILITY_CHAT_V1,
            guild_room::CAPABILITY_CHAT_GUILD_ROOM_V1,
            CAPABILITY_GUILD_V1,
            CAPABILITY_CHAT_GUILD_GUEST_V1,
            CAPABILITY_GUILD_BY_NAME_V1,
        ],
        &[DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 0,
            snapshot_type: guild_room::SNAPSHOT_TYPE_GUILD_CHAT_V1,
            payload: &snapshot,
        }],
        move |kind, payload| match kind {
            // The player is no guest of another guild's room.
            COMMAND_TYPE_GUILD_QUERY if guild_guest::is_rooms_query(payload) => {
                guild_guest::encode_rooms(&[])
                    .map(Answer::accept)
                    .map_err(fault)
            }
            COMMAND_TYPE_GUILD_QUERY
                if decode_guild_query(payload).map_err(fault)? == GuildQuery::Own =>
            {
                Ok(Answer::accept(own.clone()))
            }
            COMMAND_TYPE_GUILD_QUERY => guild.query(payload),
            // `guild_chat/guests.rs` of `dispatch-social`: `Ok` or, for a missing rank and for a
            // name it cannot use, `NotAllowed`.
            COMMAND_TYPE_CHAT_INTENT => chat::encode_chat_intent_result(&ChatIntentResult {
                disposition: answers.pop_front().ok_or("one more chat intent")?,
                wait_seconds: 0,
            })
            .map(Answer::accept)
            .map_err(fault),
            _ => Ok(Answer::reject(Vec::new())),
        },
    )?;
    played.wait("the guild of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.guild_panel().selected)
    })?;
    played.client.press_own_key("0040-guild-open")?;
    reads(&mut played.client, "Aurelia\nVice\nBerenike\nMember")?;
    Ok(played)
}

#[test]
fn a_chat_guest_is_let_in_and_put_out_by_the_typed_name() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let (ok, no) = (ChatDisposition::Ok, ChatDisposition::NotAllowed);
            let mut played = opened(size, &[no, ok, ok, no])?;
            let invite = GuildGuestIntent::InviteByName {
                name: "Bryn".into(),
            };
            let exclude = GuildGuestIntent::ExcludeByName {
                name: "Bryn".into(),
            };

            // Without a name there is nobody to ask for.
            for button in ["Invite chat guest", "Exclude chat guest"] {
                press(&mut played.client, button)?;
                reads(&mut played.client, "Enter a valid character name")?;
            }
            fill(&mut played.client, 0, "Bryn")?;
            for (button, intent, answer) in [
                ("Invite chat guest", &invite, REFUSED),
                ("Invite chat guest", &invite, "Guild action accepted"),
                ("Exclude chat guest", &exclude, "Guild action accepted"),
                ("Exclude chat guest", &exclude, REFUSED),
            ] {
                press(&mut played.client, button)?;
                let expected = guild_guest::encode_intent(intent).map_err(fault)?;
                assert_eq!(played.sent(COMMAND_TYPE_CHAT_INTENT)?, expected, "{button}");
                reads(&mut played.client, answer)?;
            }
            assert!(played.unread(COMMAND_TYPE_CHAT_INTENT).is_empty());
            // A guest of the chat is no member: no membership change went out.
            assert!(played.unread(COMMAND_TYPE_GUILD_INTENT).is_empty());
        }
        Ok(())
    })
}

#[test]
fn guild_chat_opens_the_guild_room_with_the_message_of_the_day() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, &[])?;
            press(&mut played.client, "Guild chat")?;
            played.client.wait("the guild room", |app| {
                let world = app.world_mut();
                world
                    .query::<(&EditableText, &ComputedNode, &InheritedVisibility)>()
                    .iter(world)
                    .any(|(line, node, visibility)| {
                        visibility.get()
                            && node.size().cmpgt(Vec2::ZERO).all()
                            && line
                                .value()
                                .to_string()
                                .contains("Message of the Day: Hunt at 8")
                    })
            })?;
            // Opening the room says nothing in it.
            assert!(played.unread(COMMAND_TYPE_CHAT_INTENT).is_empty());
        }
        Ok(())
    })
}
