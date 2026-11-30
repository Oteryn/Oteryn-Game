//! Physical movement may inspect a grace player's destination without restoring input.
use super::*;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};

fn forced_fence_current(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    fence: &CurrentCharacterItemFence,
    content: [u8; 32],
) -> bool {
    runtime.forced_player_step_current(actor, fence.game_session_id)
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime.content_pin().server_artifact_digest() == content
        && runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
}

/// Runtime evidence for the bounded physical-push exception. It allows a
/// detached read only; the movement owner revalidates it before applying STEP.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PlayerStepTileRead {
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    content: [u8; 32],
    forced: bool,
}

impl PlayerStepTileRead {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        content: [u8; 32],
    ) -> Result<Self> {
        let forced = runtime.forced_player_step_current(actor, fence.game_session_id);
        if forced && !forced_fence_current(runtime, actor, &fence, content) {
            return Err(SpellItemError::Rejected("physical step fence mismatch"));
        }
        Ok(Self { actor, fence, content, forced })
    }

    pub fn matches_mover(&self, actor: ExactActorRef, session: crate::foundation::GameSessionId) -> bool {
        self.actor == actor && self.fence.game_session_id == session
    }

    pub fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        Self::capture(runtime, self.actor, self.fence, self.content)
            .is_ok_and(|current| current == *self)
    }

    pub async fn read_in_transaction(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        permit: &SpellLanePermit,
        root: &DurabilityRoot,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        target: &SpellGroundTarget,
    ) -> Result<StandingTileRead> {
        let record = recovery
            .record_for(root)
            .map_err(|_| SpellItemError::Rejected("standing read recovery authority"))?;
        read_standing_player_tile_with_recovery(
            tx, permit, root, &record, node, &self.fence, self.content, target, self.forced,
        )
        .await
    }
}
