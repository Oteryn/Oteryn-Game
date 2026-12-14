use crate::{combat_input::PlayCommand, play::mailbox::{
    Mailbox, logout::{ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
        TerminalDisposition,
    },
}};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::house_transfer::Intent;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
struct HouseTransferExchange {
    command: FeatureCommand,
}

pub(super) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: FeatureCommand,
    _: Intent,
) {
    let kind = ExchangeKind::Terminal;
    mailbox.register_fifo_exchange(commands, ExchangeRequest {
        kind,
        command: command.clone(),
        stamp: None,
        recovery: None,
        projection: Box::new(HouseTransferExchange { command }),
    });
}

impl ExchangeProjection for HouseTransferExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::HouseTransfer)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        oteryn_client_ui::house_transfer::request(&mut mailbox.properties.house_transfer, self.command.kind)
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let panel = &mailbox.properties.house_transfer;
        panel.pending && panel.pending_kind == self.command.kind
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, _: bool) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else {
            return ExchangeReduction::Applied;
        };
        let panel = &mut mailbox.properties.house_transfer;
        super::super::protocol::apply(panel, &self.command, &reply);
        if super::super::protocol::committed(&self.command, &reply) {
            mailbox.connection.notices.confirm(
                ExchangeSlot::HouseTransfer,
                format!("{}. {}", panel.feedback, panel.summary),
            );
            return ExchangeReduction::Terminal(TerminalDisposition::Handoff);
        }
        ExchangeReduction::Applied
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, _: ExchangeId, outcome: ExchangeOutcome, sent: bool) {
        if matches!(outcome, ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)) {
            return;
        }
        let panel = &mut mailbox.properties.house_transfer;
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
