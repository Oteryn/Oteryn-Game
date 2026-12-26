//! Core part of `gameplay_transport::house_transfer`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod admission;
pub mod session_views;

use super::ConnectionIdentifiers;
use super::house_query::host::AdmittedSession;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::house_transfer as wire;

/// Validate the live resident against the exact named-House handoff fence.
pub fn current_house_actor(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    fence: CurrentCharacterItemFence,
) -> bool {
    session == fence.game_session_id
        && runtime
            .house_actor_state(actor, session)
            .is_ok_and(|state| {
                state.scope == fence.runtime_scope
                    && state.generation == fence.scope_ownership_generation
                    && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && state.lease.generation() == fence.character_lease_generation
            })
        && runtime
            .house_player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn project_house_transfer(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Option<(u64, Vec<u8>)>, ()> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_HOUSE_TRANSFER_V1)
        {
            return Ok(None);
        }
        let retry = super::house_query::host::AdmissionRetryBudget::for_foreground_root(
            &admitted.game_session_id,
            self.root,
        )
        .map_err(|_| ())?;
        let Some(mut receipt) = retry
            .retry_unavailable(async || {
                self.root
                    .await_ready()
                    .await
                    .map_err(super::house_query::host::projection_refusal)?;
                self.root
                    .house_transfer_recovery(admitted.game_session_id)
                    .await
                    .map_err(super::house_query::host::projection_refusal)
            })
            .await
            .map_err(|_| ())?
        else {
            return Ok(None);
        };
        let fence = admitted.item_fence.ok_or(())?;
        let controller = admitted.controller.ok_or(())?;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let (session, _) = retry
            .retry_unavailable(async || {
                self.root
                    .await_ready()
                    .await
                    .map_err(super::house_query::host::projection_refusal)?;
                store
                    .current_session_at(admitted.game_session_id)
                    .await
                    .map_err(super::house_query::host::projection_refusal)
            })
            .await
            .map_err(|_| ())?;
        if session.session_state() != crate::foundation::GameSessionState::Active
            || session.current_transport() != Some(controller.transport)
            || super::house_query::host::item_fence_of(session) != Some(fence)
            || receipt.ack.session != *admitted.game_session_id.as_bytes()
            || receipt.ack.world != *admitted.world_id.as_bytes()
            || receipt.ack.channel != *admitted.channel_id.as_bytes()
            || receipt.ack.scope_generation != fence.scope_ownership_generation.get()
            || receipt.ack.lease_generation != fence.character_lease_generation
            || !admitted
                .continuity
                .selected_capabilities
                .is_exactly(&receipt.ack.selection)
            || (receipt.command == 0) != receipt.admission_restore
            || (receipt.admission_restore && receipt.ack.house.is_none())
        {
            return Err(());
        }
        let runtime = self.runtime.lock().await;
        let actor = admitted.runtime_actor.ok_or(())?;
        if let Some(house) = &receipt.ack.house {
            let state = runtime
                .house_actor_state(actor, admitted.game_session_id)
                .map_err(|_| ())?;
            if &state.house != house
                || state.scope != fence.runtime_scope
                || state.generation != fence.scope_ownership_generation
                || state.lease.generation() != fence.character_lease_generation
            {
                return Err(());
            }
        } else {
            let lease = runtime
                .bound_attacker_lease(actor, admitted.game_session_id)
                .map_err(|_| ())?;
            if fence.runtime_scope != RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
                || lease.generation() != fence.character_lease_generation
            {
                return Err(());
            }
        }
        drop(runtime);
        receipt.ack.connection_generation = admitted.continuity.connection_generation;
        Ok(Some((
            receipt.command,
            wire::encode_house_transfer_ack(&receipt.ack).map_err(|_| ())?,
        )))
    }
}
