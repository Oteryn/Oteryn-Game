//! Whole-container stow uses the server quote and its original command ID.
use super::*;
use crate::{combat_input::PlayCommand, play::PlayLink};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::stash::{ContainerStow, Intent, StashPanel};
use oteryn_session::container_batch::{
    CAPABILITY_STASH_CONTAINER_V1, COMMAND_TYPE_STASH_CONTAINER, Reply, Request,
};
use oteryn_session::{CommandStatus, GatedCommandResult};
use std::num::NonZeroU64;

impl PlayLink {
    pub(crate) fn stash_container_request(&self, expected: &StashPanel, request: Request) {
        self.stash_container_send(expected, request, true);
    }

    /// `ask` is the stow prompt option at this request; it holds for the quote that answers it.
    pub(crate) fn stash_container_preview(
        &self,
        expected: &StashPanel,
        source: NonZeroU64,
        ask: bool,
    ) {
        let request = Request::Preview {
            source,
            recursive: true,
        };
        self.stash_container_send(expected, request, ask);
    }

    fn stash_container_send(&self, expected: &StashPanel, request: Request, ask: bool) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.stash;
        if &*panel != expected
            || !panel.open
            || !panel.selected
            || !panel.container_selected
            || panel.pending
        {
            return;
        }
        let pending = match (request, panel.container_stow) {
            (
                Request::Preview {
                    source,
                    recursive: true,
                },
                ContainerStow::Idle,
            ) if panel.carried.iter().any(|item| item.handle == source) => {
                ContainerStow::Previewing {
                    source,
                    show_quote: true,
                }
            }
            (Request::Confirm { preview }, ContainerStow::Quoted { id, .. }) if preview == id => {
                ContainerStow::Confirming(preview)
            }
            _ => return,
        };
        let command = FeatureCommand {
            capability: CAPABILITY_STASH_CONTAINER_V1,
            kind: COMMAND_TYPE_STASH_CONTAINER,
            payload: request.encode(),
        };
        if self.commands.send(PlayCommand::Feature(command)).is_ok() {
            panel.pending = true;
            panel.container_stow = pending;
            panel.container_unprompted = !ask;
            panel.feedback = None;
        } else {
            panel.container_stow = ContainerStow::Idle;
            panel.feedback = Some("The session has ended".into());
        }
    }

    /// The option was turned on before this quote arrived, so the player decides.
    pub(crate) fn stash_container_prompt(&self, expected: &StashPanel) {
        let mut mailbox = lock(&self.mailbox);
        if &mailbox.stash == expected {
            mailbox.stash.container_unprompted = false;
        }
    }

    /// The item menu opens the stash window, which confirms the quote as `ask` says.
    pub(crate) fn stash_container_preview_item(&self, source: NonZeroU64, ask: bool) {
        let panel = {
            let mut mailbox = lock(&self.mailbox);
            let stash = &mailbox.stash;
            if mailbox.depot_shutdown
                || !stash.selected
                || !stash.container_selected
                || stash.pending
                || stash.container_stow != ContainerStow::Idle
                || !stash.carried.iter().any(|item| item.handle == source)
            {
                return;
            }
            mailbox.market_shortcut.cancel();
            mailbox.stash.open = true;
            mailbox.stash.clone()
        };
        self.stash_container_preview(&panel, source, ask);
    }

    pub(crate) fn stash_container_cancel(&self, expected: &StashPanel) {
        let mut mailbox = lock(&self.mailbox);
        if &mailbox.stash == expected {
            mailbox.stash.container_stow.discard_quote();
        }
    }

    pub(crate) fn stash_container_refresh(&self, expected: &StashPanel) {
        if expected.container_stowed.is_none() || expected.pending {
            return;
        }
        let mut mailbox = lock(&self.mailbox);
        if &mailbox.stash == expected
            && !Self::stash_enqueue_request(&mut mailbox, &self.commands, Intent::Refresh)
        {
            mailbox.stash.container_stowed = None;
        }
    }
}

impl Outbox {
    pub(in crate::play) fn stash_container_result(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        if command.kind != COMMAND_TYPE_STASH_CONTAINER {
            return;
        }
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.stash;
        let preview = match (Request::decode(&command.payload), panel.container_stow) {
            (
                Some(Request::Preview {
                    source,
                    recursive: true,
                }),
                ContainerStow::Previewing {
                    source: expected,
                    show_quote,
                },
            ) if source == expected => Some(show_quote),
            (Some(Request::Confirm { preview }), ContainerStow::Confirming(id))
                if preview == id =>
            {
                None
            }
            _ => return,
        };
        panel.pending = false;
        panel.container_stow = ContainerStow::Idle;
        if preview == Some(false) || !panel.open {
            return;
        }
        let accepted = matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        );
        match (
            accepted,
            preview,
            Reply::decode(&result.payload),
            NonZeroU64::new(result.command_id),
        ) {
            (true, Some(true), Some(Reply::Preview(quantity)), Some(id)) => {
                panel.container_stow = ContainerStow::Quoted { id, quantity };
            }
            (true, None, Some(Reply::Committed(quantity)), _) => {
                panel.container_stowed = Some(quantity);
            }
            _ => panel.feedback = Some("Sorry, not possible.".into()),
        }
    }

    #[cfg(test)]
    pub(crate) fn bevy_stash_container_selected(&self) {
        lock(&self.0).stash.container_selected = true;
    }

    #[cfg(test)]
    pub(crate) fn bevy_stash_container_reply(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        self.stash_container_result(command, result);
    }
}
