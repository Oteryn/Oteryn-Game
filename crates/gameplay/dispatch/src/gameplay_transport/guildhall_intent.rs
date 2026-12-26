//! Leadership transfer delegates to the existing fenced Guild/Premium writer.
use super::house_query::host::{
    AdmittedSession, ComposedFreshAdmission, GuildReply, guild_fence_current,
};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::guild::{
    GuildCommand, GuildError, GuildOperationIdentity, GuildOutcome, GuildRequest,
    GuildResignRequest,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::{guild, house, refusal_detail::RefusalDetail};
use sha2::{Digest, Sha256};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn guildhall_leadership_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Result<GuildReply, RefusalDetail> {
        let fence = admitted.item_fence.ok_or(RefusalDetail::AuthorityChanged)?;
        let runtime = self.runtime.lock().await;
        if !guild_fence_current(&runtime, admitted, fence) {
            return Err(RefusalDetail::AuthorityChanged);
        }
        self.guildhall_leadership(admitted, id, payload).await
    }

    // The caller keeps the same Channel custody used by the common Guild writer.
    pub(super) async fn guildhall_leadership(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Result<GuildReply, RefusalDetail> {
        use RefusalDetail as Reason;
        if !admitted
            .continuity
            .selected_capabilities
            .contains(house::CAPABILITY_GUILDHALL_V1)
        {
            return Err(Reason::InvalidRequest);
        }
        let fence = admitted.item_fence.ok_or(Reason::AuthorityChanged)?;
        let intent =
            house::decode_guildhall_leadership(payload).map_err(|_| Reason::InvalidRequest)?;
        let command = CommandId::new(id).map_err(|_| Reason::InvalidRequest)?;
        let premium = self.premium_coordinator.ok_or(Reason::Unavailable)?;
        let (Ok(guild_id), Ok(successor)) = (
            GuildId::from_bytes(intent.guild),
            CharacterId::from_bytes(intent.successor),
        ) else {
            return Err(Reason::InvalidRequest);
        };
        let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
            return Ok(GuildReply::Unavailable);
        };
        let Ok(now) = i64::try_from(now.as_millis()) else {
            return Ok(GuildReply::Unavailable);
        };
        let derived =
            |tag: &[u8]| super::house_query::host::derived(tag, admitted.game_session_id, id);
        let common = GuildRequest {
            identity: GuildOperationIdentity {
                occurrence: derived(b"oteryn:guildhall-leadership-occurrence:v1"),
                transaction_id: derived(b"oteryn:guildhall-leadership-transaction:v1"),
                event_id: derived(b"oteryn:guildhall-leadership-event:v1"),
                occurred_at_unix_ms: now,
                wire_digest: Some(Sha256::digest(payload).into()),
            },
            command: CommandRef::new(admitted.game_session_id, command),
            guild_id,
            operation: GuildCommand::Resign(successor),
        };
        let reference = common.command;
        let Ok(request) = GuildResignRequest::new(common, intent.expected_revision) else {
            return Err(Reason::InvalidRequest);
        };
        self.retain_house_guild_command(
            reference,
            fence,
            super::house_query::host::HouseGuildCommandReceipt::Leadership {
                request: request.clone(),
                guild: intent.guild,
            },
        );
        match self
            .root
            .commit_guild_resign(self.character, self.holder, fence, request, premium)
            .await
        {
            Ok(receipt) => Ok(leadership_result(receipt, intent.guild)
                .map_or(GuildReply::Unavailable, GuildReply::Payload)),
            Err(GuildError::Unavailable(error)) if error.is_holder_unavailable() => {
                super::house_query::host::record_prewrite_read_error(&error);
                Err(Reason::Busy)
            }
            Err(GuildError::Unavailable(_)) => Ok(GuildReply::Unavailable),
            Err(GuildError::InvalidInput) => Err(Reason::InvalidRequest),
            Err(GuildError::NotCurrent) => Err(Reason::AuthorityChanged),
            Err(GuildError::ConflictingOccurrence) => Err(Reason::ReplayConflict),
        }
    }
}

pub(super) fn leadership_result(outcome: GuildOutcome, guild: [u8; 16]) -> Option<Vec<u8>> {
    let (GuildOutcome::Committed(receipt) | GuildOutcome::Replayed(receipt)) = outcome;
    guild::encode_guild_intent_result(&guild::GuildIntentResult {
        code: u8::try_from(receipt.result.code() + 1).ok()?,
        guild,
        revision: receipt.revision,
    }).ok()
}
