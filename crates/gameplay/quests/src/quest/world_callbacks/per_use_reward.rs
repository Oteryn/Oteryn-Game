//! Renewable physical producers retain the ordinary command receipt and mint owners.
use super::{ActorKind, Callback, Trigger};

pub(super) fn admitted(callback: &Callback) -> bool {
    let effects = &callback.effects;
    effects.item_reward_per_use
        && callback.requires_world_admission
        && (callback.selector.native.is_some()
            || (callback.key == "oteryn:quest-callback/great-dragon-hunt-hoard"
                && callback.quest == "oteryn:quest.adventurers_guild"
                && callback.selector.action == Some(50808)
                && callback.selector.unique.is_none())
            || (!callback.reversible
                && callback.selector.position.is_some()
                && matches!(
                    callback.key.as_str(),
                    super::super::nimmersatt::CLAIM | super::super::nimmersatt::SNOW
                )))
        && callback.actor_kind == ActorKind::Player
        && callback.trigger == Trigger::Use
        && !callback.reversible
        && !callback.opening_only
        && callback.native_rule.is_none()
        && callback.offerings.is_empty()
        && callback.item_on_target.is_none()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && effects.item_reward.is_some()
        && effects.item_reward_cycle.is_none()
        && effects.quest_completion.is_none()
        && !effects.completes_quest
        && effects.mount_reward.is_none()
        && effects.outfit_reward.is_none()
        && effects.encounter.is_none()
}
