use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_input_actions::NormalizedInputEvent;
impl PlayLink {
    pub fn chat_party_room_text(&self, text: String) {
        lock(&self.mailbox).chat_party_room.text = text;
    }

    pub fn chat_party_room_send(&self) {
        send(&mut lock(&self.mailbox), &self.commands);
    }

    pub fn chat_party_room_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::chat_party_room::open_key(events) {
            return false;
        }
        lock(&self.mailbox).chat_party_room.open = true;
        true
    }
}

pub(super) fn send(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) {
    if let Some(intent) = oteryn_client_ui::chat_party_room::request(
        &mut mailbox.chat_party_room,
        mailbox.party.state.as_ref(),
    ) && commands.send(PlayCommand::ChatPublic(intent)).is_err()
    {
        mailbox.chat_party_room.pending = false;
        mailbox.chat_party_room.feedback = Some(tr!("The session has ended").into());
    }
}
