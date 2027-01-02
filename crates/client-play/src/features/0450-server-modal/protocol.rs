//! Session-owned modal transport; the window never owns or blocks the socket.
#[cfg(any(test, feature = "test-support"))]
use crate::play::Stepper;
#[cfg(any(test, feature = "test-support"))]
use oteryn_client_ui::server_modal as ui;
use oteryn_client_ui::server_modal::{Answer, Panel};
use oteryn_client_ui::server_modal_input::Entry;
#[cfg(any(test, feature = "test-support"))]
use oteryn_session::SessionError;
#[cfg(any(test, feature = "test-support"))]
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(any(test, feature = "test-support"))]
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Duration, Instant};
#[cfg(any(test, feature = "test-support"))]
pub(super) type Submission = (Answer, oneshot::Sender<bool>);
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::play) enum Completion {
    Answered(Answer),
    LoggedOut,
}
pub(in crate::play) struct Driver {
    shared: Option<crate::play::mailbox::SharedMailbox>,
    panel: Panel,
    #[cfg(any(test, feature = "test-support"))]
    answers: mpsc::Receiver<Submission>,
    #[cfg(any(test, feature = "test-support"))]
    sender: mpsc::Sender<Submission>,
    next_query: Instant,
    shown: Option<u32>,
    /// What the dialog window collected next to the answer (capability 490).
    #[cfg(any(test, feature = "test-support"))]
    entry: Arc<Mutex<Entry>>,
}
impl Driver {
    pub(in crate::play) fn new(selected: bool) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        let (sender, answers) = mpsc::channel(1);
        Self {
            shared: None,
            panel: Panel {
                selected,
                ..Panel::default()
            },
            #[cfg(any(test, feature = "test-support"))]
            answers,
            #[cfg(any(test, feature = "test-support"))]
            sender,
            next_query: Instant::now(),
            shown: None,
            #[cfg(any(test, feature = "test-support"))]
            entry: Arc::default(),
        }
    }
    /// Selects capability 490: dialogs may ask for a value and answers carry it.
    #[must_use]
    pub(in crate::play) fn with_input(mut self, selected: bool) -> Self {
        self.panel.input = selected;
        self
    }
    pub(in crate::play) fn reset_scope(&mut self, selected: bool) {
        // Closing the source receiver also closes its native window and queued answers.
        // A query interrupted by the handoff must not leave Pending::Query set forever.
        *self = Self::new(selected);
        self.next_query = Instant::now() + Duration::from_secs(5);
    }
    #[must_use]
    pub(in crate::play) fn with_defaults(mut self, selected: bool) -> Self {
        self.panel.defaults = selected;
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) async fn poll<T: Stepper>(
        &mut self,
        session: &mut T,
    ) -> Result<Option<Completion>, SessionError> {
        if let Some(shared) = self.shared.clone()
            && let Some(completion) = bridge::fixture_answer(&shared, session).await?
        {
            self.panel = crate::play::mailbox::lock(&shared)
                .server_modal
                .panel
                .clone();
            return Ok(completion);
        }
        if !self.panel.selected {
            return Ok(None);
        }
        let mut completed = None;
        let mut answered = false;
        if let Ok((answer, acknowledged)) = self.answers.try_recv() {
            answered = true;
            let entry =
                std::mem::take(&mut *self.entry.lock().unwrap_or_else(PoisonError::into_inner));
            let accepted = if let Some(command) = ui::answer_with(&mut self.panel, answer, &entry) {
                let result = session.feature(&command).await?;
                ui::apply_result(&mut self.panel, &result)
            } else {
                false
            };
            completed = accepted.then_some(if self.panel.logged_out {
                Completion::LoggedOut
            } else {
                Completion::Answered(answer)
            });
            let _ = acknowledged.send(accepted);
        } else if Instant::now() >= self.next_query {
            self.next_query = Instant::now() + Duration::from_secs(5);
            if let Some(command) = ui::query(&mut self.panel) {
                let result = session.feature(&command).await?;
                ui::apply_result(&mut self.panel, &result);
            }
        }
        if let Some(dialog) = &self.panel.active {
            if self.shown != Some(dialog.id) {
                self.shown = Some(dialog.id);
            }
        } else {
            self.shown = None;
        }
        self.publish(answered);
        Ok(completed)
    }
}
#[cfg(any(test, feature = "test-support"))]
#[path = "tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "protocol/bridge_tests.rs"]
mod bridge_tests;

#[path = "protocol/bridge.rs"]
mod bridge;
pub use bridge::ServerModalPanel;
pub(in crate::play) use bridge::{BedAnswerReceipt, SharedModal};

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub use bridge::BevyServerModalFixture;
