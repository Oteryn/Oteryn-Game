//! GUILD-BANK-1: admitted wire -> native fenced writer. No Account/World comes from the payload.
use super::guild_intent::GuildReply;
use crate::domain::guild::GuildId;
use crate::durability::guild::{
    GuildCommand, GuildDisbandJobRequest, GuildDisbandOutcome, GuildDisbandRequest, GuildError,
    GuildOperationIdentity, GuildOutcome, GuildRequest, GuildResult,
};
use crate::durability::guild_bank::GuildBankRequest;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::AdmittedSession;
use crate::gameplay_transport::host::HouseGuildCommandReceipt;
use crate::gameplay_transport::host::UseReceipt;
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::guild_bank::{self as wire, GuildBankAction, GuildBankReply};
use sha2::{Digest, Sha256};

pub fn offer_entry_source(
    offers: &[crate::gameplay_transport::host::OfferedCapability],
    available: bool,
) -> Vec<crate::gameplay_transport::host::OfferedCapability> {
    offers
        .iter()
        .copied()
        .filter(|offer| available || offer.id != wire::CAPABILITY_GUILD_BANK_ENTRY_SOURCE_V1)
        .collect()
}

pub fn owns(kind: u32) -> bool {
    matches!(
        kind,
        wire::COMMAND_TYPE_GUILD_BANK_INTENT | wire::COMMAND_TYPE_GUILD_BANK_QUERY
    )
}
/// Payout, members, invitations and the leader: a step removes at most 100 rows.
const DISBAND_STEPS_PER_COMMAND: usize = 8;

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn guild_bank_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        let Some(fence) = admitted.item_fence else {
            return GuildReply::Rejected;
        };
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_GUILD_BANK_V1)
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || fence.runtime_scope != binding.runtime_scope()
            || fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || !admitted.runtime_actor.is_some_and(|actor| {
                runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
            })
        {
            return GuildReply::Rejected;
        }
        let include_guildhall = admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::house::CAPABILITY_GUILDHALL_V1);
        if kind == wire::COMMAND_TYPE_GUILD_BANK_QUERY {
            let Ok(query) = wire::decode_guild_bank_query(payload) else {
                return GuildReply::Rejected;
            };
            // The Channel goes on while the look is read.
            drop(runtime);
            let result = self
                .root
                .query_guild_bank(self.character, self.holder, fence, query, include_guildhall)
                .await;
            return reply(result.map(|mut reply| {
                if !admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::CAPABILITY_GUILD_BANK_ENTRY_SOURCE_V1)
                {
                    for entry in &mut reply.entries {
                        if let wire::GuildBankEntrySource::War(id) = entry.source {
                            entry.source = wire::GuildBankEntrySource::Actor(id);
                        }
                    }
                }
                reply
            }));
        }
        if kind != wire::COMMAND_TYPE_GUILD_BANK_INTENT {
            return GuildReply::Rejected;
        }
        let Ok(intent) = wire::decode_guild_bank_intent(payload) else {
            return GuildReply::Rejected;
        };
        let Ok(command_id) = CommandId::new(id) else {
            return GuildReply::Rejected;
        };
        let command = CommandRef::new(admitted.game_session_id, command_id);
        let derive = |tag: &[u8]| {
            crate::gameplay_transport::host::derived(tag, admitted.game_session_id, id)
        };
        let Some(now) = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
        else {
            return GuildReply::Unavailable;
        };
        if let GuildBankAction::Disband(confirmation) = &intent.action {
            // Current native fence also precedes historical start receipt reads on this path.
            if let Err(e) = self
                .root
                .query_guild_bank(
                    self.character,
                    self.holder,
                    fence,
                    wire::GuildBankQuery {
                        guild: Some(intent.guild),
                        before: None,
                        after_claim: None,
                    },
                    include_guildhall,
                )
                .await
            {
                return failure(e);
            }
            let Ok(guild_id) = GuildId::from_bytes(intent.guild) else {
                return GuildReply::Rejected;
            };
            let common = GuildRequest {
                identity: GuildOperationIdentity {
                    occurrence: derive(b"oteryn:guild-bank-disband-occurrence:v1"),
                    transaction_id: derive(b"oteryn:guild-bank-disband-transaction:v1"),
                    event_id: derive(b"oteryn:guild-bank-disband-event:v1"),
                    occurred_at_unix_ms: now,
                    wire_digest: Some(Sha256::digest(payload).into()),
                },
                command,
                guild_id,
                operation: GuildCommand::Disband,
            };
            let Ok(request) = GuildDisbandRequest::new(common, confirmation) else {
                return GuildReply::Rejected;
            };
            let _ = self.host.bind_use_receipt(
                command,
                payload,
                UseReceipt::HouseGuildCommand(
                    fence,
                    std::sync::Arc::new(HouseGuildCommandReceipt::Disband(request.clone())),
                ),
            );
            let result = self
                .root
                .commit_guild_disband(self.character, self.holder, fence, request)
                .await;
            let receipt = match result {
                Ok(GuildOutcome::Committed(r) | GuildOutcome::Replayed(r)) => r,
                Err(e) => return failure(e),
            };
            if receipt.result == GuildResult::Ok {
                // The start is durable. The members leave with this command; the World scheduler
                // continues after a busy step, an open House or a roster above these steps.
                drop(runtime);
                for _ in 0..DISBAND_STEPS_PER_COMMAND {
                    match self
                        .root
                        .advance_guild_disband(
                            self.character,
                            self.holder,
                            GuildDisbandJobRequest {
                                world_id: admitted.world_id,
                                guild_id,
                            },
                        )
                        .await
                    {
                        Ok(GuildDisbandOutcome::Advanced { .. }) => {}
                        Ok(_) => break,
                        Err(GuildError::Unavailable(cause)) if cause.is_holder_unavailable() => {
                            break;
                        }
                        Err(_) => return GuildReply::Unavailable,
                    }
                }
            }
            return reply(Ok(disband_reply(receipt.result)));
        }
        let request = GuildBankRequest {
            operation_id: derive(b"oteryn:guild-bank-operation:v1"),
            command,
            occurred_at: now,
            wire_digest: Sha256::digest(payload).into(),
            intent,
        };
        let _ = self.host.bind_use_receipt(
            command,
            payload,
            UseReceipt::HouseGuildCommand(
                fence,
                std::sync::Arc::new(HouseGuildCommandReceipt::Bank(request.clone())),
            ),
        );
        reply(
            self.root
                .commit_guild_bank(self.character, self.holder, fence, request)
                .await,
        )
    }
}

pub fn disband_reply(result: GuildResult) -> GuildBankReply {
    let code = match result {
        GuildResult::Ok => 1,
        GuildResult::GuildDisbanding => 3,
        _ => 2,
    };
    GuildBankReply {
        code,
        bank_balance: 0,
        guild_balance: 0,
        claim: 0,
        entries: Vec::new(),
        next: None,
        claims: Vec::new(),
        next_claim: None,
    }
}

fn reply(result: Result<GuildBankReply, GuildError>) -> GuildReply {
    match result {
        Ok(r) => {
            wire::encode_guild_bank_reply(&r).map_or(GuildReply::Unavailable, GuildReply::Payload)
        }
        Err(e) => failure(e),
    }
}
fn failure(error: GuildError) -> GuildReply {
    match error {
        GuildError::Unavailable(error) if error.is_holder_unavailable() => {
            crate::gameplay_transport::host::record_prewrite_read_error(&error);
            GuildReply::Unavailable
        }
        GuildError::InvalidInput | GuildError::NotCurrent | GuildError::ConflictingOccurrence => {
            GuildReply::Rejected
        }
        GuildError::Unavailable(_) => GuildReply::Unavailable,
    }
}
