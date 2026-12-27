//! W17: Drome uses the existing fenced arena route and physical creature owner.
//! Rules: docs/reference/tibia-manual/combat.md:249-284. Svargrond deaths retain
//! ordinary penalties: Crystal 201189f data-crystal/scripts/quests/arena/
//! creaturescripts_player_death.lua:2-5 only clears PitDoor; no loss exemption.
use super::ComposedFreshAdmission;
#[cfg(test)]
use crate::foundation::CommandRef;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
use std::time::Instant;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::Drome;

pub(super) mod modifiers;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drome_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        death: super::actor_spell::PlayerDeath,
    ) -> Option<(u64, super::actor_spell::ActorVitals)> {
        self.quests().drome_death(actor, session, death).await
    }
}

pub(super) fn tick(owner: &ComposedFreshAdmission<'_, '_, '_>, runtime: &mut ChannelRuntimeV1) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::tick(&owner.quests(), runtime);
}
#[cfg(test)]
pub(in crate::gameplay_transport) fn tick_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    now: Instant,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::tick_at(
        &owner.quests(),
        runtime,
        now,
    );
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn drome_reward_request(
        &self,
        command: CommandRef,
        claim_key: String,
        item: u16,
    ) -> Option<crate::durability::reward_claim_mint::RewardClaimMintRequest> {
        self.quests()
            .drome_reward_request(command, claim_key, item)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drome_sync(&self, session: GameSessionId, ending: bool) -> bool {
        self.quests().drome_sync(session, ending).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn drome_item_changes_allowed(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        cells: impl Iterator<Item = crate::spell::chain::TilePosition>,
    ) -> bool {
        self.quests()
            .drome_item_changes_allowed(runtime, actor, cells)
    }
}
