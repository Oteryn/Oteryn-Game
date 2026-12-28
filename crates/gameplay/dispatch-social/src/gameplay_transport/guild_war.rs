use super::guild_intent::GuildReply;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{AdmittedSession, SocialHost, SocialOwner};
use oteryn_protocol_oteryn::guild_war::{self as wire, GuildWarIntent};
use sha2::{Digest, Sha256};

pub fn offer_stakes(
    offers: &[crate::gameplay_transport::host::OfferedCapability],
    available: bool,
) -> Vec<crate::gameplay_transport::host::OfferedCapability> {
    offers
        .iter()
        .copied()
        .filter(|offer| available || offer.id != wire::CAPABILITY_GUILD_WAR_STAKES_V1)
        .collect()
}

pub fn owns(kind: u32) -> bool {
    kind == wire::COMMAND_TYPE_GUILD_WAR_INTENT
}
impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn guild_war_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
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
            .contains(wire::CAPABILITY_GUILD_WAR_V1)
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
                    .is_ok_and(|facts| facts.control_loss.is_none())
            })
        {
            return GuildReply::Rejected;
        }
        drop(runtime);
        let Ok(intent) = wire::decode_guild_war_intent(payload) else {
            return GuildReply::Rejected;
        };
        if intent.requires_escrow()
            && !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_GUILD_WAR_ESCROW_V1)
        {
            return GuildReply::Rejected;
        }
        let two_stakes = admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_GUILD_WAR_STAKES_V1);
        if matches!(intent, GuildWarIntent::DeclareWithStakes { .. }) && !two_stakes {
            return GuildReply::Rejected;
        }
        // Hash the canonical intent so equivalent field orderings share a durable receipt.
        let Ok(canonical) = wire::encode_guild_war_intent(&intent) else {
            return GuildReply::Rejected;
        };
        let Ok(command_id) = CommandId::new(id) else {
            return GuildReply::Rejected;
        };
        let command = CommandRef::new(admitted.game_session_id, command_id);
        let derive = |tag: &[u8]| {
            crate::gameplay_transport::host::derived(tag, admitted.game_session_id, id)
        };
        let war = match intent {
            GuildWarIntent::Declare { .. }
            | GuildWarIntent::DeclareStaked { .. }
            | GuildWarIntent::DeclareWithStakes { .. } => derive(b"oteryn:guild-war:v1"),
            GuildWarIntent::Accept { war }
            | GuildWarIntent::Refuse { war }
            | GuildWarIntent::Cancel { war } => war,
        };
        let Some(now) = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
        else {
            return GuildReply::Unavailable;
        };
        let digest = Sha256::digest(canonical).into();
        self.host.retain_house_guild_command(
            command,
            fence,
            crate::gameplay_transport::host::HouseGuildCommandReceipt::War { digest, two_stakes },
        );
        match self
            .root
            .commit_guild_war(
                self.character,
                self.holder,
                fence,
                command,
                digest,
                intent,
                war,
                now,
                two_stakes,
            )
            .await
        {
            Ok(mut result) => {
                if !two_stakes {
                    result.stakes = None;
                }
                wire::encode_guild_war_result(&result)
                    .map_or(GuildReply::Unavailable, GuildReply::Payload)
            }
            // A busy holder may have prevented a replay from seeing its receipt.
            Err(crate::durability::guild::GuildError::Unavailable(error)) => {
                if error.is_holder_unavailable() {
                    crate::gameplay_transport::host::record_prewrite_read_error(&error);
                }
                GuildReply::Unavailable
            }
            Err(_) => GuildReply::Rejected,
        }
    }
}
