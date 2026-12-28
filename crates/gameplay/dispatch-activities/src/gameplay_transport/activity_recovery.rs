//! Authenticated activity-session routing and authoritative scope projection.
//! Historical links and authored cells never restore control or reset live state.

use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionState, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_recovery::projection_refusal;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    ActivityScopeProjection, AdmittedSession,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionOwners, AdmissionRetryBudget, item_fence_of,
};
use oteryn_protocol_oteryn::activity_scope::{
    ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
};
use std::ops::Deref;

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    /// After a real ClientResume this is the committed binding projected in the
    /// initial full snapshot. The same domain is a source-stream barrier during
    /// a live handoff; initial projection never resets its new stream twice.
    #[allow(clippy::result_unit_err)]
    pub async fn project_activity_scope(
        &self,
        admitted: AdmittedSession,
    ) -> Result<ActivityScopeProjection, ()> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1)
        {
            return Ok(ActivityScopeProjection::Unclassified);
        }
        let (Some(fence), Some(controller), Some(actor)) = (
            admitted.item_fence,
            admitted.controller,
            admitted.runtime_actor,
        ) else {
            return Ok(ActivityScopeProjection::Unclassified);
        };
        // House's older virtual custody remains its own accepted protocol path.
        if actor.runtime_scope() != fence.runtime_scope {
            return Ok(ActivityScopeProjection::Unclassified);
        }
        let handoffs = ActivityHandoffOwner::new(self.root.clone());
        let retry = AdmissionRetryBudget::for_foreground_root(&admitted.game_session_id, self.root)
            .map_err(|_| ())?;
        // A closure given to the budget would keep the caller from proving this future `Send`.
        let candidate = loop {
            let read = async {
                self.root.await_ready().await.map_err(projection_refusal)?;
                if !handoffs
                    .observe_transfer_lineage(admitted.game_session_id)
                    .await
                    .map_err(projection_refusal)?
                {
                    return Ok(None);
                }
                handoffs
                    .transfer_recovery(admitted.game_session_id)
                    .await
                    .map_err(projection_refusal)
            };
            match read.await {
                Ok(candidate) => break candidate,
                Err(refusal) => {
                    if !retry.retries_unavailable(refusal).await {
                        return Err(());
                    }
                }
            }
        };
        let Some(candidate) = candidate else {
            // Destination and return bindings are only inserted on new GameSession IDs.
            return Ok(ActivityScopeProjection::Ordinary);
        };
        if candidate.current_session != admitted.game_session_id
            || candidate.runtime_scope != fence.runtime_scope
            || candidate.scope_generation != fence.scope_ownership_generation
            || candidate.connection_generation != admitted.continuity.connection_generation
            || candidate.lease_generation != fence.character_lease_generation
            || candidate.account != controller.account_id
            || candidate.current.character_id.as_bytes() != fence.character_id.as_bytes()
            || !admitted
                .continuity
                .selected_capabilities
                .is_exactly(&candidate.selected_capabilities)
        {
            return Err(());
        }
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let (current, _) = loop {
            let read = async {
                self.root.await_ready().await.map_err(projection_refusal)?;
                store
                    .current_session_at(admitted.game_session_id)
                    .await
                    .map_err(projection_refusal)
            };
            match read.await {
                Ok(current) => break current,
                Err(refusal) => {
                    if !retry.retries_unavailable(refusal).await {
                        return Err(());
                    }
                }
            }
        };
        if item_fence_of(current) != Some(fence)
            || current.session_state() != GameSessionState::Active
            || current.current_transport() != Some(controller.transport)
        {
            return Err(());
        }
        let scoped = self.host.resolve_runtime_view(admitted).await?;
        let owner = self.view_of(scoped.as_ref().unwrap_or(self.host));
        if !owner.required_capabilities.matches_current(
            fence.runtime_scope,
            fence.scope_ownership_generation.get(),
            &candidate.current.world_policy_revision,
        ) {
            return Err(());
        }
        let runtime = owner.runtime.lock().await;
        runtime.owner_fence().map_err(|_| ())?;
        let control = runtime
            .player_control_facts(actor, admitted.game_session_id)
            .map_err(|_| ())?;
        let lease = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .map_err(|_| ())?;
        if control.control_loss.is_some()
            || lease.generation() != fence.character_lease_generation
            || lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || runtime.content_pin().server_artifact_digest()
                != candidate.destination_content.server_artifact_digest
            || runtime.content_pin().frame_binding_digest()
                != candidate.destination_content.coordinate_frame_digest
            || runtime.map_revision_digest() != candidate.destination_content.map_revision_digest
        {
            return Err(());
        }
        let scope = match fence.runtime_scope {
            RuntimeScopeRefV1::Channel {
                world_id,
                channel_id,
            } => ActivityScope::Channel {
                world: *world_id.as_bytes(),
                channel: *channel_id.as_bytes(),
            },
            RuntimeScopeRefV1::Instance {
                world_id,
                instance_id,
            } => ActivityScope::Instance {
                world: *world_id.as_bytes(),
                instance: instance_id,
            },
        };
        encode_activity_scope(&ActivityScopeSnapshot {
            requires_ack: false,
            // A return is its own immutable transition, as in the live barrier.
            // The group handoff remains separate authority/audit provenance.
            handoff: candidate.return_id.unwrap_or(candidate.handoff_id),
            source_session: *candidate.source_session.as_bytes(),
            session: *admitted.game_session_id.as_bytes(),
            scope,
            scope_generation: fence.scope_ownership_generation.get(),
            connection_generation: admitted.continuity.connection_generation,
            lease_generation: fence.character_lease_generation,
            selection: candidate.selected_capabilities,
        })
        .map(ActivityScopeProjection::Snapshot)
        .map_err(|_| ())
    }
}
