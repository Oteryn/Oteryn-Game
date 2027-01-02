use super::*;
use crate::combat_input::PlayCommand;
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
        ExchangeReply, ExchangeRequest, Release, TerminalDisposition,
        unsent::Fate,
    },
};
use oteryn_client_ui::server_modal::{self as ui, Pending};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

#[derive(Debug)]
enum ModalAttempt {
    Query,
    Answer {
        revision: u64,
        answer: Answer,
        entry: Entry,
        acknowledgement: Option<oneshot::Sender<bool>>,
    },
}

impl ModalAttempt {
    fn prepare(
        &self,
        panel: &mut ui::Panel,
    ) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
        match self {
            Self::Query => ui::query(panel),
            Self::Answer { answer, entry, .. } => ui::answer_with(panel, *answer, entry),
        }
    }

    fn request(self, mailbox: &Mailbox) -> Option<ExchangeRequest> {
        let command = self.prepare(&mut mailbox.server_modal.panel.clone())?;
        Some(ExchangeRequest {
            kind: match self {
                Self::Query => ExchangeKind::Read,
                Self::Answer { .. } => ExchangeKind::Terminal,
            },
            command,
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        })
    }

    fn acknowledge(&mut self, accepted: bool) {
        if let Self::Answer { acknowledgement, .. } = self
            && let Some(sender) = acknowledgement.take()
        {
            let _ = sender.send(accepted);
        }
    }
}

impl Drop for ModalAttempt {
    fn drop(&mut self) {
        self.acknowledge(false);
    }
}

impl ExchangeProjection for ModalAttempt {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Modal)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let state = &mut mailbox.server_modal;
        if let Self::Answer { revision, .. } = self
            && (state.revision != *revision || state.queued)
        {
            return false;
        }
        if self.prepare(&mut state.panel).is_none() {
            return false;
        }
        state.queued = matches!(self, Self::Answer { .. });
        if let Self::Answer { answer, .. } = self {
            mailbox.store_modal_select_attempted(*answer);
        }
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let modal = &mailbox.server_modal;
        match self {
            Self::Query => modal.panel.pending == Some(Pending::Query),
            Self::Answer { revision, answer, .. } => modal.revision == *revision
                && modal.queued
                && modal.panel.pending == Some(Pending::Answer(*answer)),
        }
    }

    fn unanswered(&mut self, mailbox: &mut Mailbox) {
        let text = Fate::Unknown.text();
        let state = &mut mailbox.server_modal;
        if matches!(self, Self::Answer { .. }) {
            // The dialog may be gone on the server: ask now, before the player answers it again.
            state.panel.recheck = true;
            state.panel.feedback = Some(text);
            state.query_now = true;
            return;
        }
        state.poll_unanswered(tokio::time::Instant::now());
        if !std::mem::take(&mut state.panel.recheck) || state.panel.active.is_none() {
            return;
        }
        // Neither the answer nor the check came back. The dialog must not hold the character;
        // a later poll shows it again if the server still waits for it.
        state.panel.active = None;
        state.panel.active_input = None;
        state.revision = state.revision.saturating_add(1);
        mailbox.chat.feedback = Some(text.into());
        #[cfg(bevy_shell)]
        mailbox.window_notice(
            crate::play::feature_local_text_messages::view::NoticeKind::System,
            text.into(),
        );
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn ends_before_drain(&self, mailbox: &Mailbox, reply: &ExchangeReply) -> bool {
        let ExchangeReply::Feature(reply) = reply else { return false };
        matches!(self, Self::Answer { .. }) && {
            let mut panel = mailbox.server_modal.panel.clone();
            ui::apply_result(&mut panel, reply) && panel.logged_out
        }
    }

    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, _: bool) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else { return ExchangeReduction::Applied };
        let state = &mut mailbox.server_modal;
        if matches!(self, Self::Query) {
            state.unanswered_polls = 0;
            state.poll_after = None;
        }
        let previous = state.panel.active.clone();
        let accepted = ui::apply_result(&mut state.panel, &reply);
        if previous != state.panel.active {
            state.revision = state.revision.saturating_add(1);
        }
        let logged_out = state.panel.logged_out;
        state.query_now |= !accepted && !logged_out && matches!(self, Self::Answer { .. });
        let feedback = state.panel.feedback.filter(|_| state.panel.active.is_none());
        if let Some(feedback) = feedback {
            if accepted && matches!(self, Self::Answer { .. }) {
                mailbox.connection.notices.confirm(ExchangeSlot::Modal, feedback);
            }
            mailbox.chat.feedback = Some(feedback.into());
            #[cfg(bevy_shell)]
            mailbox.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                feedback.into(),
            );
        }
        if accepted && let Self::Answer { answer, .. } = self {
            mailbox.apply_store_modal_answer(*answer);
        }
        self.acknowledge(accepted);
        if logged_out {
            ExchangeReduction::Terminal(TerminalDisposition::Ended)
        } else {
            ExchangeReduction::Applied
        }
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, _: ExchangeId, outcome: ExchangeOutcome, _: bool) {
        if matches!(outcome, ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)) {
            return;
        }
        let state = &mut mailbox.server_modal;
        state.queued = false;
        state.panel.pending = None;
        if outcome == ExchangeOutcome::Released(Release::QueueClosed) {
            state.panel.feedback = Some(tr!("The session has ended"));
        }
        self.acknowledge(false);
    }
}

pub(super) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    revision: u64,
    answer: Answer,
    entry: Entry,
    acknowledgement: Option<oneshot::Sender<bool>>,
) -> bool {
    let request = ModalAttempt::Answer { revision, answer, entry, acknowledgement };
    request.request(mailbox).and_then(|request| mailbox.register_fifo_exchange(commands, request)).is_some()
}

pub(super) fn query(mailbox: &mut Mailbox) {
    if let Some(request) = ModalAttempt::Query.request(mailbox) {
        mailbox.register_exchange_locked(true, request);
    }
}
