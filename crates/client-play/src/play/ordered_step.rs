use super::mailbox::{
    Mailbox,
    logout::{
        ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest, Release,
    },
};
use super::{PlayLink, mailbox::lock, step_direction};
use crate::input::StepDir;
use oteryn_session::{CommandStatus, StepDirection, StepDisposition, StepOutcome};
use tokio::time::Instant;

#[derive(Debug)]
struct StepAttempt {
    direction: StepDirection,
    attempt: u32,
    /// `Mailbox::steps_replaced` when the player asked for the step.
    replaced: u64,
    /// The answer that the repeat waits after. It ends the step when no repeat goes out.
    last: Option<Box<StepOutcome>>,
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

fn unanswered() -> StepOutcome {
    StepOutcome {
        command_id: 0,
        status: CommandStatus::Rejected,
        disposition: StepDisposition::Rejected,
        step_wait_ms: 0,
        result_server_sequence: 0,
        world_spatial_delta: None,
        world_object_overlay_delta: None,
        gate_message_id: None,
    }
}

impl PlayLink {
    pub(super) fn try_ordered_step(&self, direction: StepDir) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let request = StepAttempt {
            direction: step_direction(direction),
            attempt: 1,
            replaced: mailbox.steps_replaced,
            last: None,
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

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        self.attempt == 1 || self.replaced == mailbox.steps_replaced
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        match outcome {
            ExchangeOutcome::Released(Release::Stale) => {
                if let Some(last) = self.last.take() {
                    mailbox.apply_step_outcome(*last);
                }
            }
            // No answer will come. The step counts as refused, so the keys move the player
            // again; if the server did take it, its own delta places the player.
            ExchangeOutcome::Released(Release::Uncertain) => {
                mailbox.apply_step_outcome(self.last.take().map_or_else(unanswered, |last| *last));
            }
            _ => {}
        }
    }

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
        let replaced = self.replaced != mailbox.steps_replaced;
        if outcome.disposition == StepDisposition::TooEarly
            && !replaced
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
                    replaced: self.replaced,
                    last: Some(Box::new(outcome)),
                }
                .request(Some(Instant::now() + delay)),
            );
        }
        mailbox.movement_feedback = None;
        mailbox.action_feedback = Some(
            detail
                .map(|value| oteryn_client_ui::localization::tr(value.reference_message()))
                .or_else(|| match outcome.disposition {
                    StepDisposition::Moved => None,
                    StepDisposition::TooEarly if replaced => None,
                    StepDisposition::Blocked => Some(tr!("The way is blocked.")),
                    StepDisposition::Rejected => Some(tr!("Movement refused.")),
                    StepDisposition::TooEarly => Some(tr!("Wait before moving again.")),
                }),
        );
        mailbox.apply_step_outcome(outcome);
        mailbox.connection.marks_poll.demand_refresh();
        ExchangeReduction::Applied
    }
}
