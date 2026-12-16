use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, SharedMailbox, lock},
};
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    pub fn open_guild_chat(&self) -> bool {
        open(&self.mailbox, &self.commands)
    }
}

pub(in crate::play) fn open(
    mailbox: &SharedMailbox,
    commands: &UnboundedSender<PlayCommand>,
) -> bool {
    open_locked(&mut lock(mailbox), commands)
}

/// Opens the guild room in the chat window; the guild window's Guild chat button uses it.
pub(in crate::play) fn open_locked(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) -> bool {
    use oteryn_client_runtime::guild::{GuildCommand, guild};
    use oteryn_client_ui::chat::ChannelTab;
    if !oteryn_client_ui::chat_guild_room::available(&mailbox.chat) {
        return false;
    }
    if mailbox.guild.text_selected && !mailbox.chat.console.channels.contains(&ChannelTab::Guild) {
        let _ = commands.send(PlayCommand::Guild(GuildCommand::Query(
            guild::GuildQuery::Own,
        )));
    }
    mailbox.chat.guild_open = true;
    mailbox.chat.open = true;
    mailbox
        .chat
        .console
        .open_channel(oteryn_client_ui::chat::ChannelTab::Guild);
    true
}

fn motd_command_text(input: &str) -> Option<&str> {
    if input.eq_ignore_ascii_case("!setmotd") {
        return Some("");
    }
    let boundary = input.find(|ch: char| ch.is_whitespace() || ch.is_control())?;
    let (name, suffix) = input.split_at(boundary);
    let text = suffix
        .strip_prefix(' ')
        .filter(|text| !text.is_empty())
        .unwrap_or(suffix);
    name.eq_ignore_ascii_case("!setmotd").then_some(text)
}

/// Consume the Guild composer's MOTD command without broadcasting it as speech.
pub(in crate::play) fn setmotd(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) -> Option<bool> {
    use oteryn_client_runtime::guild::{GuildCommand, guild};
    if mailbox.chat.console.current != Some(oteryn_client_ui::chat::ChannelTab::Guild) {
        return None;
    }
    let text = motd_command_text(&mailbox.chat.text)?;
    let own = mailbox.guild.own.as_ref().filter(|own| {
        mailbox.guild.text_selected && !mailbox.chat.pending && own.own_rank == 1
            && matches!(mailbox.chat.guild, oteryn_session::GuildRoomState::Member { guild_id, .. } if guild_id == own.guild)
    });
    let Some(own) = own else {
        mailbox.chat.feedback =
            Some(tr!("Guild chat unavailable or waiting for the server").into());
        return Some(false);
    };
    let intent = guild::GuildTextIntent {
        guild: own.guild,
        expected_revision: own.revision,
        edit: guild::GuildTextEdit::Message(text.to_owned()),
    };
    if guild::encode_guild_text_intent(&intent).is_err() {
        mailbox.chat.feedback = Some(tr!("Guild request refused by the server").into());
        return Some(false);
    }
    if commands
        .send(PlayCommand::Guild(GuildCommand::Text(intent)))
        .is_err()
    {
        mailbox.chat.feedback = Some(tr!("The session has ended").into());
        return Some(false);
    }
    mailbox.chat.pending = true;
    mailbox.chat.feedback = None;
    mailbox.chat.console.sent();
    mailbox.chat.text.clear();
    crate::play::feature_0233_player_typing::input::composer(mailbox, commands, false);
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::motd_command_text;

    #[test]
    fn guild_motd_composer_requires_an_explicit_clear_command() {
        for (input, result) in [
            ("!SETMOTD", Some("")),
            ("!setmotd ", Some(" ")),
            ("!setmotd Guild hunt tonight", Some("Guild hunt tonight")),
            ("!setmotd\tGuild hunt", Some("\tGuild hunt")),
            ("!setmotd-more", None),
        ] {
            assert_eq!(motd_command_text(input), result);
        }
    }
}
