//! Core part of `gameplay_transport::composed_admission::world_map::house_hireling_view`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::super::BundleCollisionIndexExt;
use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// Call under the current runtime lock after the durable House read was reconciled.
    pub fn hireling_actor_bindings(
        runtime: &ChannelRuntimeV1,
        observer: ExactActorRef,
        session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::hireling::management::Reply> {
        use oteryn_protocol_oteryn::hireling::management::{HirelingActorBinding, Reply};
        let bindings = runtime
            .house_hireling_entities(observer, session)
            .ok()?
            .into_iter()
            .map(|entry| {
                Some(HirelingActorBinding {
                    hireling: crate::durability::house_hireling::npc_identity(&entry.key)?,
                    entity: EntityRef {
                        identity: entry.actor.placement_identity(),
                        generation: entry.actor.actor_local_generation(),
                    },
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let reply = Reply::Projection(bindings);
        reply.encode()?;
        Some(reply)
    }
}
