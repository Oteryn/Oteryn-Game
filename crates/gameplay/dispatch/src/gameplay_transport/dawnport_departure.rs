//! SRVGAP-C1: the existing map-object USE route owns Dawnport's vocation doors.
//! Crystal 201189f8 `data-global/scripts/actions/dawnport/vocation_door.lua:1-45`.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_dawnport_departure(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_dawnport_departure(actor, command, map, target)
            .await
    }

    pub(super) async fn resume_dawnport_departure(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.quests()
            .resume_dawnport_departure(actor, session)
            .await
    }
}
