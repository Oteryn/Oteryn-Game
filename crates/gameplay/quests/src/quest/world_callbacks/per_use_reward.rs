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
            || effects
                .survey
                .as_ref()
                .is_some_and(|tool| tool.role == super::survey::SurveyRole::Probe)
            || (callback.key == super::witness::HOARD
                && super::witness::DRAGON
                    .get(&callback.key)
                    .is_some_and(|row| {
                        callback.quest == row.quest
                            && callback.selector.action == row.selector.action
                    })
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
        && (callback.item_on_target.is_none()
            || pie_confiscation
            || (effects.remove_until_reset
                && callback.selector.native.is_some()
                && callback.item_on_target.as_ref().is_some_and(|tool| {
                    tool.selected_instance
                        && tool.reusable
                        && tool.count == 1
                        && tool.ingredients.is_empty()
                        && tool.replacement.is_none()
                        && tool.target_replacement.is_none()
                        && !tool.target_remove
                }))
            || (effects.reward_lifetime_ms.is_some()
                && callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|i| i.selected_instance && i.reusable)))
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

pub(super) fn ground_outputs_admitted(callback: &Callback) -> bool {
    let outputs = &callback.effects.ground_outputs;
    callback.opening_only
        && callback.requires_world_admission
        && callback.actor_kind == ActorKind::Player
        && callback.offerings.is_empty()
        && callback.passages.is_empty()
        && *callback.effects
            == (CallbackEffects {
                ground_outputs: outputs.clone(),
                ..Default::default()
            })
        && outputs.len() <= super::MAX_EFFECTS
        && outputs.iter().enumerate().all(|(i, output)| {
            (1..=100).contains(&output.count)
                && (-15..=0).contains(&output.position.floor)
                && crate::quest::valid_quest_key(&output.item)
                && !outputs[..i]
                    .iter()
                    .any(|other| other.position == output.position)
        })
        && super::witness::DREAMER
            .get(super::witness::TOKENS)
            .is_some_and(|row| {
                callback.key == row.key
                    && callback.quest == row.quest
                    && callback.selector == row.selector
                    && callback.storage == row.storage
                    && callback.lever == row.lever
                    && outputs == &row.effects.ground_outputs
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
