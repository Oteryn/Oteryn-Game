//! Native runtime directory for accepted activity handoffs.
//!
//! The directory retains already allocated and activated owners. It never writes
//! grants, assignments or readiness, and never turns a source Channel pin into an
//! activity template. Connection dispatch changes its composed owner as one unit.

use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::runtime_scope_assignment::RuntimeScopeAssignment;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::GameSessionId;
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use std::sync::Arc;

pub(super) mod source_bundle;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::SharedOwner;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityConnectionSwitch, ActivityRuntimeAssets, ActivityRuntimeRegistrationError,
    ActivityRuntimeRegistry, ActivityTemplateKey,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityRefusalPrune, RegisteredRuntime, ScopeKey,
};

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) async fn retire_and_unregister_activity(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<(), ()> {
        self.activities()
            .retire_and_unregister_activity(scope, generation)
            .await
    }
}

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

    pub async fn register_activity_runtime(
        &self,
        template: ActivityTemplateKey,
        assignment: &RuntimeScopeAssignment,
        runtime: ChannelRuntimeV1,
        door: crate::world_runtime::LocalObjectRuntime,
        assets: ActivityRuntimeAssets<'a>,
    ) -> Result<(), ActivityRuntimeRegistrationError> {
        self.activities()
            .register_activity_runtime(template, assignment, runtime, door, assets)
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
        self.activities()
            .register_activity_runtime_with_callbacks(
                template,
                assignment,
                runtime,
                door,
                assets,
                source_callbacks,
            )
            .await
    }

    #[allow(clippy::too_many_arguments)]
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
        self.activities()
            .register_source_activity_runtime(
                template,
                assignment,
                runtime,
                door,
                assets,
                source_callbacks,
                room,
            )
            .await
    }
}

include!("activity_runtime/lookup.rs");

include!("activity_runtime/refusal_tests.rs");

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "activity_runtime/switch_tests.rs"]
mod switch_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "activity_runtime/lineage_tests.rs"]
mod lineage_tests;
