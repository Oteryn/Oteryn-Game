//! Native runtime directory for accepted activity handoffs.
//!
//! The directory retains already allocated and activated owners. It never writes
//! grants, assignments or readiness, and never turns a source Channel pin into an
//! activity template. Connection dispatch changes its composed owner as one unit.

use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::DurabilityError;
use crate::durability::runtime_scope_assignment::{
    AssignmentError, AssignmentState, RegistrationError, RuntimeScopeAssignment,
};
use crate::foundation::{ChannelRuntimeV1, GameSessionId, RuntimeScopeRefV1};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) mod source_bundle;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::SharedOwner;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityConnectionSwitch, ActivityRuntimeAssets, ActivityRuntimeRegistrationError,
    ActivityRuntimeRegistry, ActivityTemplateKey,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityRefusalPrune, RegisteredRuntime, ScopeKey,
};

include!("activity_runtime/transfer.rs");

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn register_current_runtime(&self) -> Result<(), ()> {
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        runtime.owner_fence().map_err(|_| ())?;
        self.activity_runtimes.insert(RegisteredRuntime {
            scope: binding.runtime_scope(),
            generation: binding.scope_generation().get(),
            assignment_source_revision: binding.source_revision(),
            template: None,
            runtime: self.runtime.clone(),
            door: self.door.clone(),
            states: Arc::clone(&self.states),
            lane: self.spell_lane.clone(),
            required_capabilities: Arc::clone(&self.required_capabilities),
            assets: ActivityRuntimeAssets {
                movement_cells: self.movement_cells.clone(),
                rooms: self.rooms.clone(),
            },
        })
    }

    /// Called by the existing activation owner with its consumed native template
    /// parts. Current allocation and Node possession are independently re-read;
    /// registration does not publish readiness or make a historical receipt current.
    pub async fn register_activity_runtime(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
    ) -> Result<(), ActivityRuntimeRegistrationError> {
        // A generic template runtime is no qualified source room: its
        // creatures keep main's classic death path.
        let mut runtime = runtime;
        runtime
            .use_classic_creature_deaths()
            .map_err(|_| ActivityRuntimeRegistrationError::ContentUnavailable)?;
        self.register_activity_runtime_with_callbacks(
            template, assignment, runtime, door, assets, None,
        )
        .await
    }

    pub(super) async fn register_activity_runtime_with_callbacks(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
        source_callbacks: Option<super::soul_war_callbacks::SoulWarCallbacks>,
    ) -> Result<(), ActivityRuntimeRegistrationError> {
        self.register_activity_runtime_with_room(
            template,
            assignment,
            runtime,
            door,
            assets,
            source_callbacks,
            None,
        )
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the source-qualified room accompanies independently owned runtime registration parts"
    )]
    pub(super) async fn register_source_activity_runtime(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
        source_callbacks: Option<super::soul_war_callbacks::SoulWarCallbacks>,
        room: Arc<crate::content::QualifiedNativeEntryRoom>,
    ) -> Result<(), ActivityRuntimeRegistrationError> {
        let role = room
            .pinned_activity_source_room()
            .ok_or(ActivityRuntimeRegistrationError::ContentUnavailable)?;
        let pin = runtime.content_pin();
        if template.key != format!("oteryn:room.{}-source", role.name())
            || !matches!(
                room.movement_cells().index(),
                crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
            )
            || room.frame_binding().digest() != pin.frame_binding_digest()
            || room.map_revision_digest() != pin.map_revision_digest()
            || room.compiled().server_digest() != pin.server_artifact_digest()
            || room.compiled().client_digest() != pin.client_artifact_digest()
        {
            return Err(ActivityRuntimeRegistrationError::ContentUnavailable);
        }
        self.register_activity_runtime_with_room(
            template,
            assignment,
            runtime,
            door,
            assets,
            source_callbacks,
            Some(room),
        )
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the existing independently qualified runtime owners remain one registration"
    )]
    async fn register_activity_runtime_with_room(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
        source_callbacks: Option<super::soul_war_callbacks::SoulWarCallbacks>,
        source_room: Option<Arc<crate::content::QualifiedNativeEntryRoom>>,
    ) -> Result<(), ActivityRuntimeRegistrationError> {
        if template.key.is_empty()
            || template.key.len() > 512
            || template.revision.is_empty()
            || template.revision.len() > 128
            || !matches!(assignment.scope, RuntimeScopeRefV1::Instance { .. })
            || assignment.scope.world_id() != self.world_id
            || assignment.state != AssignmentState::Assigned
            || assignment.holder != Some(self.holder.fact())
        {
            return Err(ActivityRuntimeRegistrationError::ContentUnavailable);
        }
        self.root
            .require_current_node_registration(self.holder)
            .await
            .map_err(|error| match error {
                RegistrationError::NotCurrent => {
                    ActivityRuntimeRegistrationError::AuthorityRejected
                }
                _ => ActivityRuntimeRegistrationError::ContentUnavailable,
            })?;
        if self
            .root
            .read_runtime_scope_assignment(assignment.scope)
            .await
            .map_err(|error| match error {
                AssignmentError::Unavailable(DurabilityError::InvalidStoredState) => {
                    ActivityRuntimeRegistrationError::AuthorityRejected
                }
                _ => ActivityRuntimeRegistrationError::ContentUnavailable,
            })?
            .as_ref()
            != Some(assignment)
        {
            return Err(ActivityRuntimeRegistrationError::AuthorityRejected);
        }
        let binding = runtime.binding();
        let pin = runtime.content_pin();
        let active = self
            .active_generation
            .ok_or(ActivityRuntimeRegistrationError::ContentUnavailable)?;
        let room = assets
            .rooms()
            .gate_native_combat_cast()
            .ok_or(ActivityRuntimeRegistrationError::ContentUnavailable)?;
        if let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            assets.movement_cells().index()
        {
            use crate::map::boot::BundleCollisionIndexExt;
            if index.map().overlay.runtime_scope() != assignment.scope {
                return Err(ActivityRuntimeRegistrationError::ContentUnavailable);
            }
        }
        if binding.runtime_scope() != assignment.scope
            || binding.scope_generation().get() != assignment.ownership_generation
            || binding.source_revision() != assignment.source_revision
            || binding.node_id() != self.holder.fact().node_id()
            || binding.node_registration_revision() != self.holder.fact().registration_revision()
            || pin.world_id() != self.world_id
            || pin.activation_sequence() != active.activation_sequence()
            || pin.server_artifact_digest() != active.identity().server_artifact_digest()
            || pin.client_artifact_digest() != active.identity().client_artifact_digest()
            || room.compiled().server_digest() != pin.server_artifact_digest()
            || assets.movement_cells().scope().world_id != self.world_id
            || assets.movement_cells() != room.movement_cells()
            || runtime.owner_fence().is_err()
        {
            return Err(ActivityRuntimeRegistrationError::ContentUnavailable);
        }
        let guards = crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(
            self.root.clone(),
        );
        let guard=guards.load(&[crate::foundation::admission_authority_publication::AdmissionAuthorityGuardKeyV1::Runtime(assignment.scope)])
            .await.map_err(|_| ActivityRuntimeRegistrationError::ContentUnavailable)?.into_iter().next().flatten().ok_or(ActivityRuntimeRegistrationError::ContentUnavailable)?;
        let crate::foundation::admission_authority_publication::AdmissionAuthorityGuardStateV1::Runtime {world_policy_revision,..}=guard.state else {return Err(ActivityRuntimeRegistrationError::ContentUnavailable);};
        let required_capabilities = self
            .required_capabilities
            .for_activity_runtime(
                assignment.scope,
                assignment.ownership_generation,
                &world_policy_revision,
            )
            .map_err(|_| ActivityRuntimeRegistrationError::ContentUnavailable)?;
        // The source registration must retain the same immutable room already
        // owned by its seam assets, not a second room authority beside them.
        if source_room
            .as_deref()
            .is_some_and(|source| !std::ptr::eq(source, room))
        {
            return Err(ActivityRuntimeRegistrationError::ContentUnavailable);
        }
        let mut states = self.states.for_activity();
        states.register_ghulosh(&template.key, &runtime, room, active)?;
        if let Some(callbacks) = source_callbacks {
            states.spell_states.get_mut().soul_war_callbacks = callbacks;
        }
        if let Some(source) = source_room.as_deref() {
            let spells = states.spell_states.get_mut();
            spells
                .soul_war_callbacks
                .prepare_ambient_entry(active, source)
                .map_err(|_| ActivityRuntimeRegistrationError::ContentUnavailable)?;
            spells
                .spite_global
                .register_source_instance(
                    &runtime,
                    active
                        .native_gameplay()
                        .ok_or(ActivityRuntimeRegistrationError::ContentUnavailable)?,
                    source,
                    self.owner_now().get(),
                )
                .map_err(|_| ActivityRuntimeRegistrationError::ContentUnavailable)?;
        }
        states
            .spell_states
            .lock()
            .await
            .initialize_owner_bookkeeping(&runtime)
            .ok_or(ActivityRuntimeRegistrationError::ContentUnavailable)?;
        self.activity_runtimes
            .insert(RegisteredRuntime {
                scope: assignment.scope,
                generation: assignment.ownership_generation,
                assignment_source_revision: assignment.source_revision,
                template: Some(template),
                runtime: Arc::new(tokio::sync::Mutex::new(runtime)).into(),
                door: Arc::new(tokio::sync::Mutex::new(door)).into(),
                states: Arc::new(states),
                lane: crate::durability::spell_owner_commit::SpellLane::for_scope(assignment.scope),
                assets,
                required_capabilities,
            })
            .map_err(|_| ActivityRuntimeRegistrationError::ContentUnavailable)
    }
}

include!("activity_runtime/lookup.rs");

fn move_session_entry<T>(
    source: &Mutex<HashMap<GameSessionId, T>>,
    destination: &Mutex<HashMap<GameSessionId, T>>,
    old: GameSessionId,
    new: GameSessionId,
) -> Result<(), ()> {
    let mut source = source.lock().map_err(|_| ())?;
    let mut destination = destination.lock().map_err(|_| ())?;
    if destination.contains_key(&new) {
        // Retry after another post-commit owner was unavailable; an owned entry
        // already moved is never cloned or overwritten from stale state.
        return if source.contains_key(&old) {
            Err(())
        } else {
            Ok(())
        };
    }
    destination.try_reserve(1).map_err(|_| ())?;
    if let Some(value) = source.remove(&old) {
        destination.insert(new, value);
    }
    Ok(())
}

include!("activity_runtime/refusal_tests.rs");

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "activity_runtime/switch_tests.rs"]
mod switch_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "activity_runtime/lineage_tests.rs"]
mod lineage_tests;
