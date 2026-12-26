//! Completion prerequisites are bound to the callback occurrence, not account flags.
pub(super) fn valid(callback: &super::Callback) -> bool {
    let keys = &callback.required_completed_quests;
    keys.is_empty()
        || (keys.len() <= 16
            && callback.actor_kind == super::ActorKind::Player
            && callback.requires_world_admission
            && callback.has_personal_state()
            && !callback.reversible
            && !callback.opening_only
            && callback.native_rule.is_none()
            && keys.windows(2).all(|pair| pair[0] < pair[1])
            && keys.iter().all(|key| {
                key != &callback.quest
                    && key.starts_with(crate::quest::const_profile::QUEST_PREFIX)
                    && super::super::valid_quest_key(key)
            }))
}

#[cfg(test)]
#[path = "completed_quests_tests.rs"]
mod tests;
