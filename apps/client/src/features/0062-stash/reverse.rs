//! Reverse traversal uses the server's sorted pages and their original row handles.
use super::*;
use oteryn_client_runtime::stash::{
    StashCommand,
    stash::{self, StashAction, StashIntent},
};
use oteryn_session::{CommandStatus, SessionError};

impl Outbox {
    pub(in crate::play) async fn stash_execute(
        &self,
        session: &mut impl Stepper,
        command: &StashCommand,
    ) -> Result<StashResponse, SessionError> {
        let (reverse, last, source) = {
            let mut mailbox = lock(&self.0);
            (
                mailbox.stash.reverse,
                mailbox.stash.last_server_page,
                mailbox.stash_stow_source.take(),
            )
        };
        let (_, filter) = stash::decode_stash_query(&command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        let page_command = |page, action| {
            StashCommand::filtered(StashIntent { page, action }, filter.clone())
                .ok_or(SessionError::SessionUnusable)
        };
        let logical = command.intent.page;
        let mut last = last.unwrap_or(0);
        let mut physical = if reverse {
            last.saturating_sub(logical)
        } else {
            logical
        };
        if command.intent.action != StashAction::Browse {
            let mut page = session
                .stash(&page_command(physical, StashAction::Browse)?)
                .await?;
            let opened = matches!(
                page.status,
                CommandStatus::Accepted | CommandStatus::DuplicateReplay
            ) && page.reply.outcome == stash::StashOutcome::Opened
                && page.reply.page == physical;
            let current = match command.intent.action {
                StashAction::Withdraw { row, .. } => page
                    .reply
                    .rows
                    .iter()
                    .any(|entry| entry.handle == row && !entry.migration_required),
                _ => source.is_some_and(|item| {
                    command.intent.action.stow_handle() == Some(item.handle)
                        && oteryn_client_ui::depot::deposit_items(
                            &oteryn_client_ui::depot::DepotPanel {
                                items: session.depot_items(),
                                ..Default::default()
                            },
                        )
                        .contains(&item)
                }),
            };
            if !opened || !current || self.logout_pending() {
                if opened {
                    page.reply.outcome = stash::StashOutcome::Stale;
                }
                if reverse {
                    page.reply.rows.reverse();
                    page.reply.has_more = physical > 0;
                }
                page.reply.page = logical;
                return Ok(page);
            }
        }
        let mut response = session
            .stash(&page_command(physical, command.intent.action)?)
            .await?;
        if !reverse {
            return Ok(response);
        }
        // The mutation may have created a new final page, or removed the last row.
        // Keep its receipt while read-only probes locate the new end.
        let initial_physical = physical;
        let committed =
            (response.reply.outcome == stash::StashOutcome::Committed).then(|| response.clone());
        let browse_result = async {
            if (logical == 0 && command.intent.action == StashAction::Browse) || committed.is_some()
            {
                // Find the final page in logarithmic reads. Never repeat a stow or withdrawal.
                let mut low = 0;
                let mut high = None;
                for _ in 0..32 {
                    if self.logout_pending() {
                        return Err(SessionError::LogoutInterrupted { sent: true });
                    }
                    if !matches!(
                        response.reply.outcome,
                        stash::StashOutcome::Opened | stash::StashOutcome::Committed
                    ) {
                        break;
                    }
                    if response.reply.has_more {
                        low = physical.saturating_add(1).min(stash::MAX_STASH_PAGE);
                    } else if !response.reply.rows.is_empty() || physical == 0 {
                        last = physical;
                        break;
                    } else {
                        high = Some(physical - 1);
                    }
                    let next = high.map_or_else(
                        || {
                            physical
                                .saturating_mul(2)
                                .max(low)
                                .min(stash::MAX_STASH_PAGE)
                        },
                        |end| low + end.saturating_sub(low) / 2,
                    );
                    if next == physical {
                        last = physical;
                        break;
                    }
                    physical = next;
                    response = session
                        .stash(&page_command(physical, StashAction::Browse)?)
                        .await?;
                }
                let target = last.saturating_sub(logical);
                if committed.is_some() && physical != target {
                    physical = target;
                    response = session
                        .stash(&page_command(target, StashAction::Browse)?)
                        .await?;
                }
                let mut mailbox = lock(&self.0);
                if mailbox.logout_pending() {
                    return Err(SessionError::LogoutInterrupted { sent: true });
                }
                mailbox.stash.last_server_page = Some(last);
            }
            Ok::<(), SessionError>(())
        }
        .await;
        if let Err(error) = browse_result {
            if matches!(error, SessionError::LogoutInterrupted { .. }) {
                return Err(error);
            }
            let Some(receipt) = committed.as_ref() else {
                return Err(error);
            };
            response = receipt.clone();
            physical = initial_physical;
            last = physical.saturating_add(logical);
        }
        if let Some(receipt) = committed {
            if !matches!(
                response.reply.outcome,
                stash::StashOutcome::Opened | stash::StashOutcome::Committed
            ) {
                physical = initial_physical;
                response.reply.rows = receipt.reply.rows;
            }
            response.reply.outcome = receipt.reply.outcome;
            response.reply.stowed_quantity = receipt.reply.stowed_quantity;
            response.reply.transaction = receipt.reply.transaction;
            response.status = receipt.status;
        }
        response.reply.rows.reverse();
        response.reply.has_more = physical > 0
            && matches!(
                response.reply.outcome,
                stash::StashOutcome::Opened | stash::StashOutcome::Committed
            );
        response.reply.page = last.saturating_sub(physical);
        Ok(response)
    }
}
