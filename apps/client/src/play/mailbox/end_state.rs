use super::{Mailbox, PlayEvent, PlayLink, PublicClass, lock};
use crate::play::{
    PlayEnd,
    end::{Diagnostic, TerminalReport},
};
use oteryn_session::SessionError;

#[derive(Debug)]
pub(super) struct TerminalLatch {
    report: TerminalReport,
    ready: bool,
    delivered: bool,
}

impl Mailbox {
    pub(in crate::play) fn terminal_claimed(&self) -> bool {
        self.connection.terminal.is_some()
    }

    pub(super) fn claim_terminal(
        &mut self,
        report: TerminalReport,
        keep_training_batch: bool,
    ) -> bool {
        if self.terminal_claimed() {
            return false;
        }
        self.connection.terminal = Some(TerminalLatch {
            report,
            ready: false,
            delivered: false,
        });
        self.retire_terminal_exchanges(keep_training_batch);
        self.finish_receipt_attempt();
        crate::play::activity_scope::discard_commands(self);
        if let Some(latch) = &mut self.connection.terminal {
            latch.ready = true;
        }
        true
    }

    pub(super) fn claim_fault(&mut self, class: PublicClass, error: Option<&SessionError>) -> bool {
        let mut report = TerminalReport::new(if self.logout_pending() {
            PlayEnd::LogoutUnconfirmed
        } else {
            PlayEnd::Ended(class)
        });
        if let Some(SessionError::ServerProtocolError {
            code,
            connection_trace,
        }) = error
        {
            report.diagnostic = Some(Diagnostic {
                code: *code,
                trace: *connection_trace,
            });
        }
        self.claim_terminal(report, false)
    }

    pub(in crate::play) fn terminal_report(&self) -> Option<&TerminalReport> {
        self.connection.terminal.as_ref().map(|latch| &latch.report)
    }

    pub(super) fn take_terminal_event(&mut self) -> Option<PlayEvent> {
        let latch = self.connection.terminal.as_mut()?;
        if !latch.ready || std::mem::replace(&mut latch.delivered, true) {
            return None;
        }
        Some(match latch.report.end {
            PlayEnd::Ended(class) => PlayEvent::Ended(class),
            PlayEnd::LogoutUnconfirmed => PlayEvent::Ended(PublicClass::SessionUnavailable),
            PlayEnd::LoggedOut => PlayEvent::LoggedOut,
        })
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn terminal_report(&self) -> Option<TerminalReport> {
        lock(&self.mailbox).terminal_report().cloned()
    }

    pub(in crate::play) fn delivered_end(&self, fallback: PlayEnd) -> PlayEnd {
        lock(&self.mailbox)
            .terminal_report()
            .map_or(fallback, |report| report.end)
    }

    pub(in crate::play) fn render_failure(&self) -> Option<PlayEnd> {
        let class = PublicClass::SessionUnavailable;
        let mut mailbox = lock(&self.mailbox);
        mailbox.claim_fault(class, None);
        mailbox.take_terminal_event()?;
        mailbox.terminal_report().map(|report| report.end)
    }
}
