use crate::play::{Outbox, mailbox::lock};
impl Outbox {
    pub(in crate::play) fn guild_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.guild = oteryn_client_ui::guild::GuildPanel {
            selected,
            open: mailbox.panel_open_during_init(crate::play::activity_scope::PanelRead::Guild),
            channel_names: std::mem::take(&mut mailbox.guild.channel_names),
            ..Default::default()
        };
        oteryn_client_ui::chat_guild_room::replace_state(
            &mut mailbox.chat,
            false,
            oteryn_session::GuildRoomState::Unavailable,
        );
    }

    /// The capabilities on top of the guild panel: guest chats (656), member activity (657) and
    /// actions by character name (801).
    pub(in crate::play) fn guild_extensions_initialize(
        &self,
        guests: bool,
        activity: bool,
        by_name: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.guild.by_name = by_name;
        mailbox.guild.activity.selected = activity;
        let chats = &mut mailbox.chat.console;
        chats.guests.selected = guests;
        chats.guests.refresh();
        if !guests {
            oteryn_client_ui::chat_guild_guest::replace_rooms(chats, Vec::new());
            mailbox.chat.discard_ended_draft();
        }
    }

    /// Refresh membership views after opening or an accepted membership change.
    pub(in crate::play) async fn guild_run(
        &self,
        session: &mut impl crate::play::Stepper,
        command: &oteryn_client_runtime::guild::GuildCommand,
    ) -> Result<(), oteryn_session::SessionError> {
        use oteryn_client_runtime::guild::{GuildCommand, GuildReply, guild};
        if matches!(command, GuildCommand::ChatOwn | GuildCommand::SetMessage(_)) {
            return self.guild_motd_run(session, command).await;
        }
        let reply = session.guild(command).await?;
        if let GuildReply::GuestRooms { result } = reply {
            let chat = &mut lock(&self.0).chat;
            let now = std::time::Instant::now();
            oteryn_client_ui::chat_guild_guest::rooms_result(&mut chat.console, result, now);
            chat.discard_ended_draft();
            return Ok(());
        }
        let refresh =
            matches!(&reply, GuildReply::Intent { result: Some(result), .. } if result.code == 1);
        let own = matches!(command, GuildCommand::Query(guild::GuildQuery::Own));
        let mut replies = vec![reply];
        if refresh
            && matches!(
                command,
                GuildCommand::Intent(
                    guild::GuildIntent::Join { .. } | guild::GuildIntent::Leave { .. }
                )
            )
        {
            lock(&self.0).connection.notices.confirm(
                crate::play::mailbox::logout::ExchangeSlot::Guild,
                tr!("Guild action accepted"),
            );
        }
        let read = if refresh || own {
            read_membership(session, refresh, &mut replies).await
        } else {
            Ok(())
        };
        // A stopped read cannot undo an accepted change.
        let interrupted = refresh
            && matches!(&read, Err(oteryn_session::SessionError::LogoutInterrupted { .. }));
        if read.is_err() && !interrupted {
            return read;
        }
        let mut mailbox = lock(&self.0);
        if refresh {
            mailbox.chat.console.guests.refresh();
        }
        let mut refusal = None;
        for reply in &replies {
            oteryn_client_ui::guild::apply_result(&mut mailbox.guild, reply);
            if matches!(reply, GuildReply::Query { result: Some(guild::GuildQueryResult::Own(None)), .. }) {
                let selected = mailbox.chat.guild_selected;
                oteryn_client_ui::chat_guild_room::replace_state(&mut mailbox.chat, selected, oteryn_session::GuildRoomState::Absent);
            }
            if matches!(reply, GuildReply::Query { result: None, .. }) {
                refusal.clone_from(&mailbox.guild.feedback);
            }
        }
        crate::play::feature_0036_chat_guild_room::protocol::refresh_membership(&mut mailbox);
        if refusal.is_some() {
            mailbox.guild.feedback = refusal;
        } else if interrupted {
            mailbox.guild.feedback =
                Some(tr!("Decision confirmed; refresh to see current membership").into());
        } else if refresh && mailbox.guild.feedback.is_none() {
            mailbox.guild.feedback = Some(tr!("Guild action accepted").into());
        }
        read
    }
}

/// Reads the own guild after a change, then its invitations and roster.
async fn read_membership(
    session: &mut impl crate::play::Stepper,
    changed: bool,
    replies: &mut Vec<oteryn_client_runtime::guild::GuildReply>,
) -> Result<(), oteryn_session::SessionError> {
    use oteryn_client_runtime::guild::{GuildCommand, GuildReply, guild};
    if changed {
        replies.push(
            session
                .guild(&GuildCommand::Query(guild::GuildQuery::Own))
                .await?,
        );
    }
    let guild_id = replies.iter().find_map(|reply| match reply {
        GuildReply::Query {
            result: Some(guild::GuildQueryResult::Own(Some(summary))),
            ..
        } => Some(summary.guild),
        _ => None,
    });
    replies.push(
        session
            .guild(&GuildCommand::Query(guild::GuildQuery::Invitations))
            .await?,
    );
    if let Some(guild) = guild_id {
        replies.push(
            session
                .guild(&GuildCommand::Query(guild::GuildQuery::Roster {
                    guild,
                    after: None,
                }))
                .await?,
        );
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
mod session_tests {
    use super::*;
    #[test]
    fn social_initializers_clear_inflight_session_state() {
        let (link, mut incoming, outbox) = crate::play::play_channel();
        outbox.guild_initialize(true);
        outbox.party_initialize(true, true);
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.guild.pending = true;
            mailbox.guild.open = true;
            mailbox.guild.own = Some(oteryn_client_ui::guild::guild::GuildSummary {
                guild: [1;16], name: "Old guild".into(), state: 1, revision: 3,
                own_rank: 1, title: String::new(), message: String::new(), ranks: vec!["Leader".into()],
            });
            mailbox.guild.next = Some(oteryn_client_ui::guild::guild::GuildRosterCursor { guild: [1;16], level: 1, character: [1;16] });
            mailbox.guild.roster.push(oteryn_client_ui::guild::guild::GuildMember {
                character: [1;16], name: "Old member".into(), level: 1, title: String::new(),
                channel: None,
            });
            mailbox.guild.invitations.push(oteryn_client_ui::guild::guild::GuildInvitation {
                guild: [1;16], name: "Old guild".into(), expires_at_unix_ms: 10,
            });
            mailbox.party.pending = Some(oteryn_client_runtime::party::PartyCommand::query());
            mailbox.party.open = true;
            mailbox.party.state = Some(oteryn_client_ui::party::party::PartyResult::refused(oteryn_client_ui::party::party::PartyDisposition::Ok));
            mailbox.party.selected_member = Some(1);
            mailbox.party.selected_invitation = Some(2);
            mailbox.party.awaiting_shared_feedback = true;
        }
        outbox.guild_initialize(true);
        outbox.party_initialize(true, false);
        {
            let mailbox = lock(&link.mailbox);
            assert!(!mailbox.guild.pending && !mailbox.guild.open);
            assert!(mailbox.guild.roster.is_empty() && mailbox.guild.invitations.is_empty());
            assert!(mailbox.guild.own.is_none() && mailbox.guild.next.is_none());
            assert!(mailbox.party.pending.is_none() && !mailbox.party.open);
            assert!(mailbox.party.state.is_none() && mailbox.party.received_at.is_none());
            assert!(mailbox.party.selected_member.is_none() && mailbox.party.selected_invitation.is_none());
            assert!(!mailbox.party.awaiting_shared_feedback && !mailbox.party.chat_selected);
        }
        link.guild_request(oteryn_client_ui::guild::Intent::RefreshOwn);
        link.party_request(oteryn_client_ui::party::Intent::Refresh);
        assert!(incoming.try_recv().is_ok());
        assert!(incoming.try_recv().is_ok());
    }
}
