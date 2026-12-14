use crate::{combat_input::PlayCommand, play::mailbox::{
    Mailbox, logout::{ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
        TerminalDisposition,
    },
}};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::training::Intent;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
struct TrainingExchange {
    command: FeatureCommand,
}

pub(super) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: FeatureCommand,
    intent: Intent,
) {
    let kind = match intent {
        Intent::Offline | Intent::ChooseSkill(_) => ExchangeKind::Terminal,
        Intent::CompareSkills | Intent::Status => ExchangeKind::Read,
        Intent::Start | Intent::Stop => ExchangeKind::Mutation,
    };
    mailbox.register_fifo_exchange(commands, ExchangeRequest {
        kind,
        command: command.clone(),
        stamp: None,
        recovery: None,
        projection: Box::new(TrainingExchange { command }),
    });
}

impl ExchangeProjection for TrainingExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Training)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        oteryn_client_ui::training::request(&mut mailbox.properties.training, self.command.kind)
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let panel = &mailbox.properties.training;
        panel.pending && panel.pending_kind == self.command.kind
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn ends_before_drain(&self, mailbox: &Mailbox, reply: &ExchangeReply) -> bool {
        if let ExchangeReply::Feature(reply) = reply {
            return oteryn_client_ui::training::apply(
                &mut mailbox.properties.training.clone(),
                &self.command,
                reply,
            );
        }
        false
    }

    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, _: bool) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else {
            return ExchangeReduction::Applied;
        };
        if super::super::protocol::apply_to_mailbox(mailbox, &self.command, &reply) {
            return ExchangeReduction::Terminal(TerminalDisposition::Training);
        }
        use oteryn_client_runtime::raw_feature::{loop_training as training, training_result};
        if self.command.kind == training::COMMAND_TYPE_EXERCISE_TRAINING
            && !matches!(training::decode_exercise_training(&self.command.payload), Ok(training::ExerciseIntent::Status))
            && training_result(&reply.payload).is_some_and(|result| matches!(result.disposition, 1 | 2))
            && matches!(reply.status, oteryn_session::CommandStatus::Accepted | oteryn_session::CommandStatus::DuplicateReplay)
        {
            mailbox.connection.notices.confirm(ExchangeSlot::Training, &mailbox.properties.training.feedback);
        }
        ExchangeReduction::Applied
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, _: ExchangeId, outcome: ExchangeOutcome, sent: bool) {
        if matches!(outcome, ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)) {
            return;
        }
        let panel = &mut mailbox.properties.training;
        panel.pending = false;
        if let ExchangeOutcome::Released(reason) = outcome {
            match reason {
                Release::QueueClosed => panel.failed(tr!("The session has ended")),
                Release::Unavailable => panel.failed(tr!("Unavailable in this session")),
                Release::Uncertain if sent => panel.failed("The outcome is unknown. Refresh before retrying."),
                _ => {}
            }
        }
    }
}
