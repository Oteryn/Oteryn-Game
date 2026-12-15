//! Weighted, possibly empty outcomes for fenced USE with a consumable carried source.
use super::{ActorKind, Callback, Trigger};
use crate::quest::reward_callbacks::{ItemReward, valid_item_reward};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardDraw {
    pub outcomes: Vec<RewardOutcome>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardOutcome {
    pub weight: u32,
    pub reward: Option<ItemReward>,
    pub message: String,
}

impl RewardDraw {
    pub fn total_weight(&self) -> i64 {
        self.outcomes
            .iter()
            .map(|entry| i64::from(entry.weight))
            .sum()
    }

    pub fn outcome(&self, ticket: i32) -> Option<&RewardOutcome> {
        let mut ticket = u32::try_from(ticket).ok()?;
        for entry in &self.outcomes {
            let Some(remaining) = ticket.checked_sub(entry.weight) else {
                return Some(entry);
            };
            ticket = remaining;
        }
        None
    }
}

pub(super) fn valid(callback: &Callback) -> bool {
    let Some(draw) = &callback.effects.reward_draw else {
        return true;
    };
    let mut effects = callback.effects.clone();
    effects.reward_draw = None;
    callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && (callback.selector.native.is_some()
            || (callback.selector.appearance.is_some_and(|id| id != 0)
                && (callback.selector.position.is_some()
                    || (callback.selector.action.is_none() && callback.selector.unique.is_none()))))
        && !callback.reversible
        && !callback.opening_only
        && !callback.completes
        && !callback.reward_bundle
        && callback.achievements.is_empty()
        && callback.lever.is_none()
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.remote_teleport.is_none()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.native_rule.is_none()
        && callback.item_reward.is_none()
        && callback.offerings.is_empty()
        && effects.is_empty()
        && callback.operation_count() == 0
        && !callback.storage.is_empty()
        && callback
            .storage
            .iter()
            .all(|state| state.preserve && !state.read_only && state.add.is_none())
        && callback.item_on_target.as_ref().is_some_and(|item| {
            item.selected_instance
                && !item.reusable
                && !item.on_step
                && !item.target_remove
                && item.replacement.is_none()
                && item.target_replacement.is_none()
                && item.ingredients.is_empty()
        })
        && (2..=8).contains(&draw.outcomes.len())
        && draw.total_weight() <= i64::from(i32::MAX)
        && draw.outcomes.iter().any(|entry| entry.reward.is_some())
        && draw.outcomes.iter().all(|entry| {
            entry.weight > 0
                && !entry.message.is_empty()
                && entry.message.len() <= 256
                && entry
                    .reward
                    .as_ref()
                    .is_none_or(|reward| !reward.premium && valid_item_reward(reward))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_black_reward_draw_keeps_both_donor_roll_boundaries() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/liquid-black-seashell")
            .ok_or("missing active seashell callback")?;
        let draw = callback
            .effects
            .reward_draw
            .as_ref()
            .ok_or("missing draw")?;
        let mut weights = [0; 4];
        for ticket in 0..101 * 1001 {
            let index = match draw
                .outcome(ticket)
                .ok_or("unmapped ticket")?
                .reward
                .as_ref()
                .map(|reward| reward.item.as_str())
            {
                None => 0,
                Some("oteryn:item.tibia.i14173") => 1,
                Some("oteryn:item.tibia.i14174") => 2,
                Some("oteryn:item.tibia.i14175") => 3,
                _ => return Err("unauthored seashell outcome".into()),
            };
            weights[index] += 1;
        }
        assert_eq!(weights, [85 * 1001, 16 * 333, 16 * 334, 16 * 334]);
        assert!(draw.outcome(-1).is_none());
        assert!(draw.outcome(101 * 1001).is_none());

        let mut malformed = callback.clone();
        malformed
            .item_on_target
            .as_mut()
            .ok_or("missing key")?
            .selected_instance = false;
        assert!(!valid(&malformed));
        malformed = callback.clone();
        malformed
            .item_on_target
            .as_mut()
            .ok_or("missing key")?
            .reusable = true;
        assert!(!valid(&malformed));
        let state = crate::quest::loader::load_embedded_quest_state("seashell-test")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = state.catalogue();
        assert!(catalogue.transition(&callback.key).is_some());
        let predecessors = catalogue
            .predecessors
            .get(&callback.quest)
            .ok_or("older Liquid Black save")?;
        assert!(
            predecessors
                .iter()
                .any(|pin| Some(pin.hash) != catalogue.definition_hash(&callback.quest))
        );
        for (key, stage, next) in [
            ("authored-liquid-black-coordinates", 1, 2),
            ("liquid-black-spectulus-chair", 2, 3),
            ("liquid-black-shortcut", 4, 5),
            ("liquid-black-shortcut-east", 4, 5),
        ] {
            let transition = catalogue
                .transition(&format!("oteryn:quest-callback/{key}"))
                .ok_or(key)?;
            let tracks = std::collections::BTreeMap::from([(
                crate::quest::liquid_black::VISITOR.into(),
                stage,
            )]);
            let changes = catalogue
                .evaluate(transition, &tracks, 0)
                .map_err(|e| format!("{e:?}"))?;
            assert_eq!(changes[0].after, next);
        }
        Ok(())
    }
}
