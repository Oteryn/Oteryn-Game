//! Native runtime directory for accepted activity handoffs.
//!
//! The directory retains already allocated and activated owners. It never writes
//! grants, assignments or readiness, and never turns a source Channel pin into an
//! activity template. Connection dispatch changes its composed owner as one unit.

pub mod source_bundle;

use crate::durability::DurabilityError;
use crate::durability::runtime_scope_assignment::{
    AssignmentError, AssignmentState, RegistrationError, RuntimeScopeAssignment,
};
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityRuntimeAssets, ActivityRuntimeRegistrationError, ActivityTemplateKey, RegisteredRuntime,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionOwners, AdmissionRetryBudget, transient_preparation,
};
use std::ops::Deref;
use std::sync::Arc;

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    #[allow(clippy::result_unit_err)]
    pub async fn register_current_runtime(&self) -> Result<(), ()> {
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

    /// The lifecycle calls this only after its fresh durable retirement witness
    /// and Ground Complete. Minimal session lineage survives lost wire receipts;
    /// completed tokens must not retain the retired physical runtime forever.
    #[allow(clippy::result_unit_err)]
    pub async fn retire_and_unregister_activity(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<(), ()> {
        let Some(owner) = self.activity_runtimes.get(scope, generation) else {
            return Ok(());
        };
        if owner.template.is_none() {
            return Err(());
        }
        self.prune_completed_activity_entries(scope, generation)
            .await?;
        self.prune_completed_activity_returns(scope, generation)
            .await?;
        let mut runtime = owner.runtime.lock().await;
        self.activity_runtimes
            .retire_and_remove(&owner, &mut runtime)
    }
}

impl<'a, 'f, 's, H: ActivitiesHost<'a>> ActivitiesOwner<'_, 'a, 'f, 's, H> {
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

    pub async fn register_activity_runtime_with_callbacks(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
        source_callbacks: Option<
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::SoulWarCallbacks,
        >,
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
    pub async fn register_source_activity_runtime(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
        source_callbacks: Option<
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::SoulWarCallbacks,
        >,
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
    pub async fn register_activity_runtime_with_room(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
        source_callbacks: Option<
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::SoulWarCallbacks,
        >,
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
        // The lever may already have published its room, so a busy database must not turn into
        // a final refusal here: the three reads are asked again within the command's time.
        let guards = crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(
            self.root.clone(),
        );
        let guard_key = crate::foundation::admission_authority_publication::AdmissionAuthorityGuardKeyV1::Runtime(assignment.scope);
        let (current, guard) = AdmissionRetryBudget::for_command(self.root)
            .retry_preparation(async || {
                #[cfg(any(test, feature = "test-support"))]
                if let Some(error) = oteryn_gameplay_dispatch_core::gameplay_transport::activity_content::registration_read_fault() {
                    return Err(error);
                }
                match self
                    .root
                    .require_current_node_registration(self.holder)
                    .await
                {
                    Ok(()) => {}
                    Err(RegistrationError::Unavailable(error)) => return Err(error),
                    Err(RegistrationError::NotCurrent) => return Ok((None, None)),
                    Err(RegistrationError::Rejected) => return Err(DurabilityError::Unavailable),
                }
                let current = match self
                    .root
                    .read_runtime_scope_assignment(assignment.scope)
                    .await
                {
                    Ok(current) => current,
                    Err(AssignmentError::Unavailable(DurabilityError::InvalidStoredState)) => {
                        return Ok((None, None));
                    }
                    Err(AssignmentError::Unavailable(error)) => return Err(error),
                    Err(_) => return Err(DurabilityError::Unavailable),
                };
                let guard = guards.load(std::slice::from_ref(&guard_key)).await?;
                Ok((current, guard.into_iter().next().flatten()))
            })
            .await
            .map_err(|error| {
                if transient_preparation(&error) {
                    ActivityRuntimeRegistrationError::Busy
                } else {
                    ActivityRuntimeRegistrationError::ContentUnavailable
                }
            })?;
        if current.as_ref() != Some(assignment) {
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
        let guard = guard.ok_or(ActivityRuntimeRegistrationError::ContentUnavailable)?;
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
