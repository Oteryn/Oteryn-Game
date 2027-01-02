//! Callback rows with a form that the validator keeps closed otherwise: the `callback_permit` rows
//! of `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::{ActorKind, Callback, Trigger};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// A carried tool that the player keeps and plays, reads or shakes anywhere in
    /// `direct_use_area`, without an object to use it on.
    AreaTool,
    /// One item for the player who steps on the tile, together with the stored value that ends
    /// the row for this player.
    StepReward,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallbackPermit {
    #[serde(deserialize_with = "leaked")]
    pub callback: Key,
    pub form: Form,
    pub sources: Vec<String>,
}

impl CallbackPermit {
    pub(super) fn check(&self) -> Result<(), String> {
        (!self.sources.is_empty())
            .then_some(())
            .ok_or_else(|| format!("invalid callback permit {}", self.callback))
    }
}

fn permitted(callback: &str, form: Form) -> bool {
    mechanic_tables::get()
        .callback_permits
        .iter()
        .any(|row| row.callback == callback && row.form == form)
}

pub(super) fn area_tool(callback: &Callback) -> bool {
    permitted(&callback.key, Form::AreaTool) && plays_in_area(callback)
}

pub(super) fn step_reward(callback: &Callback) -> bool {
    permitted(&callback.key, Form::StepReward) && pays_one_step(callback)
}

/// The rest of the area and its anchor object is checked with every other area.
fn plays_in_area(callback: &Callback) -> bool {
    let effects = &callback.effects;
    callback.item_on_target.as_ref().is_some_and(|tool| {
        tool.selected_instance
            && tool.reusable
            && tool.count == 1
            && tool.replacement.is_none()
            && tool.target_replacement.is_none()
            && !tool.target_remove
            && tool.ingredients.is_empty()
    }) && callback.has_state()
        && callback.lever.is_none()
        && !callback.reversible
        && !callback.opening_only
        && callback.teleport.is_none()
        && callback.passages.is_empty()
        && callback.offerings.is_empty()
        && callback.item_reward().is_none()
        && effects.place_item.is_none()
        && effects.transform.is_none()
        && effects.encounter.is_none()
}

fn pays_one_step(callback: &Callback) -> bool {
    let effects = &callback.effects;
    callback.trigger == Trigger::StepIn
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback.selector.position.is_some()
        && callback.selector.ordinal == Some(0)
        && callback.item_on_target.is_none()
        && callback.teleport.is_none()
        && callback.offerings.is_empty()
        && !effects.item_reward_per_use
        && effects.item_reward_cycle.is_none()
        && callback
            .storage
            .iter()
            .any(|guard| !guard.preserve && !(guard.minimum..=guard.maximum).contains(&guard.set))
        && effects.item_reward.as_ref().is_some_and(|reward| {
            reward.contents.is_empty()
                && reward.additional.is_empty()
                && reward.backpack_outputs.is_empty()
        })
}

#[cfg(test)]
#[path = "callback_permits_tests.rs"]
mod tests;
