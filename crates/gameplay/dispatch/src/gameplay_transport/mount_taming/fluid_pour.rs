use oteryn_gameplay_quests::quest::world_callbacks::Callback;

/// Resolve a bare-ground click only for an exact authored fluid-pour selector.
pub(super) fn fluid_pour_target(
    map: &crate::map::boot::BundleMap,
    callbacks: &[Callback],
    position: oteryn_protocol_oteryn::actor_spell::SpellTargetPosition,
) -> Option<oteryn_protocol_oteryn::world_object::WorldObjectTarget> {
    use crate::map::{
        overlay::TilePos,
        view::{MapFacts, placement_key},
    };
    use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
    let floor = i8::try_from(position.floor)
        .ok()?
        .checked_abs()?
        .checked_neg()?;
    let at = TilePos {
        x: position.x.try_into().ok()?,
        y: position.y.try_into().ok()?,
        floor,
    };
    let mut candidates = callbacks.iter().filter_map(|callback| {
        callback.effects.pour_fluid?;
        let source = callback.selector.native.as_ref()?;
        if (source.position.x, source.position.y, source.position.floor) != (at.x, at.y, at.floor) {
            return None;
        }
        let key = placement_key(at, source.ordinal)?;
        super::super::quest_callbacks::matches(map, callback, key).then_some(key)
    });
    let key = candidates.next()?;
    if candidates.any(|other| other != key) {
        return None;
    }
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Some(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}
