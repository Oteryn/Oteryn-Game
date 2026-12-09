use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn browse_field_request(&self, payload: Vec<u8>) {
        let mut mailbox = lock(&self.mailbox);
        let command = oteryn_client_ui::browse_field::command(payload);
        if let Some(command) =
            super::protocol::request(&mut mailbox.browse_field, command)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            super::protocol::send_failed(&mut mailbox.browse_field);
        }
    }
    pub fn browse_field_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) -> bool {
        if !oteryn_client_ui::browse_field::open_key(events) {
            return false;
        }
        lock(&self.mailbox).browse_field.open = true;
        true
    }
}

impl PlayLink {
    pub fn browse_field_move(
        &self,
        source: oteryn_session::ItemHandle,
        destination: oteryn_session::ItemMoveDestination,
    ) {
        enqueue_move(&self.mailbox, &self.commands, source, destination);
    }
}
pub(in crate::play) fn enqueue_move(
    mailbox: &crate::play::mailbox::SharedMailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    source: oteryn_session::ItemHandle,
    destination: oteryn_session::ItemMoveDestination,
) {
    use crate::play::feature_0004_item_view_move::protocol::{Feedback, register_move};
    register_move(&mut lock(mailbox), commands, oteryn_client_runtime::inventory::MoveRequest {
        source,
        destination,
        count: None,
    }, Feedback::Browse);
}

#[path = "up.rs"]
mod up;
