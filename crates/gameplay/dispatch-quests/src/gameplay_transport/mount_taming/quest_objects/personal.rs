//! A reusable tool on a fixed object can advance a personal stage once.
//! This only selects the carried-tool owner. The world writer checks the
//! exact instance, position and stage again under the character fence.
use super::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::{ActorKind, Trigger};

pub(super) fn accepts(row: &Callback) -> bool {
    row.actor_kind == ActorKind::Player
        && row.trigger == Trigger::Use
        && row.requires_world_admission
        && row.selector.position.is_some()
        && row.selector.appearance.is_some()
        && row.item_on_target.as_ref().is_some_and(|tool| {
            tool.reusable && tool.selected_instance && tool.ingredients.is_empty()
        })
        && row.effects.is_empty()
        && row.teleport.is_none()
        && row.passages.is_empty()
        && row.offerings.is_empty()
        && row.has_state_writes()
        && row.storage.iter().any(|s| {
            !s.preserve
                && !s.read_only
                && !s.increment
                && s.minimum == s.maximum
                && s.set > s.maximum
        })
}
