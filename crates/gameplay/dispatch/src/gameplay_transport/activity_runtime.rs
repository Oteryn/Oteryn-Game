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
    pub(super) async fn register_current_runtime(&self) -> Result<(), ()> {
        self.activities().register_current_runtime().await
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
}

include!("activity_runtime/lookup.rs");

include!("activity_runtime/refusal_tests.rs");

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "activity_runtime/switch_tests.rs"]
mod switch_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "activity_runtime/lineage_tests.rs"]
mod lineage_tests;
