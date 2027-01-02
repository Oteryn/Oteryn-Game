//! Initial-value contract for explicitly bound imported EXPLORE stage counters.

use super::{ActorKind, Callback, Storage, Trigger};

crate::quest::const_profile::profile! { "imported-explore.json";
    CHOSEN: &'static str = chosen: text,
    AUTHORED: &'static str = authored: text,
    RETURN_TRACK: &'static str = return_track: text,
    LEVER_TRACK: &'static str = lever_track: text,
    VAULT_EXIT: &'static str = vault_exit: text,
    VAULT_LEVER: &'static str = vault_lever: text,
    FIRST_STAGE: &'static str = first_stage: text,
}

/// Chosen exploration is a separate bounded profile, never a fabricated donor citation.
pub(super) fn admitted(callback: &Callback) -> bool {
    let Some(tail) = callback
        .quest
        .strip_prefix(crate::quest::const_profile::QUEST_PREFIX)
    else {
        return false;
    };
    let prefix = tail.strip_prefix("authored.").map_or_else(
        || format!("{CHOSEN}{tail}/"),
        |tail| format!("{AUTHORED}{tail}/"),
    );
    let Some(native) = &callback.selector.native else {
        return false;
    };
    callback.key.starts_with(super::witness::EXPLORE_PREFIX)
        && callback.trigger == Trigger::StepIn
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback
            .admission
            .as_ref()
            .is_none_or(|a| a.premium && !a.regular_blessings && !a.promotion)
        && callback.selector.position == Some(native.position)
        && callback.selector.appearance == Some(native.appearance)
        && native.ordinal == 0
        && callback.selector.unique.is_none()
        && callback.selector.action.is_none()
        && callback.lever.is_none()
        && !callback.reversible
        && !callback.opening_only
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.facing.is_none()
        && !callback.return_on_failure
        && callback.effects.is_empty()
        && callback.offerings.is_empty()
        && callback.item_on_target.is_none()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.native_rule.is_none()
        && callback.storage.iter().all(|s| {
            (s.track.starts_with(&prefix) || (s.preserve && s.minimum == s.maximum))
                && s.minimum >= 0
                && s.maximum >= s.minimum
                && !s.at_least
        })
        && callback.storage.iter().filter(|s| !s.preserve).count() == 2
        && callback
            .storage
            .iter()
            .filter(|s| !s.preserve && s.increment && s.set == 1)
            .count()
            == 1
        && callback
            .storage
            .iter()
            .filter(|s| {
                !s.preserve
                    && !s.increment
                    && s.track.contains("/visited/")
                    && s.minimum == 0
                    && s.maximum == 0
                    && s.set == 1
            })
            .count()
            == 1
        && callback.sources.iter().any(|s| {
            matches!(
                s.as_str(),
                "OTERYN_CHOSEN_EXPLORE_ENTRY:canonical-area-point;first-cycle-only"
                    | "OTERYN_CHOSEN_EXPLORE_ENTRY:source-map-approach;first-cycle-only"
                    | "OTERYN_CHOSEN_EXPLORE_ENTRY:native-layer-approach;first-cycle-only"
            )
        })
}

pub(super) fn initial(callback: &Callback, storage: &Storage) -> i64 {
    if let Some(initial) = super::character_requirements::entry_initial(callback, storage) {
        return initial;
    }
    // These native observations share the authored route's zero-based progress.
    if matches!(
        (callback.key.as_str(), storage.track.as_str()),
        (VAULT_EXIT, RETURN_TRACK) | (VAULT_LEVER, LEVER_TRACK)
    ) {
        return 0;
    }
    let chosen_entry = callback
        .quest
        .strip_prefix(crate::quest::const_profile::QUEST_PREFIX)
        .is_some_and(|quest| {
            storage.track == format!("{CHOSEN}{quest}/{FIRST_STAGE}")
                && callback.selector.native.is_some()
                && callback.requires_world_admission
                && callback.actor_kind == ActorKind::Player
                && !callback.reversible
                && storage.minimum <= 0
                && storage.maximum >= 0
                && storage.at_least
                && storage.set == 1
                && !storage.preserve
                && !storage.increment
                && callback.sources.iter().any(|source| {
                    source == "OTERYN_CHOSEN_ADMISSION:recipe.requirements;initial-entry-only"
                })
        });
    if (chosen_entry && callback.key != super::witness::PITS)
        || (admitted(callback) && !storage.track.is_empty())
    {
        0
    } else {
        -1
    }
}

#[cfg(test)]
#[path = "imported_explore_tests.rs"]
mod tests;
