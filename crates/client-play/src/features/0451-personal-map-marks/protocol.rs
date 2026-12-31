//! Publish confirmed bounded map facts or the status of a refused read.
use crate::play::{
    Outbox,
    mailbox::{
        Mailbox, lock,
        logout::{
            ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
            ExchangeReply, ExchangeReplyDecoder, ExchangeRequest, ExchangeSlot,
        },
    },
};
use oteryn_client_runtime::{personal_map_marks::PersonalMapMarks, raw_feature::FeatureCommand};
use oteryn_session::{CommandStatus, GatedCommandResult, SessionError};
use std::time::Duration;
use tokio::time::Instant;

type Marks = Result<PersonalMapMarks, CommandStatus>;

fn decode(result: &GatedCommandResult) -> Result<Marks, SessionError> {
    let malformed = || SessionError::SessionUnusable;
    Ok(
        if matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) {
            Ok(PersonalMapMarks::decode(&result.payload).ok_or_else(malformed)?)
        } else if result.payload.is_empty() {
            Err(result.status)
        } else {
            return Err(malformed());
        },
    )
}

fn decode_registered(
    _: &FeatureCommand,
    result: GatedCommandResult,
    _: &dyn Fn(u32) -> bool,
) -> Result<ExchangeReply, SessionError> {
    Ok(ExchangeReply::Decoded {
        command_id: result.command_id,
        response: Box::new(decode(&result)?),
    })
}

#[derive(Debug, Default)]
pub(in crate::play) struct Poll {
    selected: bool,
    demand: bool,
    idle_due: Option<Instant>,
    earliest: Option<Instant>,
}

impl Poll {
    pub(in crate::play) fn reset_scope(&mut self) {
        *self = Self {
            earliest: self.earliest,
            ..Self::default()
        };
    }

    pub(in crate::play) fn demand_refresh(&mut self) {
        self.demand |= self.selected;
    }

    fn eligible(&self, now: Instant) -> bool {
        self.selected
            && self.earliest.is_none_or(|earliest| now >= earliest)
            && (self.demand || self.idle_due.is_none_or(|due| now >= due))
    }
}

#[derive(Debug, Default)]
struct MarksRead {
    demand: bool,
    started: Option<Instant>,
}

impl ExchangeProjection for MarksRead {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::PersonalMapMarks)
    }

    fn reply_decoder(&self) -> Option<ExchangeReplyDecoder> {
        Some(decode_registered)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        if mailbox.world_input_blocked()
            || mailbox.owns_exchange_slot(ExchangeSlot::PersonalMapMarks)
        {
            return false;
        }
        self.demand = std::mem::take(&mut mailbox.connection.marks_poll.demand);
        true
    }

    fn ordered_dispatch_started(&mut self) {
        self.started = Some(Instant::now());
    }

    fn current(&self, _: &Mailbox, _: ExchangeId) -> bool {
        true
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        _: bool,
    ) -> ExchangeReduction {
        if let ExchangeReply::Decoded { response, .. } = reply
            && let Ok(marks) = response.downcast::<Marks>()
        {
            mailbox.pushed.personal_map_marks = Some(*marks);
        }
        ExchangeReduction::Applied
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        _: ExchangeOutcome,
        sent: bool,
    ) {
        let poll = &mut mailbox.connection.marks_poll;
        // A handoff can interrupt the read after dispatch. Keep its spacing through retirement.
        if let Some(started) = self.started {
            poll.earliest = Some(started + Duration::from_secs(1));
        }
        if sent {
            poll.idle_due = Some(Instant::now() + Duration::from_secs(5));
        } else {
            poll.demand |= self.demand;
        }
    }
}

impl Outbox {
    pub(in crate::play) fn personal_map_marks_initialize(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.pushed.personal_map_marks = Some(Ok(PersonalMapMarks::default()));
        mailbox.connection.marks_poll.selected = true;
    }

    pub(in crate::play) fn register_personal_map_marks(&self) {
        let mut mailbox = lock(&self.0);
        if mailbox.world_input_blocked() || !mailbox.connection.marks_poll.eligible(Instant::now()) {
            return;
        }
        mailbox.register_exchange_locked(
            true,
            ExchangeRequest {
                kind: ExchangeKind::Read,
                command: oteryn_client_ui::personal_map_marks::request(),
                stamp: None,
                recovery: None,
                projection: Box::new(MarksRead::default()),
            },
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn personal_map_marks_result(
        &self,
        result: &GatedCommandResult,
    ) -> Result<(), SessionError> {
        lock(&self.0).pushed.personal_map_marks = Some(decode(result)?);
        Ok(())
    }
}
