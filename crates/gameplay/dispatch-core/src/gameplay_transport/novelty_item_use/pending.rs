//! Core part of `gameplay_transport::novelty_item_use::pending`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::runtime_scope_assignment::AssignmentState;
use crate::foundation::GameSessionState;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn pending_item_owner_current(
        &self,
        actor: ExactActorRef,
        original: CurrentCharacterItemFence,
    ) -> bool {
        if self
            .root
            .require_current_node_registration(self.holder)
            .await
            .is_err()
        {
            return false;
        }
        let Ok(Some(assignment)) = self
            .root
            .read_runtime_scope_assignment(original.runtime_scope)
            .await
        else {
            return false;
        };
        if assignment.state != AssignmentState::Assigned
            || assignment.scope != original.runtime_scope
            || assignment.ownership_generation != original.scope_ownership_generation.get()
            || assignment.holder != Some(self.holder.fact())
        {
            return false;
        }
        let Ok((current, _)) = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(original.game_session_id)
            .await
        else {
            return false;
        };
        if !matches!(
            current.session_state(),
            GameSessionState::Active | GameSessionState::Reconnectable
        ) {
            return false;
        }
        let Some(current) = super::super::item_fence_of(current) else {
            return false;
        };
        // Ordinary same-session reconnect advances only connection generation.
        // A new lease, Character or scope cannot inherit this retained successor.
        if current.character_id != original.character_id
            || current.game_session_id != original.game_session_id
            || current.character_lease_generation != original.character_lease_generation
            || current.runtime_scope != original.runtime_scope
            || current.scope_ownership_generation != original.scope_ownership_generation
            || current.connection_generation.get() < original.connection_generation.get()
        {
            return false;
        }
        let runtime = self.runtime.lock().await;
        runtime.owner_fence().is_ok()
            && runtime.binding().runtime_scope() == current.runtime_scope
            && runtime.binding().scope_generation() == current.scope_ownership_generation
            && runtime
                .bound_attacker_lease(actor, current.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == current.character_id.as_bytes()
                        && lease.generation() == current.character_lease_generation
                })
    }
}
