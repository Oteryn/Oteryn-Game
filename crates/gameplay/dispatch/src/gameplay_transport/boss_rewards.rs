//! Physical personal boss reward chest commands. The client names only its retained death
//! and item ordinal; Character, scope, Content and the reachable chest come from the owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession, guild_intent::GuildReply};
#[cfg(test)]
use crate::durability::reward_claim_mint::boss_reward::BossRewardCollectionStatus;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_rewards::{decode, status};
#[cfg(test)]
use oteryn_protocol_oteryn::boss_rewards as wire;

#[path = "boss_rewards/physical.rs"]
mod physical;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "boss_rewards/tests.rs"]
mod tests;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn boss_rewards_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        self.quests()
            .boss_rewards_wire(admitted, id, kind, payload)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn boss_rewards_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn boss_rewards_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> crate::gameplay_transport::guild_intent::GuildReply {
            self.boss_rewards_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;
