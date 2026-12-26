//! Source-backed world Item casts in the existing Channel and durable Item owners.
//! The original normalized grant survives an uncertain COMMIT. Neither a planner
//! result nor a historical receipt can supply current player or Content authority.
use super::native_combat_cast::NativeCastDispatch;
use super::{SpellCastIntent, SpellCastOutcome};
use crate::durability::spell_items_abi::*;
use crate::foundation::{ExactActorRef, GameSessionId};

#[path = "world_item_cast/from_memory.rs"]
mod from_memory;

pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::world_item_cast::restore_parked_world_items;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast;

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn reconcile_pending_world_items<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> NativeCastDispatch {
        self.combat()
            .reconcile_pending_world_items(actor, session, access)
            .await
    }
    pub(in crate::gameplay_transport) async fn cast_world_items<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
    ) -> NativeCastDispatch {
        self.combat()
            .cast_world_items(actor, session, command_id, intent, access)
            .await
    }
}
