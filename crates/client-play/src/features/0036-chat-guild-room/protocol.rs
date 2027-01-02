use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::guild::{GuildCommand, GuildReply, guild};
use oteryn_client_ui::chat_guild_room::{replace_state, show_motd_notice};
use oteryn_session::{GuildRoomState, SessionError};
impl Outbox {
    pub(in crate::play) async fn guild_motd_run(
        &self,
        session: &mut impl Stepper,
        command: &GuildCommand,
    ) -> Result<(), SessionError> {
        if matches!(command, GuildCommand::SetMessage(_))
            && !session.feature_selected(guild::CAPABILITY_GUILD_TEXT_V1) {
            let mut mailbox = lock(&self.0);
            if std::mem::take(&mut mailbox.guild.messaging) {
                mailbox.guild.pending = false;
                mailbox.guild.feedback =
                    Some(tr!("This guild action is unavailable in this session").into());
                return Ok(());
            }
            mailbox.chat.pending = false;
            mailbox.chat.feedback = Some(tr!("Guild request refused by the server").into());
            return Ok(());
        }
        let reply = session.guild(command).await?;
        let code = match &reply {
            GuildReply::Intent {
                result: Some(result),
                ..
            } => Some(result.code),
            _ => None,
        };
        let mut interrupted = Ok(());
        let query = if matches!(code, Some(1 | 13)) {
            match session.guild(&GuildCommand::ChatOwn).await {
                Ok(own) => own,
                // The answer stands without the read behind it.
                Err(error @ SessionError::LogoutInterrupted { .. }) => {
                    interrupted = Err(error);
                    reply
                }
                Err(error) => return Err(error),
            }
        } else {
            reply
        };
        let mut mailbox = lock(&self.0);
        let read = if let GuildReply::Query {
            result: Some(guild::GuildQueryResult::Own(own)),
            ..
        } = &query
        {
            show_own_guild(&mut mailbox.guild, &query, matches!(command, GuildCommand::ChatOwn));
            if own.is_none() {
                let selected = mailbox.chat.guild_selected;
                replace_state(&mut mailbox.chat, selected, GuildRoomState::Absent);
            }
            refresh_membership(&mut mailbox);
            show_motd_notice(&mut mailbox.chat);
            true
        } else {
            false
        };
        if matches!(command, GuildCommand::SetMessage(_))
            && std::mem::take(&mut mailbox.guild.messaging)
        {
            mailbox.guild.pending = false;
            let answer = match code {
                Some(1) => tr!("Guild action accepted"),
                Some(13) => tr!("The guild has changed. Refresh and try again"),
                _ => tr!("Guild request refused by the server"),
            };
            mailbox.guild.feedback = Some(answer.into());
        } else if matches!(command, GuildCommand::SetMessage(_)) {
            mailbox.chat.pending = false;
            if code == Some(1) {
                mailbox.chat.text.clear();
            }
            // The answer may show that the Guild tab ended: then there is nothing to retry.
            let ended = mailbox.chat.draft_discarded()
                && !mailbox.chat.console.channels.contains(&oteryn_client_ui::chat::ChannelTab::Guild);
            let refusal = match code {
                Some(1) if read => None,
                Some(13) if read && ended => None,
                Some(13) if read => {
                    Some(tr!("The Guild changed. Send !setmotd again to retry").into())
                }
                Some(1 | 13) => {
                    Some(tr!("The current view is unavailable; refresh before editing").into())
                }
                _ => Some(tr!("Guild request refused by the server").into()),
            };
            mailbox.chat.show_answer(refusal);
        } else if !read {
            mailbox.chat.feedback = Some(tr!("Guild request refused by the server").into());
        }
        interrupted
    }

    pub(in crate::play) fn guild_chat_publish(&self, session: &impl Stepper) {
        let mut mailbox = lock(&self.0);
        if mailbox.guild.selected && mailbox.chat.guild_selected {
            refresh_membership(&mut mailbox);
            return;
        }
        oteryn_client_ui::chat_guild_room::replace_state(
            &mut mailbox.chat,
            session.feature_selected(36),
            session.guild_chat_state(),
        );
        refresh_membership(&mut mailbox);
    }
}

/// Guild Own responses take precedence over the join-time chat snapshot when
/// guild controls are negotiated. Their refresh after a guild action also
/// handles joining, leaving and self-removal without a new chat snapshot.
pub(in crate::play) fn refresh_membership(mailbox: &mut Mailbox) {
    if mailbox.guild.selected && let Some(own) = &mailbox.guild.own {
        let member = GuildRoomState::Member {
            guild_id: own.guild, rank: own.own_rank, motd: own.message.clone(),
        };
        let selected = mailbox.chat.guild_selected;
        replace_state(&mut mailbox.chat, selected, member);
    }
    oteryn_client_ui::chat_guild_guest::close_own_guild(&mut mailbox.chat);
}

/// Shows the guild that the chat has read. A request of the guild window that is still on its
/// way keeps its state, and the read for the chat keeps the answer that the window shows.
fn show_own_guild(
    guild: &mut oteryn_client_ui::guild::GuildPanel,
    query: &GuildReply,
    for_chat: bool,
) {
    let (pending, revoking) = (guild.pending, guild.revoking);
    let feedback = guild.feedback.clone().filter(|_| for_chat);
    oteryn_client_ui::guild::apply_result(guild, query);
    (guild.pending, guild.revoking) = (pending, revoking);
    if feedback.is_some() {
        guild.feedback = feedback;
    }
}

#[cfg(any(test, feature = "test-support"))]
mod membership_tests {
    use super::*;
    #[test]
    fn a_chat_read_leaves_the_revocation_of_the_guild_window_alone() {
        let mut guild = oteryn_client_ui::guild::GuildPanel {
            pending: true,
            revoking: true,
            feedback: Some("Shown".into()),
            ..Default::default()
        };
        let own = GuildReply::Query {
            status: oteryn_session::CommandStatus::Accepted,
            result: Some(guild::GuildQueryResult::Own(None)),
        };
        show_own_guild(&mut guild, &own, true);
        assert!(guild.pending);
        assert_eq!(guild.feedback.as_deref(), Some("Shown"));
        let refused = GuildReply::Intent {
            status: oteryn_session::CommandStatus::Accepted,
            result: Some(guild::GuildIntentResult { code: 5, guild: [1; 16], revision: None }),
        };
        oteryn_client_ui::guild::apply_result(&mut guild, &refused);
        assert_eq!(
            guild.feedback.as_deref(),
            Some("That character has no open invitation to your guild")
        );
    }
    #[test]
    fn unknown_guild_own_preserves_login_membership() {
        let (link, _, _) = crate::play::play_channel();
        let mut mailbox = lock(&link.mailbox);
        mailbox.guild.selected = true;
        let login = oteryn_session::GuildRoomState::Member {
            guild_id: [1; 16], rank: 1, motd: "Welcome".into(),
        };
        mailbox.chat.guild = login.clone();
        refresh_membership(&mut mailbox);
        assert_eq!(mailbox.chat.guild, login);
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/guest.rs"]
mod guest_tests;
#[cfg(any(test, feature = "test-support"))]
#[path = "tests/wire.rs"]
pub mod wire_tests;
