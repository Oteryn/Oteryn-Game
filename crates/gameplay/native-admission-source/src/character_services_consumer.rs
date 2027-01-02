//! The existing one-exchange consumer alternates v1/v2 with independent pagination.
use super::*;
use crate::character_services_v2::{
    CharacterCommandIntentV2, ListPendingCharacterCommandsV2, MAX_INTENT_TTL_SECONDS,
    PendingCharacterCommandsV2, ReadCharacterCommandIntentV2,
};
use crate::transfer_placement::{WORLD_TRANSFER_COMMAND, WorldTransferRecoveryEvidence};

/// How long one complete listing allows finalization. A schedule is finalized
/// [`MAX_INTENT_TTL_SECONDS`] after its deadline at the earliest, so a listing
/// this fresh began at least a minute after the last moment a valid cancel of
/// it could be issued.
const LISTING_FRESH: Duration = Duration::from_secs(MAX_INTENT_TTL_SECONDS - 60);

/// The deletion cancels Platform still lists. Finalization fails closed on it:
/// a late finalization costs little, a lost cancel destroys a character.
#[derive(Default)]
pub(super) struct CancelWatch {
    /// Start of the listing pass in progress.
    pass: Option<Duration>,
    /// Start of the newest pass that reached the end of the backlog.
    complete: Option<Duration>,
    /// Cancels without a durable decision, with the character each one names;
    /// `None` while its intent could not be read.
    open: BTreeMap<Key, Option<String>>,
    listed: BTreeSet<Key>,
    /// The reason last reported for holding every finalization back.
    alarmed: Option<&'static str>,
}

impl CancelWatch {
    pub(super) fn start_page(&mut self, now: Duration) {
        self.pass.get_or_insert(now);
    }

    pub(super) fn unread(&mut self, key: &Key) {
        self.open.insert(key.clone(), None);
    }

    pub(super) fn read(&mut self, key: &Key, intent: &[u8]) {
        let character = CharacterCommandIntentV2::decode(intent)
            .ok()
            .and_then(|intent| Some(intent.field("character_id")?.as_str()?.to_owned()));
        self.open.insert(key.clone(), character);
    }

    pub(super) fn decided(&mut self, key: &Key) {
        self.open.remove(key);
    }

    /// Record a processed page. A short one ends the pass, and a cancel that
    /// the whole pass did not list is no longer pending.
    fn end_page(&mut self, entries: &[PendingEntry], short: bool) {
        self.listed.extend(
            entries
                .iter()
                .filter(|entry| entry.command == CANCEL_DELETION_COMMAND)
                .map(|entry| entry.key.clone()),
        );
        if short {
            self.complete = self.pass.take();
            let listed = std::mem::take(&mut self.listed);
            self.open.retain(|key, _| listed.contains(key));
        }
    }

    /// Whether the pass in progress outlasted what one listing allows.
    fn stalled(&self, now: Duration) -> bool {
        let fresh = |start: Duration| now.saturating_sub(start) <= LISTING_FRESH;
        !self.complete.is_some_and(fresh) && !self.pass.is_none_or(fresh)
    }

    /// The characters to hold back, or `None` when nothing may be finalized.
    fn held(&self, now: Duration) -> Option<BTreeSet<String>> {
        if now.saturating_sub(self.complete?) > LISTING_FRESH {
            return None;
        }
        self.open.values().cloned().collect()
    }
}

impl<C: ReportClock, S: CommandSource, D: Decider> Consumer<C, S, D> {
    /// Finalize due deletions once every cancel listed so far is accounted for.
    pub(super) async fn finalize_deletions(&mut self, entries: &[PendingEntry], short: bool) {
        self.cancels.end_page(entries, short);
        self.report_held_finalization();
        if let Some(held) = self.cancels.held(self.clock.elapsed()) {
            self.decider.maintain_services(&held).await;
        }
    }

    /// Report once why nothing may be finalized. Every turn of the services wire
    /// calls it, also one whose listing failed or was throttled.
    pub(super) fn report_held_finalization(&mut self) {
        if self.cancels.open.values().any(Option::is_none) {
            self.alarm_held("cancel_unread");
        } else if self.cancels.stalled(self.clock.elapsed()) {
            self.alarm_held("listing_incomplete");
        } else {
            self.cancels.alarmed = None;
        }
    }

    fn alarm_held(&mut self, reason: &'static str) {
        if self.cancels.alarmed.replace(reason) != Some(reason) {
            (self.event)(&format!(
                "event=character_services alarm=finalization_held reason={reason}"
            ));
        }
    }

    /// No new loop or writer when disabled; v1 construction remains unchanged.
    pub fn with_services(mut self, enabled: bool) -> Self {
        self.services_enabled = enabled;
        self.services_wire = enabled;
        self
    }
    /// Enable publication of verified historical World transfer receipts.
    pub fn with_world_transfer_receipts(mut self, enabled: bool) -> Self {
        self.world_transfer_receipts_enabled = enabled;
        self
    }
    /// Execute fresh World transfers. Needs the receipt reconciliation above.
    pub fn with_world_transfer(mut self, enabled: bool) -> Self {
        self.world_transfer_enabled = enabled;
        self
    }
    /// Explicit deployment negotiation for the successor evidence endpoint.
    pub fn with_world_transfer_recovery(mut self, enabled: bool) -> Self {
        self.world_transfer_recovery_enabled = enabled;
        self
    }

    pub(super) async fn publish_world_transfer_recovery(
        &mut self,
        evidence: &WorldTransferRecoveryEvidence,
    ) -> Step {
        let started = self.clock.elapsed();
        let Ok(body) = evidence.encode() else {
            return Step::Settled(Settle::Retry);
        };
        let result = self
            .source
            .exchange(Operation::PublishWorldTransferRecoveryEvidenceV1, &body)
            .await
            .and_then(|raw| {
                WorldTransferRecoveryEvidence::verify_ack(&body, &raw)
                    .map_err(|_| Failure::InvalidResponse)
            });
        self.log(
            "PublishWorldTransferRecoveryEvidenceV1",
            Some(WORLD_TRANSFER_COMMAND),
            result
                .as_ref()
                .err()
                .map_or("accepted", |failure| failure.label()),
            started,
        );
        match result {
            Ok(()) => Step::Settled(Settle::Done),
            Err(failure) if failure.backs_off() => Step::Throttled,
            Err(_) => Step::Settled(Settle::Retry),
        }
    }
    pub(super) fn next_wire(&mut self) {
        if self.services_enabled {
            self.services_wire = !self.services_wire;
            std::mem::swap(&mut self.cursor, &mut self.other_cursor);
        }
    }
    pub(super) fn list_operation(&self) -> Operation {
        if self.services_wire {
            Operation::ListPendingCharacterCommandsV2
        } else {
            Operation::ListPendingCharacterCommandsV1
        }
    }
    pub(super) fn read_operation(&self) -> Operation {
        if self.services_wire {
            Operation::ReadCharacterCommandIntentV2
        } else {
            Operation::ReadCharacterCommandIntentV1
        }
    }
    pub(super) fn list_body(&self, after: Option<&Key>) -> Result<String, SourceError> {
        let body = encode_list(&self.source_authority, after)?;
        if !self.services_wire {
            return Ok(body);
        }
        let body = body
            .replacen("\"contract_version\":1", "\"contract_version\":2", 1)
            .replacen(
                "ListPendingCharacterCommandsV1",
                "ListPendingCharacterCommandsV2",
                1,
            );
        ListPendingCharacterCommandsV2::decode(body.as_bytes())?;
        Ok(body)
    }
    pub(super) fn read_body(&self, command: &str, operation: &str) -> Result<String, SourceError> {
        let body = encode_read(&self.source_authority, command, operation)?;
        if !self.services_wire {
            return Ok(body);
        }
        let body = body
            .replacen("\"contract_version\":1", "\"contract_version\":2", 1)
            .replacen(
                "ReadCharacterCommandIntentV1",
                "ReadCharacterCommandIntentV2",
                1,
            );
        ReadCharacterCommandIntentV2::decode(body.as_bytes())?;
        Ok(body)
    }
    pub(super) fn pending_page(
        &self,
        raw: &[u8],
        after: Option<&Key>,
    ) -> Result<Vec<PendingEntry>, SourceError> {
        if !self.services_wire {
            return decode_pending(raw, after);
        }
        PendingCharacterCommandsV2::decode(raw)?;
        let body = std::str::from_utf8(raw)
            .map_err(|_| SourceError::InvalidInput)?
            .replacen("\"contract_version\":2", "\"contract_version\":1", 1);
        decode_pending(body.as_bytes(), after)
    }
}

#[cfg(test)]
#[path = "character_services_consumer_tests.rs"]
mod tests;
