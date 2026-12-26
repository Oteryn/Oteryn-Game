//! Source-backed world Item casts in the existing Channel and durable Item owners.
//! The original normalized grant survives an uncertain COMMIT. Neither a planner
//! result nor a historical receipt can supply current player or Content authority.
use super::native_combat_cast::{NativeCastDispatch, UnresolvedSpellCommit};
use super::{SpellCastIntent, SpellCastOutcome};
use crate::durability::spell_items_abi::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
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
    /// The resolver of a world-item attempt parked in `unresolved` (ARCH-SPELL-LOCK-2 §1.6). It
    /// resumes the writer's retained retry path with the original attempt: the AlreadyCommitted
    /// branch when committed, the `Applied` branch in a new commit window when not. An attempt
    /// the pass does not install or release goes back into `unresolved`. The caller moved the
    /// attempt into the caster's marker.
    pub(in crate::gameplay_transport) async fn resolve_parked_world_items(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = super::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_world_items,
            actor,
            session,
        );
        let Some((command, intent)) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let dispatch = self
            .cast_world_items_inner(
                actor,
                session,
                command,
                &intent,
                &access,
                true,
                Some(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            super::PendingSpellMarker::take_attempt(&mut states.pending_world_items, actor, session)
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_world_item)
                .park();
        }
        super::native_combat_cast::dispatch_outcome_token(&dispatch)
    }
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) async fn cast_world_items_inner<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        reconcile_only: bool,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        self.combat()
            .cast_world_items_inner(
                actor,
                session,
                command_id,
                intent,
                access,
                reconcile_only,
                lane,
            )
            .await
    }
}
