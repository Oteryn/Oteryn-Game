//! Commands against a server-issued row on the displayed stash page.
use super::*;
use crate::{combat_input::PlayCommand, play::PlayLink};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::stash::StashPanel;
use oteryn_session::{CommandStatus, GatedCommandResult, stash};

impl PlayLink {
    pub fn stash_row_action(&self, expected: &StashPanel, intent: stash::StashRowIntent) {
        let mut mailbox = lock(&self.mailbox);
        if &mailbox.stash != expected
            || !expected.open
            || !expected.selected
            || !expected.actions_selected
            || expected.pending
            || !expected.rows.iter().any(|row| {
                row.handle == intent.row
                    && !row.migration_required
                    && (intent.action != stash::StashRowAction::Market || row.can_open_market())
            })
            || (intent.action == stash::StashRowAction::Market && !mailbox.market.selected)
            || (intent.action == stash::StashRowAction::Inspect
                && !mailbox.discovery.inspection.selected)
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
        panel.cyclopedia_definition = None;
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
            panel.row_abandoned = false;
        } else {
            panel.feedback = Some(tr!("The session has ended").into());
        }
    }

    pub fn stash_open_row_market(&self) {
        let definition = lock(&self.mailbox).stash.market_definition.take();
        if let Some(definition) = definition
            && !self.market_open_stash_book(definition.get())
        {
            lock(&self.mailbox).stash.feedback = Some(tr!("Could not open the Market item").into());
        }
    }

    /// Opens the page of the item that the server named for a row, and closes the stash.
    pub fn stash_open_row_cyclopedia(&self) {
        let definition = lock(&self.mailbox).stash.cyclopedia_definition.take();
        if let Some(definition) = definition {
            if self.item_catalogue_show(definition.get()) {
                self.stash_close();
            } else {
                lock(&self.mailbox).stash.feedback =
                    Some(tr!("Could not open the Cyclopedia item").into());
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
        let Ok(intent) = stash::decode_stash_row_intent(&command.payload) else {
            return Ok(false);
        };
        let (browse, reverse) = {
            let mailbox = lock(&self.0);
            let panel = &mailbox.stash;
            if panel.row_action != Some(intent) {
                return Ok(false);
            }
            let browse = preflight::browse(panel, intent.row)
                .ok_or(oteryn_session::SessionError::SessionUnusable)?;
            let reverse = panel.reverse && panel.sort != oteryn_client_ui::stash::Sort::Stock;
            (browse, reverse)
        };
        let page = browse.intent.page;
        let (mut response, opened, valid) = preflight::reopen(session, &browse, intent.row).await?;
        let mut mailbox = lock(&self.0);
        let logout_pending = mailbox.logout_pending();
        let panel = &mut mailbox.stash;
        if panel.row_action != Some(intent) {
            return Ok(false);
        }
        if !valid || !panel.open || logout_pending {
            panel.pending = false;
            panel.row_action = None;
            if panel.open {
                if opened {
                    response.reply.page = panel.page_of(intent.row);
                    if reverse {
                        response.reply.rows.reverse();
                        response.reply.has_more = page > 0;
                    }
                    panel.asks = oteryn_client_ui::stash::Asks::Change;
                    oteryn_client_ui::stash::apply_result(panel, &response);
                    panel.end_request();
                }
                panel.feedback =
                    Some(tr!("Stash row unavailable. Refresh the stash and try again.").into());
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
        let abandoned = std::mem::take(&mut panel.row_abandoned);
        let definition = stash::decode_stash_row_result(&result.payload);
        if matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && let Ok(definition) = &definition
            && intent.action.changes_loot_list()
        {
            mailbox.discovery.loot.apply_stash_filter_edit(
                definition.get(),
                intent.action == stash::StashRowAction::LootAdd,
            );
        }
        let panel = &mut mailbox.stash;
        if !panel.open || abandoned {
            return;
        }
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
                    Ok(definition),
                    stash::StashRowAction::Inspect,
                ) => {
                    panel.cyclopedia_definition = Some(definition);
                    return;
                }
                (
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay,
                    Ok(_),
                    stash::StashRowAction::LootAdd,
                ) => tr!("Item added to the quick-loot filter"),
                (
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay,
                    Ok(_),
                    stash::StashRowAction::LootRemove,
                ) => tr!("Item removed from the quick-loot filter"),
                _ => tr!("Stash row action refused. Refresh the stash and try again."),
            }
            .into(),
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bevy_stash_row_reply(&self, command: &FeatureCommand, result: &GatedCommandResult) {
        self.stash_row_result(command, result);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bevy_stash_actions_selected(&self) {
        lock(&self.0).stash.actions_selected = true;
    }
}
