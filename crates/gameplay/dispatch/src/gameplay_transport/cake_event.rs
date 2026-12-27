//! Crystal201189f data-global/scripts/quests/a_piece_of_cake/actions_cake_bite.lua:5-63
//! and data-global/scripts/lib/a_piece_of_cake_config.lua:127-185,508-512:
//! normal fixed-map USE and the existing terrain projection.
use super::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
};
use crate::foundation::ExactActorRef;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::{
    SEASON_REGENERATION_KEY, apply_world_regeneration,
};
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::cake_event::{
    has_projected_bridge_floor, tick_house_regeneration,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn cake_regeneration_deadline(&self) -> Option<std::time::Instant> {
        self.quests().cake_regeneration_deadline()
    }

    pub(super) fn seasonal_regeneration_deadline(&self) -> Option<(std::time::Instant, u32)> {
        self.quests().seasonal_regeneration_deadline()
    }

    pub(in crate::gameplay_transport) async fn refresh_cake_regeneration(
        &self,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.quests().refresh_cake_regeneration().await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn refresh_cake_world_map(&self) -> bool {
        self.quests().refresh_cake_world_map().await
    }
    pub(in crate::gameplay_transport) async fn use_cake_world_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_cake_world_object(actor, command, target)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn cake_errand_step(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        snapshot: crate::foundation::MovementPositionSnapshot,
    ) {
        self.quests()
            .cake_errand_step(permit, actor, session, snapshot)
            .await;
    }
}
