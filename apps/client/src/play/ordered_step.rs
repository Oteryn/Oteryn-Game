use super::mailbox::{
    Mailbox,
    logout::{
        ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest,
    },
};
use super::{PlayLink, mailbox::lock, step_direction};
use crate::input::StepDir;
use oteryn_session::{StepDirection, StepDisposition};
use tokio::time::Instant;

#[derive(Debug)]
struct StepAttempt {
    direction: StepDirection,
    attempt: u32,
    started: Option<std::time::Instant>,
}

impl StepAttempt {
    fn request(self, not_before: Option<Instant>) -> ExchangeRequest<ExchangeCommand> {
        ExchangeRequest {
            kind: ExchangeKind::ActionContinuation,
            command: ExchangeCommand::Step {
                direction: self.direction,
                not_before,
            },
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        }
    }
}

impl PlayLink {
    pub(super) fn try_ordered_step(&self, direction: StepDir) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let request = StepAttempt {
            direction: step_direction(direction),
            attempt: 1,
            started: None,
        }
        .request(None);
        if mailbox
            .register_ordered_exchange(&self.commands, request)
            .is_none()
        {
            return false;
        }
        oteryn_client_ui::target_move::cancel(&mut mailbox.target_walk);
        true
    }
}

impl ExchangeProjection for StepAttempt {
    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        !mailbox.world_input_blocked()
    }

    fn ordered_dispatch_started(&mut self) {
        self.started.get_or_insert_with(std::time::Instant::now);
    }

    fn current(&self, _: &Mailbox, _: ExchangeId) -> bool {
        true
    }

    fn resolved(&mut self, _: &mut Mailbox, _: ExchangeId, _: ExchangeOutcome, _: bool) {}

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        _: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::Step { outcome, detail } = reply else {
            return ExchangeReduction::Applied;
        };
        if outcome.disposition == StepDisposition::TooEarly
            && self.attempt < oteryn_session::STEP_RETRY_ATTEMPTS
            && !mailbox.world_input_blocked()
            && !mailbox.activity_reset_commands
        {
            let delay = oteryn_session::STEP_RETRY_INITIAL_BACKOFF
                .saturating_mul(2u32.pow(self.attempt - 1));
            return ExchangeReduction::Continue(
                Self {
                    direction: self.direction,
                    attempt: self.attempt + 1,
                    started: self.started,
                }
                .request(Some(Instant::now() + delay)),
            );
        }
        mailbox.movement_feedback = None;
        mailbox.action_feedback = Some(detail.map(|value| value.reference_message()).or_else(
            || match outcome.disposition {
                StepDisposition::Moved => None,
                StepDisposition::Blocked => Some(tr!("The way is blocked.")),
                StepDisposition::Rejected => Some(tr!("Movement refused.")),
                StepDisposition::TooEarly => Some(tr!("Wait before moving again.")),
            },
        ));
        if let Some(started) = self.started {
            mailbox.command_latency = Some((std::time::Instant::now(), started.elapsed()));
        }
        mailbox.apply_step_outcome(outcome);
        mailbox.connection.marks_poll.after_manual_step();
        ExchangeReduction::Applied
    }
}
