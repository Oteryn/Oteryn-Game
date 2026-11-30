use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::guild::{Intent, request};
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    pub fn guild_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::guild::open_key(events) {
            return false;
        }
        self.open_guild();
        true
    }

    pub fn guild_request(&self, intent: Intent) {
        request_locked(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn open_guild(&self) {
        self.guild_request(Intent::RefreshOwn);
        lock(&self.mailbox).guild.open = true;
    }
}

pub(in crate::play) fn request_locked(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if let Some(command) = request(&mut mailbox.guild, intent)
        && commands.send(PlayCommand::Guild(command)).is_err()
    {
        mailbox.guild.pending = false;
        mailbox.guild.feedback = Some(tr!("The session has ended").into());
    }
}
