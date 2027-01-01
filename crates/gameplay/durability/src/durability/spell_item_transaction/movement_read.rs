//! Detached physical STEP data. The current runtime is re-proved at publication.
use super::*;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, ScopeOwnershipGeneration,
};

pub struct PlayerStepRead {
    actor: ExactActorRef,
    session: GameSessionId,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    lease: crate::foundation::CharacterLease,
    pin: ChannelContentPin,
    forced: bool,
}

impl PlayerStepRead {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Self> {
        runtime
            .owner_fence()
            .map_err(|_| SpellItemError::Rejected("step owner"))?;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(|_| SpellItemError::Rejected("step lease"))?;
        let pin = runtime.content_pin();
        let start = pin.entry_start();
        Ok(Self {
            actor,
            session,
            scope: runtime.binding().runtime_scope(),
            generation: runtime.binding().scope_generation(),
            lease,
            pin: ChannelContentPin::from_activation(
                pin.world_id(),
                pin.activation_sequence(),
                pin.server_artifact_digest(),
                pin.client_artifact_digest(),
                pin.frame_binding_digest(),
                pin.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
            forced: runtime.forced_player_step_current(actor, session),
        })
    }

    pub fn matches_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.owner_fence().is_ok()
            && runtime.binding().runtime_scope() == self.scope
            && runtime.binding().scope_generation() == self.generation
            && *runtime.content_pin() == self.pin
            && runtime.bound_attacker_lease(self.actor, self.session) == Ok(self.lease)
            && runtime.forced_player_step_current(self.actor, self.session) == self.forced
    }

    pub fn target(
        &self,
        room: &crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<SpellGroundTarget> {
        SpellGroundTarget::for_pinned_tile_read(room, &self.pin, position)
            .map_err(SpellItemError::Rejected)
    }

    pub fn content_digest(&self) -> [u8; 32] {
        self.pin.server_artifact_digest()
    }

    /// The DB independently verifies the current session, node and scope. The SQL
    /// Ground lock stays in the transaction until physical publication or rollback.
    #[allow(
        clippy::too_many_arguments,
        reason = "reprove the captured STEP in its lane and SQL transaction"
    )]
    pub async fn read_tile(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        permit: &SpellLanePermit,
        root: &DurabilityRoot,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        target: &SpellGroundTarget,
    ) -> Result<StandingTileRead> {
        if fence.game_session_id != self.session
            || fence.runtime_scope != self.scope
            || fence.scope_ownership_generation != self.generation
            || fence.character_id.as_bytes() != self.lease.character_id().as_bytes()
            || fence.character_lease_generation != self.lease.generation()
        {
            return Err(SpellItemError::Rejected("step read fence mismatch"));
        }
        let record = recovery
            .record_for(root)
            .map_err(|_| SpellItemError::Rejected("standing read recovery authority"))?;
        read_standing_player_tile_with_recovery(
            tx,
            permit,
            root,
            &record,
            node,
            fence,
            self.content_digest(),
            target,
            self.forced,
        )
        .await
    }

    /// Read tile policy in the STEP transaction for a live actor position
    /// captured before SQL. The physical caller revalidates its predecessor.
    pub async fn combat_tile<'room>(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        room: &'room crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
        read: &StandingTileRead,
    ) -> Result<std::borrow::Cow<'room, crate::content::QualifiedSpellTile>> {
        read.check_transaction(tx).await?;
        if read.fence().runtime_scope != self.scope
            || read.fence().scope_ownership_generation != self.generation
            || read.fence().game_session_id != self.session
            || read.content_digest() != self.content_digest()
        {
            return Err(SpellItemError::Rejected("step combat tile mismatch"));
        }
        crate::durability::native_world_read::initialized_tile_for_scope::<std::convert::Infallible>(
            tx, room, self.scope, self.generation.get(), (&self.pin).into(), position,
        ).await
            .map_err(|_| SpellItemError::Rejected("step combat tile"))?
            .ok_or(SpellItemError::Rejected("step missing combat tile"))
    }

    pub async fn source_tile<'room>(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        room: &'room crate::content::QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
        read: &StandingTileRead,
    ) -> Result<std::borrow::Cow<'room, crate::content::QualifiedSpellTile>> {
        if read.target() != &self.target(room, position)? {
            return Err(SpellItemError::Rejected("step source tile mismatch"));
        }
        self.combat_tile(tx, room, position, read).await
    }
}
