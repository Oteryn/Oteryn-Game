//! Source Soulpit entrances and USE-only arena exit.
//! Crystal 201189f871d23597b82caf88fd611454a2ddefb8:
//! data-global/scripts/actions/soulpit/soulpit_entrance.lua:1-57;
//! data-global/scripts/actions/soulpit/soulpit_arena_exit.lua:8-16.
use super::super::ComposedFreshAdmission;
use super::super::connection::{UseCommand, UseOutcome};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn soulpit_lobby_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        self.activities()
            .soulpit_lobby_step(permit, actor, session, entered)
            .await
    }

    /// Resolve the authenticated map target before invoking the existing Instance return
    /// owner. A source coordinate alone never proves actor, session, scope or membership.
    pub(in crate::gameplay_transport) async fn use_soulpit_exit(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.activities()
            .use_soulpit_exit(actor, command, target)
            .await
    }
}
