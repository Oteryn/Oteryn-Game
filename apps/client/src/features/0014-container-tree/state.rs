use super::input::bulk::exchange::{BulkAttempt, Feedback};
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn container_move_all(&self, destination_view: u8) -> bool {
        move_all(&mut lock(&self.mailbox), &self.commands, destination_view)
    }
}
pub(in crate::play) fn move_all(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    destination_view: u8,
) -> bool {
    if mailbox.inventory_shutdown
        || mailbox.item_movement.pending
        || mailbox.item_movement.dragged.is_some()
        || mailbox.item_movement.prompt.is_some()
    {
        return false;
    }
    mailbox
        .containers
        .plan_move_all(destination_view)
        .and_then(|requests| BulkAttempt::first(requests, Feedback::Container))
        .and_then(|request| mailbox.register_ordered_exchange(commands, request))
        .is_some()
}
