use super::*;
use crate::combat_input::PlayCommand;
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
        ExchangeReply, ExchangeRequest, ExchangeSlot, Release, TerminalDisposition,
    },
};
use oteryn_client_ui::channel_switch;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Clone, Copy, Debug)]
pub(in crate::play) enum Request {
    Status,
    Load,
    Confirm([u8; 16]),
}

impl Request {
    pub(in crate::play) fn enqueue(self, mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) -> bool {
        let panel = &mut mailbox.channel_switch;
        let command = match self {
            Self::Status => {
                if !panel.selected {
                    panel.error = Some(tr!("Channel switching is unavailable in this session").to_owned());
                    return false;
                }
                channel_switch::request_status(&mut panel.clone())
            }
            Self::Load => channel_switch::request_load(panel),
            Self::Confirm(target) => {
                if !panel.rows.iter().any(|row| row.channel == target && !row.full) {
                    return false;
                }
                channel_switch::confirm(&mut panel.clone())
            }
        };
        let Some(command) = command else { return false };
        let kind = match self {
            Self::Status | Self::Load => ExchangeKind::Read,
            Self::Confirm(_) => ExchangeKind::Terminal,
        };
        let mut request = ExchangeRequest {
            kind,
            command,
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        };
        // Opening the picker during admission still requests status and load.
        // The worker can send these reads once initialization finishes.
        if kind == ExchangeKind::Read
            && mailbox.scope_initialize
            && !mailbox.scope_pending
            && !mailbox.logout_pending()
        {
            request.kind = ExchangeKind::AdmissionRead;
            mailbox.register_exchange_locked(!commands.is_closed(), request).is_some()
        } else {
            mailbox.register_fifo_exchange(commands, request).is_some()
        }
    }
}

impl ExchangeProjection for Request {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::ChannelSwitch)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let panel = &mut mailbox.channel_switch;
        match self {
            Self::Status => channel_switch::request_status(panel).is_some(),
            Self::Load => panel.selected,
            Self::Confirm(target) => panel.confirming == Some(*target) && channel_switch::confirm(panel).is_some(),
        }
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let panel = &mailbox.channel_switch;
        panel.selected && match self {
            Self::Status => panel.pending && panel.switching.is_none(),
            Self::Load => true,
            Self::Confirm(target) => panel.pending && panel.switching == Some(*target),
        }
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn ends_before_drain(&self, mailbox: &Mailbox, reply: &ExchangeReply) -> bool {
        if let (Self::Confirm(_), ExchangeReply::Feature(reply)) = (self, reply) {
            return channel_switch::apply_request(&mut mailbox.channel_switch.clone(), reply, now_ms()).is_some();
        }
        false
    }

    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, _: bool) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else {
            return ExchangeReduction::Applied;
        };
        let panel = &mut mailbox.channel_switch;
        match self {
            Self::Status => channel_switch::apply_status(panel, &reply, now_ms()),
            Self::Load => channel_switch::apply_load(panel, &reply),
            Self::Confirm(_) => {
                if let Some(target) = channel_switch::apply_request(panel, &reply, now_ms()) {
                    return ExchangeReduction::Terminal(TerminalDisposition::Switch(target));
                }
                return ExchangeReduction::Terminal(TerminalDisposition::Refused);
            }
        }
        ExchangeReduction::Applied
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, _: ExchangeId, outcome: ExchangeOutcome, _: bool) {
        let ExchangeOutcome::Released(reason) = outcome else { return };
        let panel = &mut mailbox.channel_switch;
        if !matches!(self, Self::Load) {
            panel.pending = false;
        }
        if let Self::Confirm(target) = self {
            panel.switching = None;
            if reason == Release::QueueClosed && panel.open {
                panel.confirming = Some(*target);
            }
        }
        if reason == Release::QueueClosed {
            panel.error = Some(tr!("The session has ended").to_owned());
        } else if reason == Release::Unavailable {
            panel.error = Some(tr!("Channel switching is unavailable in this session").to_owned());
        }
    }
}
