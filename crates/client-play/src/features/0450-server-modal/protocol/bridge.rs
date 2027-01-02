//! The shared modal descriptor and its revision belong to the mailbox.
use super::{Answer, Driver, Entry, Panel};
use crate::play::{
    Outbox, PlayLink,
    mailbox::{lock, logout::ExchangeSlot},
};
use std::sync::Arc;

#[path = "exchange.rs"]
mod exchange;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerModalPanel {
    /// Changes whenever the active server descriptor changes, including closure.
    pub revision: u64,
    pub panel: Panel,
    pub queued: bool,
}

#[derive(Debug, Default)]
pub(in crate::play) struct SharedModal {
    revision: u64,
    pub(super) panel: Panel,
    queued: bool,
    /// An answer was just refused: the driver asks again at once instead of at the next poll.
    query_now: bool,
    /// Polls in a row that the server left unanswered, and when the next one may go out. Each
    /// holds the line until its deadline, so they become rare.
    unanswered_polls: u8,
    poll_after: Option<tokio::time::Instant>,
}
impl SharedModal {
    fn poll_unanswered(&mut self, now: tokio::time::Instant) {
        let doublings = self.unanswered_polls.min(4);
        self.unanswered_polls = self.unanswered_polls.saturating_add(1);
        self.poll_after = Some(now + std::time::Duration::from_secs(30_u64 << doublings));
    }

    pub(in crate::play) fn clear(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.panel = Panel::default();
        self.queued = false;
        self.query_now = false;
        self.unanswered_polls = 0;
        self.poll_after = None;
    }

    pub(in crate::play) fn is_active(&self) -> bool {
        self.panel.active.is_some()
    }

    pub(in crate::play) fn input_selected(&self) -> bool {
        self.panel.input
    }
}
impl Outbox {
    pub(in crate::play) fn initialize_modal_selection(
        &self,
        selected: bool,
        defaults: bool,
        input: bool,
    ) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.server_modal.panel;
        panel.selected = selected;
        panel.defaults = defaults;
        panel.input = input;
    }
}

impl Driver {
    pub(in crate::play) fn with_outbox(mut self, outbox: &Outbox) -> Self {
        {
            let mut mailbox = lock(&outbox.0);
            if !mailbox.owns_exchange_slot(ExchangeSlot::Modal) {
                mailbox.server_modal.clear();
                mailbox.server_modal.panel.clone_from(&self.panel);
            }
        }
        self.shared = Some(Arc::clone(&outbox.0));
        self
    }
    pub(in crate::play) fn drive_registered(&mut self) {
        let Some(shared) = &self.shared else { return };
        let mut mailbox = lock(shared);
        let now = tokio::time::Instant::now();
        let poll_due =
            self.next_query <= now && mailbox.server_modal.poll_after.is_none_or(|at| at <= now);
        if (mailbox.server_modal.query_now || poll_due)
            && !mailbox.logout_pending()
        {
            mailbox.server_modal.query_now = false;
            self.next_query = now + std::time::Duration::from_secs(5);
            exchange::query(&mut mailbox);
        }
        let modal = &mailbox.server_modal;
        let Some(dialog) = modal.panel.active.clone() else {
            self.shown = None;
            return;
        };
        if mailbox.shared_frontend || self.shown == Some(dialog.id) {
            return;
        }
        self.shown = Some(dialog.id);
        let revision = modal.revision;
        let input = modal.panel.active_input.clone();
        let remember = modal.panel.input;
        let commands = mailbox.cyclopedia_commands.clone();
        let shared = Arc::downgrade(shared);
        drop(mailbox);
        super::super::view::open(dialog, input, remember, move |answer, entry, ack| {
            let (Some(shared), Some(commands)) = (
                shared.upgrade(),
                commands.as_ref().and_then(|sender| sender.upgrade()),
            ) else {
                let _ = ack.send(false);
                return false;
            };
            exchange::submit(
                &mut lock(&shared),
                &commands,
                revision,
                answer,
                entry,
                Some(ack),
            )
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn fixture_native_submit(
        &self,
        link: &PlayLink,
        answer: Answer,
        acknowledgement: tokio::sync::oneshot::Sender<bool>,
    ) -> bool {
        let mut mailbox = lock(&link.mailbox);
        let revision = mailbox.server_modal.revision;
        exchange::submit(
            &mut mailbox,
            &link.commands,
            revision,
            answer,
            Entry::default(),
            Some(acknowledgement),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn publish(&self, answered: bool) {
        let Some(shared) = &self.shared else {
            return;
        };
        let mut mailbox = lock(shared);
        if mailbox.owns_exchange_slot(ExchangeSlot::Modal) {
            return;
        }
        let state = &mut mailbox.server_modal;
        if state.panel.active != self.panel.active
            || state.panel.active_input != self.panel.active_input
        {
            let Some(next) = state.revision.checked_add(1) else {
                return;
            };
            state.revision = next;
            state.queued = false;
        }
        let background_feedback = self.panel.feedback.filter(|feedback| {
            self.panel.active.is_none()
                && (state.panel.active.is_some() || state.panel.feedback != Some(*feedback))
        });
        state.panel.clone_from(&self.panel);
        if answered {
            state.queued = false;
        }
        if let Some(feedback) = background_feedback {
            mailbox.chat.feedback = Some(feedback.into());
            #[cfg(bevy_shell)]
            mailbox.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                feedback.into(),
            );
        }
    }
}
impl Drop for Driver {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            let mut mailbox = lock(shared);
            if !mailbox.owns_exchange_slot(ExchangeSlot::Modal) {
                mailbox.server_modal.clear();
            }
        }
    }
}
impl PlayLink {
    #[must_use]
    pub fn server_modal_active(&self) -> bool {
        lock(&self.mailbox).server_modal.is_active()
    }

    #[must_use]
    pub fn server_modal_panel(&self) -> Option<ServerModalPanel> {
        let mailbox = lock(&self.mailbox);
        let state = &mailbox.server_modal;
        state.panel.active.as_ref()?;
        Some(ServerModalPanel {
            revision: state.revision,
            panel: state.panel.clone(),
            queued: state.queued,
        })
    }
    /// Validates against the current descriptor and queues at most one answer without blocking.
    pub fn server_modal_submit(&self, revision: u64, answer: Answer, entry: Entry) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.shared_frontend {
            return false;
        }
        exchange::submit(&mut mailbox, &self.commands, revision, answer, entry, None)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) async fn fixture_answer(
    shared: &crate::play::mailbox::SharedMailbox,
    session: &mut impl crate::play::Stepper,
) -> Result<Option<Option<super::Completion>>, oteryn_session::SessionError> {
    let outbox = Outbox(Arc::clone(shared));
    let answer = match lock(shared).server_modal.panel.pending {
        Some(oteryn_client_ui::server_modal::Pending::Answer(answer)) => answer,
        _ => return Ok(None),
    };
    let Some(attempt) = outbox.fixture_take_ordered_slot(ExchangeSlot::Modal) else {
        return Ok(None);
    };
    let raw = session.feature(&attempt.command).await?;
    let raw = crate::play::tests::tests_audit::fixture_feature_exchange(
        &attempt.command,
        &attempt.progress,
        raw,
    )?;
    outbox.hold_exchange_reply(attempt.id, Ok(raw))?;
    let ended = outbox.publish_exchange_reply(attempt.id);
    if ended {
        return Ok(Some(Some(super::Completion::LoggedOut)));
    }
    Ok(Some(
        lock(shared)
            .server_modal
            .panel
            .active
            .is_none()
            .then_some(super::Completion::Answered(answer)),
    ))
}

/// Keeps the real driver's mailbox projection alive for frontend caller tests.
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[must_use]
pub struct BevyServerModalFixture {
    _driver: Driver,
    input_peer: Option<super::tests::AmountPeer>,
}
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl PlayLink {
    pub fn bevy_server_modal_fixture(&self) -> BevyServerModalFixture {
        self.use_shared_frontend();
        let mut driver = Driver::new(true).with_outbox(&Outbox(Arc::clone(&self.mailbox)));
        driver.panel.active = Some(oteryn_client_ui::server_modal::Dialog {
            id: 1,
            title: "Test server dialog".into(),
            message: "Frontend modal gating fixture".into(),
            choices: Vec::new(),
            buttons: vec![(1, "Close".into())],
            default_button: None,
            cancel_button: Some(1),
            image: None,
        });
        driver.publish(false);
        BevyServerModalFixture {
            _driver: driver,
            input_peer: None,
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl PlayLink {
    pub fn bevy_server_modal_input_fixture(
        &self,
    ) -> Result<BevyServerModalFixture, Box<dyn std::error::Error>> {
        self.use_shared_frontend();
        let mut driver = Driver::new(true)
            .with_input(true)
            .with_outbox(&Outbox(Arc::clone(&self.mailbox)));
        let mut peer = super::tests::AmountPeer::default();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(driver.poll(&mut peer))?;
        Ok(BevyServerModalFixture {
            _driver: driver,
            input_peer: Some(peer),
        })
    }
}
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl BevyServerModalFixture {
    pub fn with_defaults(&mut self) {
        self._driver.panel.defaults = true;
        if let Some(dialog) = &mut self._driver.panel.active {
            dialog.default_button = Some(1);
            dialog.buttons.insert(0, (8, "Help".into()));
        }
        self._driver.publish(false);
    }
    /// Asks for a text of several lines, or for nothing at all.
    pub fn with_text(&mut self, editable: bool) {
        use oteryn_client_runtime::server_modal::input::{DialogInput, InputKind, InputValue};
        self._driver.panel.active_input = editable.then(|| DialogInput {
            kind: InputKind::Edit,
            minimum: 0,
            maximum: 120,
            initial: Some(InputValue::Text("First".into())),
        });
        if let Some(dialog) = &mut self._driver.panel.active {
            dialog.buttons.truncate(1);
            dialog.default_button = editable.then_some(1);
            dialog.cancel_button = None;
        }
        self._driver.publish(false);
    }
    pub fn with_choices(&mut self) {
        if let Some(dialog) = &mut self._driver.panel.active {
            dialog.choices = vec![(7, "First".into()), (9, "Second".into())];
        }
        self._driver.publish(false);
    }
    pub fn accepted_input(
        &mut self,
    ) -> Result<
        Option<oteryn_client_runtime::server_modal::input::InputAnswer>,
        Box<dyn std::error::Error>,
    > {
        let peer = self.input_peer.as_mut().ok_or("input fixture peer")?;
        let completion = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(self._driver.poll(peer))?;
        if completion.is_none() {
            return Ok(None);
        }
        let bytes = peer.answer.take().ok_or("accepted driver answer")?;
        Ok(Some(
            oteryn_client_runtime::server_modal::input::InputAnswer::decode(&bytes)
                .map_err(|_| "input answer decode")?,
        ))
    }
}

use crate::play::{
    Stepper,
    mailbox::{
        logout::{ExchangeCommand, ExchangeReply, WireExchange},
        outcome_notices::{Attempt, Receipt},
    },
};
use oteryn_client_runtime::server_modal as wire;
use oteryn_session::CommandStatus;

pub(in crate::play) struct BedAnswerReceipt {
    attempt: Attempt,
    answer: Answer,
    input: bool,
}

impl BedAnswerReceipt {
    pub(in crate::play) fn begin(
        session: &impl Stepper,
        outbox: &Outbox,
        exchange: &WireExchange<ExchangeCommand>,
    ) -> Option<Self> {
        if !session.feature_selected(wire::CAPABILITY_BED_RECEIPT_V1) {
            return None;
        }
        let ExchangeCommand::Feature(command) = &exchange.command else {
            return None;
        };
        if command.kind != wire::COMMAND_TYPE_SERVER_MODAL_ANSWER {
            return None;
        }
        let mailbox = lock(&outbox.0);
        let panel = &mailbox.server_modal.panel;
        let dialog = panel.active.as_ref()?;
        let Some(oteryn_client_ui::server_modal::Pending::Answer(answer)) = panel.pending else {
            return None;
        };
        // The wire descriptor has no modal kind. The bed owner emits this fixed descriptor.
        if dialog.title != "Choose a Skill"
            || dialog.message != "Please choose a skill for offline training:"
            || answer.button_id != 1
            || answer.choice_id.is_none()
        {
            return None;
        }
        let input = panel.input;
        drop(mailbox);
        let attempt = Attempt::new(
            &outbox.0,
            Receipt::Sleep,
            session.next_receipt_key()?,
            exchange.progress.clone(),
        );
        Some(Self {
            attempt,
            answer,
            input,
        })
    }

    pub(in crate::play) fn observe(
        &mut self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        reply: &ExchangeReply,
    ) {
        let ExchangeReply::Feature(reply) = reply else {
            return;
        };
        if reply.status == CommandStatus::Rejected {
            self.attempt.settle_in(mailbox);
            return;
        }
        match oteryn_client_ui::server_modal_input::decode_reply(self.input, &reply.payload) {
            Ok((wire::Reply::AnsweredAndLoggedOut(answer), _))
                if answer == self.answer && reply.status == CommandStatus::Accepted =>
            {
                mailbox.connection.notices.confirm(ExchangeSlot::Modal, tr!("Offline training started."));
                self.attempt.settle_in(mailbox);
            }
            Ok((wire::Reply::Answered(answer), _)) if answer == self.answer => {
                self.attempt.settle_in(mailbox);
            }
            _ => {}
        }
    }
}

impl Outbox {
    pub(in crate::play) async fn recover_bed_sleep(
        &self,
        session: &mut impl Stepper,
    ) -> Result<(), oteryn_session::SessionError> {
        if !session.feature_selected(wire::CAPABILITY_BED_RECEIPT_V1) {
            return Ok(());
        }
        let keys = Receipt::Sleep.pending(&mut lock(&self.0));
        for key in keys {
            let progress = lock(&self.0).receipt_progress();
            let reply = session
                .feature_exchange(&oteryn_client_runtime::raw_feature::FeatureCommand {
                    capability: wire::CAPABILITY_SERVER_MODAL_V1,
                    kind: wire::COMMAND_TYPE_SERVER_MODAL_QUERY,
                    payload: wire::encode_bed_receipt_query(key).to_vec(),
                }, None, &progress)
                .await;
            // The advice stands; the other receipts are still asked for.
            if reply.as_ref().err().is_some_and(|error| self.receipt_unanswered(error)) {
                continue;
            }
            let reply = reply?;
            if reply.status != CommandStatus::Accepted {
                continue;
            }
            let receipt = wire::BedReceiptReply::decode(&reply.payload)
                .ok_or(oteryn_session::FoundationProtocolError::MalformedEnvelope)?;
            let mut mailbox = lock(&self.0);
            if Receipt::Sleep.resolve(&mut mailbox, key) {
                let message = match receipt {
                    wire::BedReceiptReply::Committed { .. } => tr!("Offline training started."),
                    wire::BedReceiptReply::NotFound => tr!("The sleep action did not complete."),
                };
                Receipt::report(&mut mailbox, message);
            }
        }
        Ok(())
    }
}
