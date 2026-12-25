//! Renewable physical producers retain the ordinary command receipt and mint owners.
use super::{ActorKind, Callback, CallbackEffects, Trigger};
use crate::quest::{
    QuestTrackChange,
    reward_callbacks::{StateCondition, StateMutation},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardCooldown {
    pub track: String,
    pub empty_message: String,
}

pub(super) fn admitted(callback: &Callback) -> bool {
    let effects = &callback.effects;
    let pie_confiscation =
        callback.trigger == Trigger::StepIn && callback.is_foolish_pie_confiscation();
    effects.item_reward_per_use
        && callback.requires_world_admission
        && (callback.selector.native.is_some()
            || dreamer_tokens(callback)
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
        && (callback.trigger == Trigger::Use || pie_confiscation)
        && !callback.reversible
        && !callback.opening_only
        && callback.native_rule.is_none()
        && callback.offerings.is_empty()
        && (callback.item_on_target.is_none() || pie_confiscation)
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

fn dreamer_tokens(callback: &Callback) -> bool {
    callback.key == "oteryn:quest-callback/dreamers-challenge/tokens"
        && callback.quest == super::super::dreamer_fire_bug::QUEST
        && callback.selector.unique == Some(2272)
        && callback.storage.iter().any(|guard| {
            guard.track == "oteryn:quest-progress/chosen-source/dreamer_s_challenge_quest/s4"
                && guard.minimum == 0
                && guard.maximum == 0
                && guard.preserve
        })
        && callback.effects.item_reward.as_ref().is_some_and(|reward| {
            reward.item == "oteryn:item.tibia.i3547"
                && reward.count == 8
                && reward.contents.is_empty()
                && matches!(reward.additional.as_slice(), [crosses]
                    if crosses.item == "oteryn:item.tibia.i3548" && crosses.count == 12)
        })
}

pub(super) fn admitted_cooldown(callback: &Callback) -> bool {
    let effects = &callback.effects;
    let Some(clock) = &effects.item_reward_cooldown else {
        return false;
    };
    admitted(callback)
        && !callback.completes
        && callback.teleport.is_some()
        && callback.lever.is_none()
        && callback.passages.is_empty()
        && callback.storage.is_empty()
        && callback.state_ops.is_empty()
        && matches!(callback.state_operations.as_slice(), [operation]
            if operation.track == clock.track
                && matches!(operation.from, StateCondition::ElapsedAtLeast { seconds: 1.. })
                && operation.effect == StateMutation::SetNow)
        && !clock.empty_message.trim().is_empty()
        && clock.empty_message.len() <= 255
        && !clock.empty_message.chars().any(char::is_control)
        && *effects
            == CallbackEffects {
                item_reward: effects.item_reward.clone(),
                item_reward_per_use: true,
                item_reward_cooldown: Some(clock.clone()),
                teleport_effect: effects.teleport_effect,
                scripted_teleport: effects.scripted_teleport,
                ..Default::default()
            }
            .into()
}

impl Callback {
    /// A preserved clock records successful transfer without granting value.
    pub fn world_reward_due(&self, changes: &[QuestTrackChange]) -> bool {
        self.effects
            .item_reward_cooldown
            .as_ref()
            .is_none_or(|clock| {
                changes
                    .iter()
                    .any(|change| change.track == clock.track && change.before != change.after)
            })
    }
}
