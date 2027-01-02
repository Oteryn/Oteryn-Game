use crate::combat_input::PlayCommand;
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
        ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
    },
};
use oteryn_client_runtime::{cyclopedia_map as wire, raw_feature::FeatureCommand};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
struct MapExchange {
    command: FeatureCommand,
    geometry: Option<wire::geometry::Request>,
    speed_after: bool,
    sample: Option<u64>,
}

pub(super) fn register(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: FeatureCommand,
    kind: ExchangeKind,
    speed_after: bool,
    geometry: Option<wire::geometry::Request>,
) {
    mailbox.register_fifo_exchange(
        commands,
        MapExchange {
            command,
            geometry,
            speed_after,
            sample: None,
        }
        .request(kind),
    );
}

impl MapExchange {
    fn request(self, kind: ExchangeKind) -> ExchangeRequest {
        ExchangeRequest {
            kind,
            command: self.command.clone(),
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        }
    }

    fn is_speed(&self) -> bool {
        self.command.kind == wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY
    }
}

impl ExchangeProjection for MapExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::CyclopediaMap)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let panel = &mut mailbox.properties.cyclopedia_map;
        if self.is_speed() {
            if !panel.selected || panel.speed_pending {
                return false;
            }
            panel.speed_pending = true;
            return true;
        }
        if !panel.begin(self.command.kind) {
            return false;
        }
        panel.geometry.pending = self.geometry;
        if self.speed_after || self.command.payload.first() == Some(&4) {
            panel.speed_bonus = None;
            panel.speed_unavailable = false;
        }
        panel.speed_pending = self.speed_after;
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let panel = &mailbox.properties.cyclopedia_map;
        if self.is_speed() {
            return panel.speed_pending
                && self
                    .sample
                    .is_none_or(|sample| sample == mailbox.wire.revision());
        }
        panel.pending
            && panel.pending_kind == self.command.kind
            && panel.geometry.pending == self.geometry
    }

    fn observe_reply_position(&mut self, revision: u64, _: &ExchangeReply) {
        if self.is_speed() && self.sample.is_none() {
            self.sample = Some(revision);
        }
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else {
            return ExchangeReduction::Applied;
        };
        super::super::protocol::apply(
            &mut mailbox.properties.cyclopedia_map,
            &self.command,
            &reply,
        );
        if matches!(
            reply.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        ) && wire::decode_request(self.command.kind, &self.command.payload)
            .is_ok_and(|intent| matches!(intent.operation, 1..=4))
            && wire::decode_result(&reply.payload).is_ok_and(|result| result.code == 0)
        {
            let feedback = if current {
                mailbox.properties.cyclopedia_map.feedback.as_str()
            } else {
                tr!("Cyclopedia map updated")
            };
            mailbox
                .connection
                .notices
                .confirm(ExchangeSlot::CyclopediaMap, feedback);
        }
        if self.speed_after {
            let next = Self {
                command: FeatureCommand {
                    capability: wire::CAPABILITY_CYCLOPEDIA_MAP_V1,
                    kind: wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY,
                    payload: Vec::new(),
                },
                geometry: None,
                speed_after: false,
                sample: None,
            }
            .request(ExchangeKind::ReadContinuation);
            return ExchangeReduction::Continue(next.into());
        }
        ExchangeReduction::Applied
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        if matches!(
            outcome,
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)
        ) {
            return;
        }
        let panel = &mut mailbox.properties.cyclopedia_map;
        panel.speed_pending = false;
        if !self.is_speed() {
            panel.pending = false;
            panel.geometry.pending = None;
        }
        if let ExchangeOutcome::Released(reason) = outcome {
            if self.geometry.is_some() {
                panel.geometry.auto_load = false;
            }
            match reason {
                Release::QueueClosed => panel.failed(tr!("The session has ended")),
                Release::Unavailable if self.is_speed() => panel.speed_unavailable = true,
                Release::Unavailable => panel.failed(tr!("Unavailable in this session")),
                _ => {}
            }
        }
    }
}
