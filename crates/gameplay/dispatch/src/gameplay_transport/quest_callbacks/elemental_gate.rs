//! A successful field cast may be the final input for a nearby gate. Do not
//! hold the Channel across the advisory read. Reject a changed map revision.
use super::super::ComposedFreshAdmission;
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{
    tile, world_requirements_match,
};
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn publish_elemental_gate(
        &self,
        at: SpellTargetPosition,
    ) -> Option<()> {
        let c = self.callback_content().iter().find(|c| {
            c.effects.elemental_gate.as_ref().is_some_and(|gate| {
                c.offerings.iter().any(|o| {
                    o.item == gate.field
                        && i32::from(o.position.x) == at.x
                        && i32::from(o.position.y) == at.y
                        && i32::from(o.position.floor.unsigned_abs()) == i32::from(at.floor)
                })
            })
        })?;
        let map = self.bundle_map()?;
        let source = c.selector.native.as_ref()?;
        let cell = tile(source.position);
        let key = placement_key(cell, source.ordinal)?;
        let revision = map.facts.object_revision(key);
        let scope = crate::foundation::RuntimeScopeRefV1::channel(self.world_id, self.channel_id);
        if !world_requirements_match(map, c)
            || !self
                .root
                .elemental_gate_ready(self.character, scope, map.overlay.base().digest(), c)
                .await
                .ok()?
        {
            return None;
        }
        let runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        if !world_requirements_match(map, c) || map.facts.object_revision(key) != revision {
            return None;
        }
        let portal = map
            .facts
            .quest_callback_replacement(key, c.effects.requires_form?)?;
        map.facts
            .apply_quest_callback(
                key,
                revision,
                portal,
                &[],
                &[(key, portal, true)],
                false,
                None,
            )
            .then_some(())
    }
}
