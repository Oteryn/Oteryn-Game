//! A guest in another guild's chat: the native client against the production codecs.
use super::wire_tests::{Error, GUILD_ID, admit_with, scenario, start_with, wait_for};
use oteryn_client_runtime::guild::guild::activity::{
    self, ActivityCursor, ActivityEntry, ActivityKind, ActivityPage, ActivityQuery,
};
use oteryn_client_runtime::guild::{GuildCommand, GuildReply, send};
use oteryn_client_ui::chat::{ChannelEntry, ChannelTab, Mode, panel_text};
use oteryn_session::guild_guest::{self, GUILD_GUEST_RANK, GuestRoom, GuildGuestIntent};
use oteryn_session::test_support::wire::{self, chat};
use oteryn_session::{
    ChatDisposition, ChatLine, CommandStatus, GuildChatLine, GuildRoomState, SessionError,
    read_frame, write_frame,
};
use tokio::io::DuplexStream;

const CAPS: &[u32] = &[7, 36, 40, guild_guest::CAPABILITY_CHAT_GUILD_GUEST_V1];

struct Command {
    id: u64,
    payload: Vec<u8>,
}

async fn command(peer: &mut DuplexStream) -> Result<Command, Error> {
    let frame = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    Ok(Command {
        id: command.command_id,
        payload: command.payload.to_vec(),
    })
}

async fn reply(
    peer: &mut DuplexStream,
    sequence: u64,
    command: &Command,
    payload: &[u8],
) -> Result<(), Error> {
    let status = CommandStatus::Accepted;
    let frame = wire::encode_command_result(1, sequence, command.id, status, payload)?;
    Ok(write_frame(peer, &frame).await?)
}

async fn answer_rooms(
    peer: &mut DuplexStream,
    sequence: u64,
    rooms: &[GuestRoom],
) -> Result<(), Error> {
    let query = command(peer).await?;
    assert_eq!(
        guild_guest::decode_rooms_query(&query.payload).map_err(SessionError::from)?,
        None
    );
    let payload = guild_guest::encode_rooms(rooms).map_err(SessionError::from)?;
    reply(peer, sequence, &query, &payload).await
}

async fn answer_line(
    peer: &mut DuplexStream,
    sequence: u64,
    text: &str,
    disposition: ChatDisposition,
) -> Result<(), Error> {
    let sent = command(peer).await?;
    assert_eq!(
        guild_guest::decode_intent(&sent.payload).map_err(SessionError::from)?,
        GuildGuestIntent::Send {
            guild: GUILD_ID,
            text: text.into(),
        }
    );
    let payload = chat::encode_chat_intent_result(&chat::ChatIntentResult {
        disposition,
        wait_seconds: 0,
    })
    .map_err(SessionError::from)?;
    reply(peer, sequence, &sent, &payload).await
}

#[test]
fn an_invited_guest_reads_and_speaks_in_the_guild_chat_until_the_invitation_ends()
-> Result<(), Error> {
    scenario(|| async {
        let (link, mut peer, task) = start_with(CAPS, GuildRoomState::Absent).await?;
        let room = GuestRoom {
            guild: GUILD_ID,
            name: "Night Watch".into(),
        };
        // The client asks for its invitations on its own after the login.
        answer_rooms(&mut peer, 1, &[room]).await?;
        wait_for(&link, |panel| !panel.console.guests.rooms.is_empty()).await?;
        let tab = ChannelTab::GuildGuest(GUILD_ID);
        let entry = ChannelEntry::Local(tab.clone());
        assert!(link.chat_dialog_entries().contains(&entry));
        assert!(link.chat_channel_dialog().1.iter().any(|row| row.contains("Night Watch")));

        let line = ChatLine::Guild(GuildChatLine {
            guild_id: GUILD_ID,
            rank: GUILD_GUEST_RANK,
            speaker_name: "Visitor".into(),
            text: "Thanks for having me".into(),
        });
        let line = chat::encode_chat_line(&line).map_err(SessionError::from)?;
        let delta = chat::DELTA_TYPE_CHAT_LINE_V1;
        let domain = chat::STATE_DOMAIN_CHAT;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 2, domain, 1, 2, delta, &line)?,
        )
        .await?;
        wait_for(&link, |panel| !panel.lines.is_empty()).await?;
        link.open_chat();
        link.chat_open_entry(&entry);
        let panel = link.chat_panel();
        assert_eq!(panel.console.current, Some(tab.clone()));
        assert_eq!(panel.console.tab_label(&tab), "Night Watch");
        assert!(
            panel_text(&panel).contains("[Night Watch] Visitor (guest): Thanks for having me"),
            "{}",
            panel_text(&panel)
        );

        link.chat_text("Good hunting".into());
        link.chat_request(Mode::Say, "");
        answer_line(&mut peer, 3, "Good hunting", ChatDisposition::Ok).await?;
        wait_for(&link, |panel| !panel.pending).await?;
        assert_eq!(link.chat_panel().feedback, None);

        // A refusal re-reads the rooms; the ended invitation closes the tab with its draft.
        link.chat_text("Still here?".into());
        link.chat_request(Mode::Say, "");
        answer_line(&mut peer, 4, "Still here?", ChatDisposition::NotAllowed).await?;
        answer_rooms(&mut peer, 5, &[]).await?;
        wait_for(&link, |panel| panel.console.guests.rooms.is_empty()).await?;
        let panel = link.chat_panel();
        assert_eq!(panel.console.current, None);
        assert!(!panel.console.channels.contains(&tab));
        assert_eq!(panel.text, "");
        assert_eq!(
            panel.feedback.as_deref(),
            Some("The channel closed. Unsent text was discarded.")
        );
        link.chat_request(Mode::Say, "");
        assert!(!link.chat_panel().pending, "nothing was sent");
        assert!(!link.chat_dialog_entries().contains(&entry));
        drop(link);
        task.await?;
        Ok(())
    })
}

fn guild(marker: u8) -> [u8; 16] {
    let mut guild = GUILD_ID;
    guild[15] = marker;
    guild
}

#[test]
fn a_full_page_of_rooms_continues_after_its_last_guild() -> Result<(), Error> {
    scenario(|| async {
        let (mut session, mut peer) = admit_with(CAPS, GuildRoomState::Absent).await?;
        let room = |marker| GuestRoom {
            guild: guild(marker),
            name: "Night Watch".into(),
        };
        let full = u8::try_from(guild_guest::MAX_GUEST_ROOMS)?;
        let first: Vec<_> = (1..=full).map(room).collect();
        let last = [room(full + 1)];
        let (reply_value, served) = tokio::join!(
            send(&mut session, &GuildCommand::GuestRooms),
            async {
                answer_rooms(&mut peer, 1, &first).await?;
                let query = command(&mut peer).await?;
                assert_eq!(
                    guild_guest::decode_rooms_query(&query.payload).map_err(SessionError::from)?,
                    Some(guild(full))
                );
                let payload = guild_guest::encode_rooms(&last).map_err(SessionError::from)?;
                reply(&mut peer, 2, &query, &payload).await
            }
        );
        served?;
        let rooms: Vec<_> = first.iter().chain(&last).cloned().collect();
        assert_eq!(
            reply_value?,
            GuildReply::GuestRooms { result: Some(rooms) }
        );
        Ok(())
    })
}

#[test]
fn guild_activity_is_read_only_when_selected_and_only_for_the_asked_guild() -> Result<(), Error> {
    scenario(|| async {
        let query = ActivityQuery {
            guild: GUILD_ID,
            before: None,
        };
        let page = |guild| ActivityPage {
            guild,
            entries: vec![ActivityEntry {
                occurred_at_ms: 1_797_000_000_000,
                event: GUILD_ID,
                kind: ActivityKind::Founded,
                actor: "Alice".into(),
                target: "Alice".into(),
                previous_rank: None,
                rank: None,
            }],
            next: None,
        };
        let asked = GuildCommand::Activity(query);
        let (mut without, _peer) = admit_with(CAPS, GuildRoomState::Absent).await?;
        assert!(matches!(
            send(&mut without, &asked).await,
            Err(SessionError::CapabilityNotSelected { capability: 657 })
        ));

        let caps = &[7, 36, 40, activity::CAPABILITY_GUILD_ACTIVITY_V1];
        let (mut session, mut peer) = admit_with(caps, GuildRoomState::Absent).await?;
        for (sequence, answered) in [(1, GUILD_ID), (2, guild(9))] {
            let page = page(answered);
            let (result, served) = tokio::join!(send(&mut session, &asked), async {
                let sent = command(&mut peer).await?;
                let payload =
                    activity::encode_activity_page(&page).map_err(|_| "activity page")?;
                reply(&mut peer, sequence, &sent, &payload).await
            });
            served?;
            if answered == GUILD_ID {
                assert_eq!(
                    result?,
                    GuildReply::Activity {
                        before: None,
                        result: Some(page)
                    }
                );
            } else {
                assert!(matches!(result, Err(SessionError::SessionUnusable)));
            }
        }
        Ok(())
    })
}

#[test]
fn a_room_list_that_never_ends_stops_after_four_pages() -> Result<(), Error> {
    scenario(|| async {
        let (mut session, mut peer) = admit_with(CAPS, GuildRoomState::Absent).await?;
        let full = u16::try_from(guild_guest::MAX_GUEST_ROOMS)?;
        let (rooms, served) = tokio::join!(
            async { send(&mut session, &GuildCommand::GuestRooms).await },
            async {
                for page in 0..4_u16 {
                    let query = command(&mut peer).await?;
                    let rooms: Vec<_> = (0..full)
                        .map(|at| {
                            let mut guild = GUILD_ID;
                            guild[14..].copy_from_slice(&(page * full + at).to_be_bytes());
                            GuestRoom { guild, name: "Night Watch".into() }
                        })
                        .collect();
                    let payload = guild_guest::encode_rooms(&rooms).map_err(SessionError::from)?;
                    reply(&mut peer, u64::from(page) + 1, &query, &payload).await?;
                }
                Ok::<(), Error>(())
            }
        );
        served?;
        let GuildReply::GuestRooms { result: Some(rooms) } = rooms? else {
            return Err("room list".into());
        };
        assert_eq!(rooms.len(), 4 * usize::from(full));
        Ok(())
    })
}

#[test]
fn a_following_activity_page_must_lie_before_its_cursor() -> Result<(), Error> {
    scenario(|| async {
        let caps = &[7, 36, 40, activity::CAPABILITY_GUILD_ACTIVITY_V1];
        let (mut session, mut peer) = admit_with(caps, GuildRoomState::Absent).await?;
        let cursor = ActivityCursor {
            guild: GUILD_ID,
            occurred_at_ms: 1_797_000_000_000,
            event: guild(5),
        };
        let asked = GuildCommand::Activity(ActivityQuery {
            guild: GUILD_ID,
            before: Some(cursor),
        });
        let at = cursor.occurred_at_ms;
        for (sequence, (occurred_at_ms, event, older)) in
            [(at, guild(4), true), (at - 1, guild(9), true), (at, guild(5), false), (at + 1, guild(1), false)]
                .into_iter()
                .enumerate()
        {
            let page = ActivityPage {
                guild: GUILD_ID,
                entries: vec![ActivityEntry {
                    occurred_at_ms,
                    event,
                    kind: ActivityKind::Founded,
                    actor: "Alice".into(),
                    target: "Alice".into(),
                    previous_rank: None,
                    rank: None,
                }],
                next: None,
            };
            let (result, served) = tokio::join!(send(&mut session, &asked), async {
                let sent = command(&mut peer).await?;
                let payload = activity::encode_activity_page(&page).map_err(|_| "activity page")?;
                reply(&mut peer, sequence as u64 + 1, &sent, &payload).await
            });
            served?;
            if older {
                assert!(matches!(result?, GuildReply::Activity { result: Some(shown), .. } if shown == page));
            } else {
                assert!(matches!(result, Err(SessionError::SessionUnusable)));
            }
        }
        Ok(())
    })
}
