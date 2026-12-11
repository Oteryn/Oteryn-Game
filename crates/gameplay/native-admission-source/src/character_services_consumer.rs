//! The existing one-exchange consumer alternates v1/v2 with independent pagination.
use super::*;
use crate::character_services_v2::{
    ListPendingCharacterCommandsV2, PendingCharacterCommandsV2, ReadCharacterCommandIntentV2,
};
use crate::transfer_placement::{WORLD_TRANSFER_COMMAND, WorldTransferRecoveryEvidence};
impl<C: ReportClock, S: CommandSource, D: Decider> Consumer<C, S, D> {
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
