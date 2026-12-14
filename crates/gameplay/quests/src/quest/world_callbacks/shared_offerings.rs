//! A timed encounter funded by repeated uses of a carried item at one placement.
use super::{ActorKind, Callback, Trigger, effects::SharedOfferings};
use crate::quest::QuestTransition;

pub(super) const DOCUMENT: &str =
    include_str!("../../../../../../content/quests/world-callbacks/nrwicked-minibosses.json");

impl Callback {
    pub fn shared_encounter_offering(&self) -> Option<SharedOfferings> {
        self.effects.encounter.as_ref()?.timing?.shared_offerings
    }
}

pub(super) fn valid(callback: &Callback) -> bool {
    let keyed = callback
        .key
        .starts_with("oteryn:quest-callback/shared-offering/");
    let Some(rule) = callback.shared_encounter_offering() else {
        return !keyed;
    };
    let Some((encounter, timing)) = callback
        .effects
        .encounter
        .as_ref()
        .and_then(|e| Some((e, e.timing?)))
    else {
        return false;
    };
    let mut other_effects = callback.effects.clone();
    other_effects.encounter = None;
    keyed
        && encounter.minimum_level == 0
        && rule.threshold > 1
        && rule.despawn_after_ms > 0
        && timing.spawn_after_ms.saturating_add(rule.despawn_after_ms) <= timing.reset_after_ms
        && callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback.selector.position.is_some()
        && callback.selector.ordinal.is_some()
        && callback.selector.appearance.is_some()
        && !callback.has_state()
        && callback.lever.is_none()
        && callback.passages.is_empty()
        && callback.world_requirements.is_empty()
        && callback.teleport.is_none()
        && other_effects == Default::default()
        && callback.item_on_target.as_ref().is_some_and(|input| {
            input.selected_instance
                && !input.reusable
                && input.count == 1
                && input.replacement.is_none()
                && input.target_replacement.is_none()
                && !input.target_remove
                && input.ingredients.is_empty()
        })
}

fn registered_row(key: &str) -> Option<&'static Callback> {
    let rows = super::embedded_callbacks().ok()?;
    let at = rows
        .binary_search_by(|row| row.key.as_str().cmp(key))
        .ok()?;
    let row = &rows[at];
    row.shared_encounter_offering().map(|_| row)
}

pub fn registered_callback(callback: &Callback) -> bool {
    registered_row(&callback.key) == Some(callback)
}

pub fn registered_transition(transition: &QuestTransition) -> bool {
    transition.effects.is_empty()
        && !transition.completes
        && registered_row(&transition.key)
            .and_then(|row| super::primary_transition(row).ok())
            .as_ref()
            == Some(transition)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_offering_requires_fenced_consumption_and_intervals_inside_cooldown()
    -> Result<(), String> {
        let rows = super::super::parse(DOCUMENT)?;
        for row in &rows {
            assert!(row.requires_durable_commit());
            assert!(!row.has_personal_state());
            assert!(registered_transition(&super::super::primary_transition(
                row
            )?));
            let mut invalid = row.clone();
            invalid.item_on_target.as_mut().ok_or("offering")?.reusable = true;
            assert!(super::super::validate_callbacks(&[invalid]).is_err());
            let mut invalid = row.clone();
            invalid
                .effects
                .encounter
                .as_mut()
                .ok_or("encounter")?
                .timing
                .as_mut()
                .ok_or("timing")?
                .shared_offerings
                .as_mut()
                .ok_or("offerings")?
                .despawn_after_ms = u32::MAX;
            assert!(super::super::validate_callbacks(&[invalid]).is_err());
        }
        Ok(())
    }
}
