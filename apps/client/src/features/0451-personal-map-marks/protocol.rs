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
use std::time::{Duration, Instant};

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

#[derive(Debug)]
struct MarksRead;

impl ExchangeProjection for MarksRead {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::PersonalMapMarks)
    }

    fn reply_decoder(&self) -> Option<ExchangeReplyDecoder> {
        Some(decode_registered)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        !mailbox.owns_exchange_slot(ExchangeSlot::PersonalMapMarks)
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
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        if !matches!(
            outcome,
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)
        ) {
            mailbox.connection.personal_map_marks_next =
                Some(Instant::now() + Duration::from_secs(5));
        }
    }
}

impl Outbox {
    pub(in crate::play) fn personal_map_marks_initialize(&self) {
        lock(&self.0).pushed.personal_map_marks = Some(Ok(PersonalMapMarks::default()));
    }

    pub(in crate::play) fn register_personal_map_marks(&self, now: Instant) {
        let mut mailbox = lock(&self.0);
        if mailbox
            .connection
            .personal_map_marks_next
            .is_some_and(|due| now < due)
        {
            return;
        }
        mailbox.register_exchange_locked(
            true,
            ExchangeRequest {
                kind: ExchangeKind::Read,
                command: oteryn_client_ui::personal_map_marks::request(),
                stamp: None,
                recovery: None,
                projection: Box::new(MarksRead),
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn personal_map_marks_result(
        &self,
        result: &GatedCommandResult,
    ) -> Result<(), SessionError> {
        lock(&self.0).pushed.personal_map_marks = Some(decode(result)?);
        Ok(())
    }
}
