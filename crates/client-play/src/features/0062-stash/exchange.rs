//! Stash preflight, transaction, and reverse-page reads share one reserved panel.
use super::*;
use crate::play::mailbox::logout::{
    ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
    ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
};
use oteryn_client_runtime::{
    raw_feature::FeatureCommand,
    stash::{
        StashCommand,
        stash::{self, StashAction, StashFilter, StashIntent, StashOutcome},
    },
};
use oteryn_session::CommandStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Preflight,
    Main,
    Search,
    Display,
}

#[derive(Clone, Debug)]
pub(in crate::play) struct StashExchange {
    stage: Stage,
    intent: StashIntent,
    filter: Option<StashFilter>,
    source: Option<oteryn_session::ItemEntry>,
    reverse: bool,
    physical: u32,
    initial_physical: u32,
    last: u32,
    low: u32,
    high: Option<u32>,
    probes: u8,
    committed: Option<StashResponse>,
    previous_order: Option<StashOrder>,
    following: bool,
}

impl StashExchange {
    pub(in crate::play) fn visible_source(
        mailbox: &Mailbox,
        handle: oteryn_session::ItemHandle,
    ) -> Option<oteryn_session::ItemEntry> {
        let panel = &mailbox.containers;
        panel
            .views
            .as_ref()?
            .views
            .iter()
            .filter(|view| !panel.page_needs_refresh(view.view_id))
            .flat_map(|view| panel.visible_rows(view))
            .find(|item| item.handle == handle)
            .copied()
    }

    pub(in crate::play) fn begin(
        mailbox: &Mailbox,
        command: StashCommand,
        previous_order: Option<StashOrder>,
    ) -> Option<ExchangeRequest> {
        let (intent, filter) = stash::decode_stash_query(&command.payload).ok()?;
        let reverse = mailbox.stash.reverse && !filter.as_ref().is_some_and(|f| f.stock_order);
        let last = mailbox.stash.last_server_page.unwrap_or(0);
        let physical = if reverse {
            last.saturating_sub(intent.page)
        } else {
            intent.page
        };
        let source = intent.action.stow_handle().and_then(|handle| {
            mailbox
                .stash
                .carried
                .iter()
                .find(|item| item.handle == handle)
                .copied()
                .or_else(|| Self::visible_source(mailbox, handle))
        });
        let stage = if intent.action == StashAction::Browse {
            Stage::Main
        } else {
            Stage::Preflight
        };
        Self {
            stage,
            intent,
            filter,
            source,
            reverse,
            physical,
            initial_physical: physical,
            last,
            low: 0,
            high: None,
            probes: 0,
            committed: None,
            previous_order,
            following: false,
        }
        .request()
    }

    fn request(self) -> Option<ExchangeRequest> {
        let action = if self.stage == Stage::Main {
            self.intent.action
        } else {
            StashAction::Browse
        };
        let kind = match self.stage {
            Stage::Main if action != StashAction::Browse => ExchangeKind::ActionContinuation,
            Stage::Search | Stage::Display => ExchangeKind::ReadContinuation,
            _ => ExchangeKind::Read,
        };
        let payload = stash::encode_stash_query(
            StashIntent {
                page: self.physical,
                action,
            },
            self.filter.as_ref(),
        )
        .ok()?;
        Some(ExchangeRequest {
            kind,
            command: FeatureCommand {
                capability: stash::CAPABILITY_STASH_V1,
                kind: stash::COMMAND_TYPE_STASH_INTENT,
                payload,
            },
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        })
    }
}

impl ExchangeProjection for StashExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Stash)
    }

    fn recover_stash_reverse_probe_decode(&self) -> bool {
        self.committed.is_some() && matches!(self.stage, Stage::Search | Stage::Display)
    }

    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    fn stash_fixture_request(&self) -> Option<StashCommand> {
        StashCommand::filtered(self.intent, self.filter.clone())
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        if !mailbox.stash.selected || mailbox.stash.pending {
            return false;
        }
        mailbox.stash.pending = true;
        if self.committed.is_none() {
            mailbox.stash_receipt_feedback = None;
            if mailbox.stash.asks != oteryn_client_ui::stash::Asks::More {
                mailbox.stash.feedback = None;
            }
        }
        if let Some(previous) = self.previous_order.take() {
            mailbox.stash_previous_order = Some(previous);
        }
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.stash.pending
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        _: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::Stash { response, .. } = reply else {
            if let Some(receipt) = self.committed.take() {
                self.physical = self.initial_physical;
                self.last = self.physical.saturating_add(self.intent.page);
                return self.finish(mailbox, receipt);
            }
            mailbox.stash.container_stowed = None;
            mailbox.restore_stash_order();
            mailbox.stash.feedback = Some(tr!("Stash request refused. Try again.").into());
            return ExchangeReduction::Applied;
        };
        let reduction = match self.stage {
            Stage::Preflight => self.preflight(mailbox, response),
            Stage::Main if !self.reverse => self.finish(mailbox, response),
            Stage::Main if response.reply.outcome == StashOutcome::Committed => {
                // Settle the receipt before asking the destination for any more pages.
                self.committed = Some(response.clone());
                let mut settled = response.clone();
                self.project_reverse(&mut settled);
                mailbox.apply_stash_response(&settled);
                Self::remember_receipt(mailbox);
                self.seek(mailbox, response)
            }
            Stage::Main if self.intent.page == 0 => self.seek(mailbox, response),
            Stage::Search => self.seek(mailbox, response),
            _ => self.finish(mailbox, response),
        };
        self.following = matches!(reduction, ExchangeReduction::Continue(_));
        reduction
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        let continued = self.following
            && matches!(
                outcome,
                ExchangeOutcome::Applied | ExchangeOutcome::Terminal(_)
            );
        match outcome {
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_) => return,
            ExchangeOutcome::Released(reason) => {
                mailbox.stash.container_stowed = None;
                mailbox.restore_stash_order();
                let feedback = match reason {
                    Release::QueueClosed => Some(tr!("The session has ended")),
                    Release::Unavailable => Some(tr!("Unavailable in this session")),
                    Release::Uncertain => {
                        Some(tr!("Stash outcome is unknown. Refresh before retrying."))
                    }
                    _ => None,
                };
                if let Some(message) = feedback {
                    mailbox.stash.feedback = Some(message.into());
                }
            }
            ExchangeOutcome::Applied | ExchangeOutcome::Terminal(_) if !self.following => {
                mailbox.stash_previous_order = None;
            }
            _ => {}
        }
        mailbox.stash.pending = false;
        if !continued {
            mailbox.stash.end_request();
        }
        // An item menu stows without the stash window, so its answer is said on screen.
        if self.intent.action.stow_handle().is_some()
            && !mailbox.stash.open
            && let Some(feedback) = &mailbox.stash.feedback
        {
            mailbox
                .world_context
                .set_feedback(feedback.clone(), std::time::Instant::now());
        }
    }
}

impl StashExchange {
    fn preflight(
        &mut self,
        mailbox: &mut Mailbox,
        mut response: StashResponse,
    ) -> ExchangeReduction {
        let opened = matches!(
            response.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && response.reply.outcome == StashOutcome::Opened
            && response.reply.page == self.physical;
        let current = match self.intent.action {
            StashAction::Withdraw { row, .. } => response
                .reply
                .rows
                .iter()
                .any(|entry| entry.handle == row && !entry.migration_required),
            _ => self.source.is_some_and(|item| {
                mailbox.stash.carried.contains(&item)
                    || (matches!(self.intent.action, StashAction::Stow(_))
                        && Self::visible_source(mailbox, item.handle) == Some(item))
            }),
        };
        if !opened || !current {
            if opened {
                response.reply.outcome = StashOutcome::Stale;
            }
            if self.reverse {
                response.reply.rows.reverse();
                response.reply.has_more = self.physical > 0;
            }
            response.reply.page = self.intent.page;
            mailbox.apply_stash_response(&response);
            return ExchangeReduction::Applied;
        }
        self.stage = Stage::Main;
        self.continue_with(mailbox, response)
    }

    fn seek(&mut self, mailbox: &mut Mailbox, response: StashResponse) -> ExchangeReduction {
        if self.probes < 32
            && matches!(
                response.reply.outcome,
                StashOutcome::Opened | StashOutcome::Committed
            )
        {
            if response.reply.has_more {
                self.low = self.physical.saturating_add(1).min(stash::MAX_STASH_PAGE);
            } else if !response.reply.rows.is_empty() || self.physical == 0 {
                self.last = self.physical;
                return self.seek_complete(mailbox, response);
            } else {
                self.high = Some(self.physical - 1);
            }
            let next = self.high.map_or_else(
                || {
                    self.physical
                        .saturating_mul(2)
                        .max(self.low)
                        .min(stash::MAX_STASH_PAGE)
                },
                |end| self.low + end.saturating_sub(self.low) / 2,
            );
            if next != self.physical {
                self.physical = next;
                self.probes += 1;
                self.stage = Stage::Search;
                return self.continue_with(mailbox, response);
            }
            self.last = self.physical;
        }
        self.seek_complete(mailbox, response)
    }

    fn seek_complete(
        &mut self,
        mailbox: &mut Mailbox,
        response: StashResponse,
    ) -> ExchangeReduction {
        let target = self.last.saturating_sub(self.intent.page);
        if self.committed.is_some() && self.physical != target {
            self.physical = target;
            self.stage = Stage::Display;
            return self.continue_with(mailbox, response);
        }
        self.finish(mailbox, response)
    }

    fn continue_with(&self, mailbox: &mut Mailbox, fallback: StashResponse) -> ExchangeReduction {
        self.clone().request().map_or_else(
            || {
                mailbox.apply_stash_response(&fallback);
                ExchangeReduction::Applied
            },
            |request| ExchangeReduction::Continue(request.into()),
        )
    }

    fn finish(&mut self, mailbox: &mut Mailbox, mut response: StashResponse) -> ExchangeReduction {
        if let Some(receipt) = self.committed.take() {
            if !matches!(
                response.reply.outcome,
                StashOutcome::Opened | StashOutcome::Committed
            ) {
                self.physical = self.initial_physical;
                response.reply.rows = receipt.reply.rows;
            }
            response.reply.outcome = receipt.reply.outcome;
            response.reply.stowed_quantity = receipt.reply.stowed_quantity;
            response.reply.transaction = receipt.reply.transaction;
            response.status = receipt.status;
        }
        if self.reverse {
            self.project_reverse(&mut response);
            if self.probes > 0 || self.intent.page == 0 {
                mailbox.stash.last_server_page = Some(self.last);
            }
        }
        mailbox.apply_stash_response(&response);
        if response.status != CommandStatus::Rejected
            && response.reply.outcome == StashOutcome::AmountLimit
            && self.intent.action.stow_handle().is_some()
        {
            mailbox.stash.feedback =
                Some(tr!("The requested amount exceeds the stash limit.").into());
        }
        if response.reply.outcome == StashOutcome::Committed {
            Self::remember_receipt(mailbox);
        }
        ExchangeReduction::Applied
    }

    fn remember_receipt(mailbox: &mut Mailbox) {
        mailbox
            .stash_receipt_feedback
            .clone_from(&mailbox.stash.feedback);
        if let Some(feedback) = &mailbox.stash_receipt_feedback {
            mailbox
                .connection
                .notices
                .confirm(ExchangeSlot::Stash, feedback);
        }
    }

    fn project_reverse(&self, response: &mut StashResponse) {
        response.reply.rows.reverse();
        response.reply.has_more = self.physical > 0
            && matches!(
                response.reply.outcome,
                StashOutcome::Opened | StashOutcome::Committed
            );
        response.reply.page = self.last.saturating_sub(self.physical);
    }
}
