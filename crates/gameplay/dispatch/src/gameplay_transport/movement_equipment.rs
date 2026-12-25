//! Movement reads the actual initialized Character equipment owner without a
//! cast command. Detached SQL data is rechecked against the current actor turn.
use super::super::ComposedFreshAdmission;
use super::super::equipment_move::equipment_effects_owner::{
    WornEquipmentSpeed, speed_term_with_imbuements,
};
use super::ChannelSpellStates;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::MovementEquipmentSnapshot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState, MovementPositionSnapshot,
};
use crate::spell::cast::PlayerSpellState;
use std::sync::Arc;

/// One bounded read for one STEP attempt/wake. The constructor is private and
/// requires a genuine SQL owner receipt; this object supplies no session grant.
pub(in crate::gameplay_transport) struct MovementEquipmentRead {
    actor: ExactActorRef,
    session: GameSessionId,
    position: MovementPositionSnapshot,
    before: PlayerSpellState,
    read: Arc<MovementEquipmentSnapshot>,
    delta: WornEquipmentSpeed,
}
impl MovementEquipmentRead {
    pub(in crate::gameplay_transport) fn observed_delta(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<i32> {
        if self.read.fence() != &fence {
            return None;
        }
        self.current_delta(runtime, states, actor, fence.game_session_id)
    }

    /// Call under runtime -> states locks, before movement admission. A buffered
    /// wake obtains a new read; its predecessor includes the existing buffer.
    pub(in crate::gameplay_transport) fn current_delta(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<i32> {
        let fence = self.read.fence();
        if self.actor != actor
            || self.session != session
            || fence.game_session_id != session
            || fence.runtime_scope != runtime.binding().runtime_scope()
            || fence.scope_ownership_generation != runtime.binding().scope_generation()
            || self.read.equipment().content_digest
                != runtime.content_pin().server_artifact_digest()
            || runtime.read_actor_position(actor).ok()? != self.position
            || self.position.context() != runtime.pinned_movement_context()
            || !(runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || runtime.forced_player_step_current(actor, session))
            || states.has_pending_spell_commit(actor, session)
            || states.get(runtime, actor, session)? != &self.before
        {
            return None;
        }
        i32::try_from(self.delta.current()).ok()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    fn equipment_delta(
        &self,
        read: &MovementEquipmentSnapshot,
        source: &NativeGameplayState,
    ) -> Option<WornEquipmentSpeed> {
        speed_term_with_imbuements(
            read.equipment(),
            source,
            read.imbuements(),
            self.imbuement_availability(Some(read.fence().game_session_id)),
        )
    }

    /// The proven copy of the worn equipment, for the live connection it was read under only.
    fn worn_copy_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Arc<MovementEquipmentSnapshot>> {
        self.states.owner_copies.worn(session).filter(|copy| {
            let fence = copy.fence();
            runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
                && fence.runtime_scope == runtime.binding().runtime_scope()
                && fence.scope_ownership_generation == runtime.binding().scope_generation()
                && copy.equipment().content_digest == runtime.content_pin().server_artifact_digest()
                && states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
        })
    }

    /// [`Self::worn_copy_for`] for a caller that holds no Channel guard.
    pub(in crate::gameplay_transport) async fn worn_copy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Arc<MovementEquipmentSnapshot>> {
        let runtime = self
            .root
            .without_holder_reservation(self.runtime.lock())
            .await;
        let states = self
            .root
            .without_holder_reservation(self.states.spell_states.lock())
            .await;
        self.worn_copy_for(&runtime, &states, actor, session)
    }

    /// The worn equipment for a caller that has changed none of it: the proven copy, else a read
    /// of the stored rows. A caller that reads after its own write must read the rows, because the
    /// copy is dropped when that command ends.
    pub(in crate::gameplay_transport) async fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<crate::durability::character_equipment::EquipmentSnapshot> {
        match self.worn_copy(actor, session).await {
            Some(copy) => Some(copy.equipment().clone()),
            None => super::super::equipment_move::read_current_equipment(self, session).await,
        }
    }

    pub(in crate::gameplay_transport) async fn read_movement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<MovementEquipmentRead> {
        self.movement_equipment(actor, session, false).await
    }

    pub(in crate::gameplay_transport) async fn observe_movement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<MovementEquipmentRead> {
        self.movement_equipment(actor, session, true).await
    }

    async fn movement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        observation: bool,
    ) -> Option<MovementEquipmentRead> {
        let source = self.active_generation?.native_gameplay()?;
        let copies = &self.states.owner_copies;
        let (position, before, digest, scope, generation, forced, copy) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.has_pending_spell_commit(actor, session)
                || !(runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                    || runtime.forced_player_step_current(actor, session))
            {
                return None;
            }
            let copy = (!observation)
                .then(|| self.worn_copy_for(&runtime, &states, actor, session))
                .flatten();
            let position = runtime.read_actor_position(actor).ok()?;
            if position.context() != runtime.pinned_movement_context()
                || source.source_digest() != runtime.content_pin().server_artifact_digest()
            {
                return None;
            }
            (
                position,
                states.get(&runtime, actor, session)?.clone(),
                runtime.content_pin().server_artifact_digest(),
                runtime.binding().runtime_scope(),
                runtime.binding().scope_generation(),
                runtime.forced_player_step_current(actor, session),
                copy,
            )
        };
        if let Some(read) = copy {
            let delta = self.equipment_delta(&read, source)?;
            return Some(MovementEquipmentRead {
                actor,
                session,
                position,
                before,
                read,
                delta,
            });
        }
        if observation {
            let read = self
                .root
                .observe_movement_equipment(self.character, self.holder, session, digest)
                .await
                .ok()?;
            let read = copies.worn_read(read);
            let delta = self.equipment_delta(&read, source)?;
            return Some(MovementEquipmentRead {
                actor,
                session,
                position,
                before,
                read: Arc::new(read),
                delta,
            });
        }
        let store = FreshAdmissionStore::from_root(self.root.clone());
        use crate::gameplay_transport::connection::AdmissionRefusal::{Rejected, Unavailable};
        // A busy checkout can recover. An absent or invalid equipment snapshot
        // contributes no modifier and must leave time for the actual step.
        let checkout_refusal = |error: crate::durability::DurabilityError| {
            if error.is_holder_unavailable() {
                Unavailable
            } else {
                Rejected
            }
        };
        let (read, delta) = crate::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || {
                let note = copies.note(session);
                let current = store
                    .current_session_at(session)
                    .await
                    .map_err(checkout_refusal)?
                    .0;
                if current.session_state() != GameSessionState::Active
                    && !(forced && current.session_state() == GameSessionState::Reconnectable)
                {
                    return Err(Rejected);
                }
                let fence = CurrentCharacterItemFence {
                    character_id: crate::domain::CharacterId::from_bytes(
                        *current.commit().character_id().as_bytes(),
                    )
                    .map_err(|_| Rejected)?,
                    game_session_id: session,
                    connection_generation: current.current_connection_generation(),
                    character_lease_generation: current.current_character_lease().generation(),
                    runtime_scope: current.current_runtime_scope(),
                    scope_ownership_generation: current.current_scope_generation(),
                };
                if fence.runtime_scope != scope || fence.scope_ownership_generation != generation {
                    return Err(Rejected);
                }
                let read = self
                    .root
                    .read_movement_equipment(self.character, self.holder, &fence, digest)
                    .await
                    .map_err(|error| match error {
                        crate::durability::character_equipment::EquipmentError::Durability(
                            error,
                        ) => checkout_refusal(error),
                        _ => Rejected,
                    })?;
                if read.fence() != &fence
                    || read.equipment().character != *fence.character_id.as_bytes()
                    || read.equipment().content_digest != digest
                {
                    return Err(Rejected);
                }
                // The SQL reader already locked the current fence. A separately fresh
                // admission observation also rejects handover while that read awaited.
                let after = store
                    .current_session_at(session)
                    .await
                    .map_err(checkout_refusal)?
                    .0;
                if (after.session_state() != GameSessionState::Active
                    && !(forced && after.session_state() == GameSessionState::Reconnectable))
                    || after.commit().character_id() != current.commit().character_id()
                    || after.current_connection_generation() != fence.connection_generation
                    || after.current_character_lease().generation()
                        != fence.character_lease_generation
                    || after.current_runtime_scope() != fence.runtime_scope
                    || after.current_scope_generation() != fence.scope_ownership_generation
                {
                    return Err(Rejected);
                }
                // A write during these reads makes the snapshot old: read again within the budget.
                if !copies.unmoved(note) {
                    return Err(Unavailable);
                }
                let read = Arc::new(copies.worn_read(read));
                copies.install_worn(note, &read);
                let delta = self.equipment_delta(&read, source).ok_or(Rejected)?;
                Ok((read, delta))
            })
            .await
            .ok()?;
        Some(MovementEquipmentRead {
            actor,
            session,
            position,
            before,
            read,
            delta,
        })
    }
}
