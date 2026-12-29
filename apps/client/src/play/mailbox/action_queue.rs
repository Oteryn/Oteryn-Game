//! What the player does with items while a move waits for its answer. The reference client sends
//! every action at once; here one move is in flight, so what follows it waits and keeps its order.
use super::{Mailbox, lock, logout::ExchangeSlot};
use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        feature_0004_item_view_move::protocol::{Feedback, register_move},
    },
};
use oteryn_client_runtime::inventory::MoveRequest;
use std::collections::VecDeque;
use tokio::sync::mpsc::UnboundedSender;

/// More than a player does before one answer; it bounds a session that never answers.
const LIMIT: usize = 64;

#[derive(Debug)]
enum Queued {
    Move(MoveRequest),
    Command(PlayCommand),
}
#[derive(Debug, Default)]
pub(in crate::play) struct ActionQueue(VecDeque<Queued>);

impl Mailbox {
    fn move_in_flight(&self) -> bool {
        #[cfg(bevy_shell)]
        if self.managed_move.confirming() {
            return true;
        }
        self.connection.move_reservation.is_some()
            || self.owns_exchange_slot(ExchangeSlot::ItemMove)
    }

    /// Sends the move, or keeps it behind the actions before it.
    pub(in crate::play) fn send_move_in_order(
        &mut self,
        commands: &UnboundedSender<PlayCommand>,
        request: MoveRequest,
    ) {
        if self.action_queue.0.is_empty() && !self.move_in_flight() {
            self.item_movement.pending = false;
            register_move(self, commands, request, Feedback::Item);
        } else if self.action_queue.0.len() < LIMIT {
            self.action_queue.0.push_back(Queued::Move(request));
        }
    }

    /// Sends the command, or keeps it behind the moves before it; false when the session ended.
    pub(in crate::play) fn send_in_order(
        &mut self,
        commands: &UnboundedSender<PlayCommand>,
        command: PlayCommand,
    ) -> bool {
        if self.action_queue.0.is_empty() {
            return commands.send(command).is_ok();
        }
        let room = self.action_queue.0.len() < LIMIT;
        if room {
            self.action_queue.0.push_back(Queued::Command(command));
        }
        room
    }

    fn run_queued(&mut self, commands: &UnboundedSender<PlayCommand>) {
        if self.inventory_shutdown || self.world_input_blocked() {
            // What was meant for the character before its death or logout is void.
            self.action_queue.0.clear();
            return;
        }
        while !self.action_queue.0.is_empty() {
            if matches!(self.action_queue.0.front(), Some(Queued::Move(_))) && self.move_in_flight()
            {
                return;
            }
            match self.action_queue.0.pop_front() {
                Some(Queued::Move(request)) => {
                    self.item_movement.pending = false;
                    register_move(self, commands, request, Feedback::Item);
                }
                Some(Queued::Command(command)) => {
                    if commands.send(command).is_err() {
                        self.action_queue.0.clear();
                    }
                }
                None => return,
            }
        }
    }
}

impl PlayLink {
    /// Sends the actions whose turn has come; the frame loop calls it.
    #[cfg(bevy_shell)]
    pub(crate) fn run_queued_actions(&self) {
        lock(&self.mailbox).run_queued(&self.commands);
    }
    #[cfg(all(test, bevy_shell))]
    pub(crate) fn queued_actions(&self) -> usize {
        lock(&self.mailbox).action_queue.0.len()
    }
}
