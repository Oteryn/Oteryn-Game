//! What the player does with items while a move waits for its answer. The reference client sends
//! every action at once; here one move is in flight, so what follows it waits and keeps its order.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
use super::lock;
use super::{Mailbox, logout::ExchangeSlot};
use crate::{
    combat_input::PlayCommand,
    play::{
        feature_0004_item_view_move::protocol::{Feedback, register_move},
        feature_0014_container_tree::input::bulk,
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
    /// The contents of a container.
    Bulk(Vec<MoveRequest>),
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
            self.item_movement.feedback = None;
            register_move(self, commands, request, Feedback::Item);
        } else if self.action_queue.0.len() < LIMIT {
            self.action_queue.0.push_back(Queued::Move(request));
        } else {
            self.item_movement.feedback = Some(tr!("Not sent. Try again."));
        }
    }

    /// Moves the contents of a container, after the step or move that is still unanswered.
    pub(in crate::play) fn send_bulk_in_order(
        &mut self,
        commands: &UnboundedSender<PlayCommand>,
        requests: Vec<MoveRequest>,
    ) -> bool {
        if self.action_queue.0.is_empty() && !self.move_in_flight() && !self.paced_in_flight() {
            return bulk::register(self, commands, requests);
        }
        let room = self.action_queue.0.len() < LIMIT;
        if room {
            self.action_queue.0.push_back(Queued::Bulk(requests));
        } else {
            self.item_movement.feedback = Some(tr!("Not sent. Try again."));
        }
        room
    }

    /// Asks for a container after the actions before it; the answers come back in that order.
    /// False when it was not sent, which the container panel then says.
    pub(in crate::play) fn send_container_view(
        &mut self,
        commands: &UnboundedSender<PlayCommand>,
        intent: oteryn_session::container_tree::ContainerViewIntent,
    ) -> bool {
        let sent = self.send_in_order(commands, PlayCommand::ContainerView(intent));
        if !sent && commands.is_closed() {
            self.containers.end();
        } else if !sent {
            // Too many actions wait already.
            self.containers.dropped(intent, tr!("Not sent. Try again."));
        }
        sent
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

    /// Drops the waiting actions and hands their panels back, because no answer comes for them.
    pub(in crate::play::mailbox) fn drop_queued_actions(&mut self) {
        for queued in std::mem::take(&mut self.action_queue.0) {
            match queued {
                Queued::Bulk(_) => {}
                Queued::Move(_) if self.move_in_flight() => {}
                Queued::Move(_) => self.item_movement.pending = false,
                Queued::Command(command) if self.scope_pending => {
                    self.settle_retired_scope(command);
                }
                Queued::Command(command) => {
                    self.settle_unsent(command, super::logout::unsent::Fate::NotSent);
                }
            }
        }
    }

    /// Sends the actions whose turn has come.
    pub(super) fn run_queued(&mut self, commands: &UnboundedSender<PlayCommand>) {
        if self.action_queue.0.is_empty() {
            return;
        }
        if self.inventory_shutdown || self.world_input_blocked() {
            // What was meant for the character before its death or logout is void.
            self.drop_queued_actions();
            return;
        }
        while let Some(front) = self.action_queue.0.front() {
            let waits = match front {
                Queued::Move(_) => self.move_in_flight(),
                Queued::Bulk(_) => self.move_in_flight() || self.paced_in_flight(),
                Queued::Command(_) => false,
            };
            if waits {
                return;
            }
            match self.action_queue.0.pop_front() {
                Some(Queued::Move(request)) => {
                    self.item_movement.pending = false;
                    register_move(self, commands, request, Feedback::Item);
                }
                Some(Queued::Bulk(requests)) => {
                    // The mark of a move asked for later must not refuse this earlier transfer.
                    let later = std::mem::take(&mut self.item_movement.pending);
                    if !bulk::register(self, commands, requests) {
                        self.item_movement.pending = later;
                        self.item_movement.feedback = Some(tr!("Not sent. Try again."));
                    }
                }
                Some(Queued::Command(command)) => {
                    if commands.send(command).is_err() {
                        self.drop_queued_actions();
                    }
                }
                None => return,
            }
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::PlayLink {
    pub fn queued_actions(&self) -> usize {
        lock(&self.mailbox).action_queue.0.len()
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
mod tests {
    use super::*;
    use crate::play::play_channel;
    use oteryn_client_runtime::{
        container_tree::ContainerViewIntent,
        inventory::{ItemHandle, ItemMoveDestination},
    };

    /// The bag waits behind two moves when the logout drops them all. The refused logout leaves
    /// the player in the world, where the same bag opens again.
    #[test]
    fn a_bag_dropped_with_the_queue_opens_again_after_a_refused_logout() {
        let (link, mut commands, outbox) = play_channel();
        outbox.container_initialize(Some(Default::default()));
        for _ in 0..2 {
            lock(&link.mailbox).send_move_in_order(
                &link.commands,
                MoveRequest {
                    source: ItemHandle::MIN,
                    destination: ItemMoveDestination::MainBackpack,
                    count: None,
                },
            );
        }
        assert!(link.container_open(ItemHandle::MAX));
        assert_eq!(link.queued_actions(), 2, "a move and the opening wait");
        assert!(link.container_panel().pending);
        link.request_logout();
        let _ = link.poll();
        assert_eq!(link.queued_actions(), 0);
        assert!(!link.container_panel().pending);
        outbox.logout_refused(None);
        while commands.try_recv().is_ok() {}
        assert!(link.container_open(ItemHandle::MAX));
        assert_eq!(
            commands.try_recv().ok(),
            Some(PlayCommand::ContainerView(ContainerViewIntent::Open {
                handle: ItemHandle::MAX,
                replace_view: None,
            }))
        );
    }

    /// The answers to container requests are told apart by their order alone.
    #[test]
    fn a_shortcut_that_opens_a_bag_waits_like_every_other_opening() {
        let (link, mut commands, outbox) = play_channel();
        outbox.container_initialize(Some(Default::default()));
        for _ in 0..2 {
            lock(&link.mailbox).send_move_in_order(
                &link.commands,
                MoveRequest {
                    source: ItemHandle::MIN,
                    destination: ItemMoveDestination::MainBackpack,
                    count: None,
                },
            );
        }
        assert!(commands.try_recv().is_ok(), "the first move");
        let open = ContainerViewIntent::Open {
            handle: ItemHandle::MAX,
            replace_view: None,
        };
        assert!(lock(&link.mailbox).send_container_view(&link.commands, open));
        assert!(commands.try_recv().is_err());
        assert_eq!(link.queued_actions(), 2);
    }

    /// The move before it can still bring the item to its place.
    #[test]
    fn an_item_used_by_key_waits_for_the_moves_before_it() -> Result<(), Box<dyn std::error::Error>>
    {
        use crate::play::{BarAction, CustomAction, ItemUseMode, ObjectTarget};
        use oteryn_input_actions::{
            ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
        };
        let (link, mut commands, outbox) = play_channel();
        let play = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
        let definition = std::num::NonZeroU32::new(256).ok_or("definition")?;
        outbox.inventory_initialize(
            Some(oteryn_session::CharacterInventory {
                entries: vec![oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: ItemHandle::MIN,
                    item_definition_ref: definition,
                    count: std::num::NonZeroU32::MIN,
                    sub_type: 0,
                }],
                ..Default::default()
            }),
            true,
        );
        outbox.targeting_initialize(true);
        assert!(link.bind_action_key(0, "SUPER+ALT+F11"));
        assert!(link.assign_bar_action(
            0,
            BarAction::Use {
                definition,
                sub_type: None,
                mode: ItemUseMode::Use,
            }
        ));
        for _ in 0..2 {
            lock(&link.mailbox).send_move_in_order(
                &link.commands,
                MoveRequest {
                    source: ItemHandle::MIN,
                    destination: ItemMoveDestination::MainBackpack,
                    count: None,
                },
            );
        }
        assert!(commands.try_recv().is_ok(), "the first move");
        assert_eq!(link.queued_actions(), 1);
        assert!(link.custom_hotkeys_input(&[NormalizedInputEvent::Key {
            code: KeyCode::new(68)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Super).with(Modifier::Alt),
            repeat: false,
        }]));
        assert!(commands.try_recv().is_err(), "the bar went first");
        assert_eq!(link.queued_actions(), 2);
        lock(&link.mailbox).world_context.pending = false;
        assert!(link.custom_hotkey_action(
            &play,
            &CustomAction::Object {
                definition: definition.get(),
                sub_type: 0,
                target: ObjectTarget::Use,
            }
        ));
        assert!(commands.try_recv().is_err(), "the hotkey went first");
        assert_eq!(link.queued_actions(), 3);
        Ok(())
    }
}
