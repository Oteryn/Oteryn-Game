//! A repeatable step can leave a temporary field at each paid position.
use super::*;

pub(super) fn valid(callback: &Callback) -> bool {
    let Some(field) = callback.effects.offering_field else {
        return true;
    };
    let mut positions = std::collections::BTreeSet::new();
    field.appearance != 0
        && (1..=3_600_000).contains(&field.lifetime_ms)
        && callback.trigger == Trigger::StepIn
        && callback.actor_kind == ActorKind::Player
        && callback.teleport.is_some()
        && callback.requires_world_admission
        && callback.has_state_writes()
        && !callback.reversible
        && callback.lever.is_none()
        && callback.passages.is_empty()
        && !callback.offerings.is_empty()
        && callback.offerings.iter().all(|item| {
            item.count == 1
                && Some(item.position) != callback.selector.position
                && positions.insert(item.position)
        })
        && callback.effects.shared
            == CallbackEffects {
                offering_field: Some(field),
                ..Default::default()
            }
}
