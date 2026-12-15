//! Authenticated activity-session routing and authoritative scope projection.
//! Historical links and authored cells never restore control or reset live state.
use super::{
    ComposedFreshAdmission,
    connection::{ActivityScopeProjection, AdmittedSession},
};
use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1;
use crate::foundation::{GameSessionState, RuntimeScopeRefV1};
use oteryn_protocol_oteryn::activity_scope::{
    ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
};

pub(super) fn projection_refusal(
    error: crate::durability::DurabilityError,
) -> super::connection::AdmissionRefusal {
    match error {
        error if error.is_holder_unavailable() => super::connection::AdmissionRefusal::Unavailable,
        _ => super::connection::AdmissionRefusal::Rejected,
    }
}

fn record_activity_scope_refusal(stage: &'static str, kind: &'static str) {
    super::operator_event(&format!(
        "event=activity_scope_projection_refused stage={stage} kind={kind}"
    ));
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn note_activity_input(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1)
        {
            return Ok(());
        }
        let (Some(fence), Some(controller)) = (admitted.item_fence, admitted.controller) else {
            return Err(crate::durability::DurabilityError::SessionUseAuthorization(
                GameSessionUseAuthorizationErrorV1::StaleAuthority,
            ));
        };
        // Re-prove the same transport/fences on every idempotent attempt, retaining
        // the distinction between a transient holder failure and a lost fence.
        let budget = super::AdmissionRetryBudget::for_foreground_command(self.root)?;
        budget
            .retry_input_guard(async || {
                ActivityHandoffOwner::new(self.root.clone())
                    .note_transfer_input(self.holder, fence, controller.transport)
                    .await
                    .map_err(|error| match error {
                        // `retry_input_guard` keeps an unknown commit outcome distinct.
                        crate::durability::DurabilityError::Database(
                            crate::durability::SqlxFailureClass::RetryableStatement,
                        ) => crate::durability::DurabilityError::RootNotReady,
                        other => other,
                    })
            })
            .await
    }

    /// After a real ClientResume this is the committed binding projected in the
    /// initial full snapshot. The same domain is a source-stream barrier during
    /// a live handoff; initial projection never resets its new stream twice.
    pub(super) async fn project_activity_scope(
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
        let retry =
            super::AdmissionRetryBudget::for_foreground_root(&admitted.game_session_id, self.root)
                .map_err(|_| record_activity_scope_refusal("foreground", "unavailable"))?;
        let Some(candidate) = retry
            .retry_unavailable(async || {
                self.root.await_ready().await.map_err(projection_refusal)?;
                handoffs
                    .transfer_recovery(admitted.game_session_id)
                    .await
                    .map_err(projection_refusal)
            })
            .await
            .map_err(|reason| {
                let deadline_elapsed = crate::durability::holder_deadline()
                    .is_some_and(|deadline| tokio::time::Instant::now() >= deadline);
                let kind = if deadline_elapsed {
                    "join_deadline_elapsed"
                } else if reason == super::connection::AdmissionRefusal::Unavailable {
                    "holder_unavailable"
                } else {
                    "rejected"
                };
                record_activity_scope_refusal("transfer_recovery", kind);
            })?
        else {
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
            || candidate.selected_capabilities.as_slice()
                != admitted.continuity.selected_capabilities.as_slice()
        {
            return Err(());
        }
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let (current, _) = retry
            .retry_unavailable(async || {
                self.root.await_ready().await.map_err(projection_refusal)?;
                store
                    .current_session_at(admitted.game_session_id)
                    .await
                    .map_err(projection_refusal)
            })
            .await
            .map_err(|_| ())?;
        if super::item_fence_of(current) != Some(fence)
            || current.session_state() != GameSessionState::Active
            || current.current_transport() != Some(controller.transport)
        {
            return Err(());
        }
        let scoped = self.resolve_runtime_view(admitted).await?;
        let owner = scoped.as_ref().unwrap_or(self);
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
