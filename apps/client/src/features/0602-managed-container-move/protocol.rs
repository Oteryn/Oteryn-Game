//! Connection-local command state for the server's managed-container quote.
#![cfg(bevy_shell)]

use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayLink, mailbox::lock},
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_protocol_oteryn::container_batch::{self as wire, Reply, Request};
use oteryn_session::{CommandStatus, GatedCommandResult, ItemHandle};
use std::num::NonZeroU64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Previewing,
    Preview { command: NonZeroU64, stacks: u32 },
    Confirming,
    Moved(u32),
    Refused,
}

#[derive(Debug, Default)]
pub(in crate::play) struct State {
    selected: bool,
    pub(in crate::play) active: Option<(u64, Status)>,
}

impl Outbox {
    pub(in crate::play) fn managed_move_initialize(&self, selected: bool) {
        lock(&self.0).managed_move = State {
            selected,
            active: None,
        };
    }

    pub(in crate::play) fn managed_move_result(&self, result: &GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        let state = &mut mailbox.managed_move;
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
            (Status::Confirming, CommandStatus::Accepted, Some(Reply::Committed(stacks)), _) => {
                Status::Moved(stacks)
            }
            _ => Status::Refused,
        };
        state.active = Some((id, status));
    }
}

impl PlayLink {
    pub(crate) fn managed_move_available(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.managed_move.selected
            && !matches!(
                mailbox.managed_move.active,
                Some((_, Status::Previewing | Status::Confirming))
            )
    }

    pub(crate) fn managed_move_status(&self, id: u64) -> Option<Status> {
        lock(&self.mailbox)
            .managed_move
            .active
            .filter(|(request, _)| *request == id)
            .map(|(_, status)| status)
    }

    pub(crate) fn managed_move(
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
        if self
            .commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: wire::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
                kind: wire::COMMAND_TYPE_MANAGED_CONTAINER_MOVE,
                payload: request.encode(),
            }))
            .is_err()
        {
            return false;
        }
        mailbox.managed_move.active = Some((id, next));
        true
    }
}
