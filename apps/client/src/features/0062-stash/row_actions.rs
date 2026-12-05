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
    pub(in crate::play) async fn stash_row_preflight(
        &self,
        session: &mut impl Stepper,
        command: &FeatureCommand,
    ) -> Result<bool, oteryn_session::SessionError> {
        use oteryn_client_runtime::stash::StashCommand;
        let Ok(intent) = stash::decode_stash_row_intent(&command.payload) else {
            return Ok(false);
        };
        let (page, reverse, filter) = {
            let mailbox = lock(&self.0);
            let panel = &mailbox.stash;
            if panel.row_action != Some(intent) {
                return Ok(false);
            }
            let page = if panel.reverse {
                panel
                    .last_server_page
                    .unwrap_or(0)
                    .saturating_sub(panel.page)
            } else {
                panel.page
            };
            let filter = stash::StashFilter {
                search: panel.query.trim().into(),
                category: panel.category.trim().into(),
                trader: panel.trader.trim().into(),
                stock_order: panel.sort == oteryn_client_ui::stash::Sort::Stock,
            };
            (page, panel.reverse, filter)
        };
        let browse = StashCommand::filtered(
            stash::StashIntent {
                page,
                action: stash::StashAction::Browse,
            },
            Some(filter),
        )
        .ok_or(oteryn_session::SessionError::SessionUnusable)?;
        let mut response = session.stash(&browse).await?;
        let opened = matches!(
            response.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && response.reply.outcome == stash::StashOutcome::Opened
            && response.reply.page == page;
        let valid = opened
            && response
                .reply
                .rows
                .iter()
                .any(|row| row.handle == intent.row && !row.migration_required);
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.stash;
        if panel.row_action != Some(intent) {
            return Ok(false);
        }
        if !valid || !panel.open {
            panel.pending = false;
            panel.row_action = None;
            if panel.open {
                if opened {
                    response.reply.page = panel.page;
                    if reverse {
                        response.reply.rows.reverse();
                        response.reply.has_more = page > 0;
                    }
                    oteryn_client_ui::stash::apply_result(panel, &response);
                }
                panel.feedback =
                    Some("Stash row unavailable. Refresh the stash and try again.".into());
            }
            return Ok(false);
        }
        Ok(true)
    }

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
