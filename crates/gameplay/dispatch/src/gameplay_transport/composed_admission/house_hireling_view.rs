//! Views of the native House owner. Ephemeral actors never enter durable Hireling receipts.
use super::*;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::world_map::house_hireling_view::direction;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::world_map::house_hireling_view::{entities, lights};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn hireling_actor_bindings(
        runtime: &ChannelRuntimeV1,
        observer: ExactActorRef,
        session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::hireling::management::Reply> {
        AdmissionOwners::hireling_actor_bindings(runtime, observer, session)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "house_hireling_view/tests.rs"]
mod tests;
