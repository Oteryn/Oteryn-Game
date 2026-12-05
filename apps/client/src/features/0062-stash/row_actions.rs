//! Commands against a server-issued row on the displayed stash page.
use super::*;
use crate::{combat_input::PlayCommand, play::PlayLink};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::stash::StashPanel;
use oteryn_session::{CommandStatus, GatedCommandResult, stash};

impl PlayLink {
    pub(crate) fn stash_row_action(&self, expected: &StashPanel, intent: stash::StashRowIntent) {
        let mut mailbox = lock(&self.mailbox);
        if &mailbox.stash != expected
            || !expected.open
            || !expected.selected
            || !expected.actions_selected
            || expected.pending
            || !expected
                .rows
                .iter()
                .any(|row| row.handle == intent.row && !row.migration_required)
            || (intent.action == stash::StashRowAction::Market && !mailbox.market.selected)
            || (intent.action.changes_loot_list() && !mailbox.discovery.loot.selected)
        {
            return;
        }
        let Ok(payload) = stash::encode_stash_row_intent(intent) else {
            return;
        };
        let panel = &mut mailbox.stash;
        panel.feedback = None;
        panel.market_definition = None;
        if self
            .commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: stash::CAPABILITY_STASH_ACTIONS_V1,
                kind: stash::COMMAND_TYPE_STASH_ROW_ACTION,
                payload,
            }))
            .is_ok()
        {
            panel.pending = true;
            panel.row_action = Some(intent);
        } else {
            panel.feedback = Some("The session has ended".into());
        }
    }

    pub(crate) fn stash_open_row_market(&self) {
        let definition = lock(&self.mailbox).stash.market_definition.take();
        if let Some(definition) = definition {
            if self.market_available()
                && self.market_query(oteryn_client_ui::market::details::Query::Book {
                    definition: definition.get(),
                    page: 0,
                })
            {
                self.market_set_open(true);
            } else {
                lock(&self.mailbox).stash.feedback = Some("Could not open the Market item".into());
            }
        }
    }
}

impl Outbox {
    pub(in crate::play) fn stash_row_result(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        if command.kind != stash::COMMAND_TYPE_STASH_ROW_ACTION {
            return;
        }
        let Ok(intent) = stash::decode_stash_row_intent(&command.payload) else {
            return;
        };
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.stash;
        if panel.row_action != Some(intent) {
            return;
        }
        panel.pending = false;
        panel.row_action = None;
        if !panel.open {
            return;
        }
        let definition = stash::decode_stash_row_result(&result.payload);
        panel.feedback = Some(
            match (result.status, definition, intent.action) {
                (
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay,
                    Ok(definition),
                    stash::StashRowAction::Market,
                ) => {
                    panel.market_definition = Some(definition);
                    return;
                }
                (
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay,
                    Ok(_),
                    stash::StashRowAction::LootAdd,
                ) => "Item added to the quick-loot filter",
                (
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay,
                    Ok(_),
                    stash::StashRowAction::LootRemove,
                ) => "Item removed from the quick-loot filter",
                _ => "Stash row action refused. Refresh the stash and try again.",
            }
            .into(),
        );
    }

    #[cfg(test)]
    pub(crate) fn bevy_stash_row_reply(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        self.stash_row_result(command, result);
    }

    #[cfg(test)]
    pub(crate) fn bevy_stash_actions_selected(&self) {
        lock(&self.0).stash.actions_selected = true;
    }
}
