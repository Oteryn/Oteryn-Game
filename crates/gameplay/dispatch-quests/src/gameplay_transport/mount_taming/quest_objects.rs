//! Closed carried-tool callbacks routed through the existing World receipt owner.

use oteryn_gameplay_quests::quest::world_callbacks::ItemOnTarget;

/// Match the exact production key of the required tool or an authored alternative.
pub fn is_required_tool(required: &ItemOnTarget, production_key: &str) -> bool {
    production_key == required.item
        || required
            .alternatives
            .iter()
            .any(|item| item == production_key)
}

/// Select only the wire subject observed in the fenced inventory snapshot.
/// This read does not grant mutation authority; the World writer locks custody.
pub fn matches_source(
    subject: &oteryn_protocol_oteryn::world_object::UseTarget,
    resolved: Option<[u8; 16]>,
    candidate: [u8; 16],
    current_definition: Option<std::num::NonZeroU32>,
) -> bool {
    use oteryn_protocol_oteryn::world_object::UseTarget;
    match subject {
        UseTarget::Item(_) => resolved == Some(candidate),
        UseTarget::ItemByDefinition(definition) => {
            resolved.is_none() && current_definition == Some(*definition)
        }
        UseTarget::WorldObject(_) => false,
    }
}
