//! Connection-local command state for the server's managed-container quote.
#![cfg(bevy_shell)]

use crate::play::{
    Outbox, PlayLink,
    mailbox::{
        Mailbox, lock,
        logout::{
            ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
            ExchangeReduction, ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
        },
    },
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use crate::play::mailbox::outcome_notices::{Family, Receipt};
use oteryn_session::container_batch::{self as wire, Reply, Request};
use oteryn_session::{CommandStatus, GatedCommandResult, ItemHandle};
use std::num::NonZeroU64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Previewing,
    Preview { command: NonZeroU64, stacks: u32 },
    Confirming,
    Moved(u32),
    Refused,
    Uncertain,
}

#[derive(Debug, Default)]
pub(in crate::play) struct State {
    selected: bool,
    pub(in crate::play) active: Option<(u64, Status)>,
}

impl Outbox {
    pub(in crate::play) fn managed_move_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        if mailbox.owns_exchange_slot(ExchangeSlot::ManagedMove) {
            mailbox.managed_move.selected = selected;
        } else {
            mailbox.managed_move = State {
                selected,
                active: None,
            };
        }
    }
}

impl State {
    pub(in crate::play) fn confirming(&self) -> bool {
        matches!(self.active, Some((_, Status::Confirming)))
    }

    fn settle(&mut self, result: &GatedCommandResult) {
        let state = self;
        let Some((id, phase @ (Status::Previewing | Status::Confirming))) = state.active else {
            return;
        };
        let status = match (
            phase,
            result.status,
            Reply::decode(&result.payload),
            NonZeroU64::new(result.command_id),
        ) {
            (
                Status::Previewing,
                CommandStatus::Accepted,
                Some(Reply::Preview(stacks)),
                Some(command),
            ) => Status::Preview { command, stacks },
            (Status::Confirming, CommandStatus::Accepted | CommandStatus::DuplicateReplay, Some(Reply::Committed(stacks)), _) => {
                Status::Moved(stacks)
            }
            _ => Status::Refused,
        };
        state.active = Some((id, status));
    }
}

impl PlayLink {
    pub fn managed_move_available(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.managed_move.selected
            && !matches!(
                mailbox.managed_move.active,
                Some((_, Status::Previewing | Status::Confirming))
            )
    }

    pub fn managed_move_status(&self, id: u64) -> Option<Status> {
        lock(&self.mailbox)
            .managed_move
            .active
            .filter(|(request, _)| *request == id)
            .map(|(_, status)| status)
    }

    pub fn managed_move(
        &self,
        id: u64,
        source: ItemHandle,
        recursive: bool,
        confirm: bool,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked()
            || !mailbox.managed_move.selected
            || mailbox.containers.pending
            || mailbox.containers.bulk.pending
            || mailbox.item_movement.pending
            || mailbox.owns_exchange_slot(ExchangeSlot::ItemMove)
            || !mailbox.containers.views.as_ref().is_some_and(|views| {
                views
                    .views
                    .iter()
                    .any(|view| view.container_handle == source && view.browse.is_none())
            })
        {
            return false;
        }
        let (request, next) = match (confirm, mailbox.managed_move.active) {
            (true, Some((request, Status::Preview { command, .. }))) if request == id => {
                (Request::Confirm { preview: command }, Status::Confirming)
            }
            (false, Some((_, Status::Previewing | Status::Confirming))) | (true, _) => {
                return false;
            }
            (false, _) => (Request::Preview { source, recursive }, Status::Previewing),
        };
        let projection = ManagedMove {
            id,
            source,
            previous: mailbox.managed_move.active,
            phase: next,
        };
        let sent = mailbox
            .register_ordered_exchange(
                &self.commands,
                ExchangeRequest {
                    kind: ExchangeKind::ActionContinuation,
                    command: ExchangeCommand::Feature(FeatureCommand {
                        capability: wire::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
                        kind: wire::COMMAND_TYPE_MANAGED_CONTAINER_MOVE,
                        payload: request.encode(),
                    }),
                    stamp: None,
                    recovery: None,
                    projection: Box::new(projection),
                },
            )
            .is_some();
        if !sent {
            // A step is still unanswered: the window closes, so the screen says why.
            mailbox.containers.feedback = Some(tr!("Not sent. Try again."));
        }
        sent
    }
}

#[derive(Debug)]
struct ManagedMove {
    id: u64,
    source: ItemHandle,
    previous: Option<(u64, Status)>,
    phase: Status,
}

impl ExchangeProjection for ManagedMove {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::ManagedMove)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        if mailbox.managed_move.active != self.previous {
            return false;
        }
        mailbox.managed_move.active = Some((self.id, self.phase));
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.managed_move.active == Some((self.id, self.phase))
            && mailbox.containers.views.as_ref().is_some_and(|views| {
                views
                    .views
                    .iter()
                    .any(|view| view.container_handle == self.source && view.browse.is_none())
            })
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        if let ExchangeReply::Feature(reply) = reply {
            if self.phase == Status::Confirming {
                match (reply.status, Reply::decode(&reply.payload)) {
                    (CommandStatus::Accepted | CommandStatus::DuplicateReplay, Some(Reply::Committed(stacks))) => {
                        Receipt::report(mailbox, lfmt!("Moved {}. {} remaining.", stacks, 0));
                    }
                    _ => mailbox.connection.notices.confirm(
                        ExchangeSlot::ManagedMove,
                        tr!("The server refused the request"),
                    ),
                }
            }
            if current {
                mailbox.managed_move.settle(&reply);
            }
        }
        ExchangeReduction::Applied
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        let uncertain = sent && self.phase == Status::Confirming
            && outcome == ExchangeOutcome::Released(Release::Uncertain);
        if uncertain {
            mailbox.connection.notices.record(Family::ItemMove, id, None);
        }
        if mailbox.managed_move.active == Some((self.id, self.phase)) {
            mailbox.managed_move.active = match outcome {
                ExchangeOutcome::Released(Release::QueueClosed) => self.previous,
                ExchangeOutcome::Released(Release::Uncertain) if uncertain => Some((self.id, Status::Uncertain)),
                ExchangeOutcome::Released(Release::Unavailable) => Some((self.id, Status::Refused)),
                _ => None,
            };
        }
    }
}
