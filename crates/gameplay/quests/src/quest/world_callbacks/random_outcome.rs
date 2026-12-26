use super::{ActorKind, Callback, Trigger};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RandomOutcome {
    pub peer: String,
    pub percent: u8,
    pub base_appearance: u16,
}

impl RandomOutcome {
    pub fn wins(&self, roll: u8) -> bool {
        (1..=self.percent).contains(&roll)
    }
}

pub(super) fn valid_pair(callback: &Callback, callbacks: &[Callback]) -> bool {
    callback
        .effects
        .random_outcome
        .as_ref()
        .is_none_or(|outcome| {
            callback.actor_kind == ActorKind::Player
                && callback.trigger == Trigger::Use
                && callback.requires_world_admission
                && ((callback.selector.position.is_some()
                    && callback.selector.ordinal.is_some()
                    && callback.selector.appearance.is_some()
                    && callback.selector.native.is_none()
                    && callback.effects.transform.is_some())
                    || (matches!(
                        callback.key.as_str(),
                        "oteryn:quest-callback/thieves-guild-sarina-lock-pick-break"
                            | "oteryn:quest-callback/thieves-guild-sarina-vase"
                    ) && super::witness::CONTACTS
                        .get(&callback.key)
                        .is_some_and(|row| callback.quest == row.quest)
                        && callback
                            .selector
                            .native
                            .as_ref()
                            .is_some_and(|source| source.appearance == outcome.base_appearance)
                        && callback.effects.transform.is_none()))
                && callback.selector.unique.is_none()
                && callback.selector.action.is_none()
                && (1..100).contains(&outcome.percent)
                && outcome.base_appearance != 0
                && callback.item_on_target.as_ref().is_some_and(|tool| {
                    tool.selected_instance
                        && tool.count == 1
                        && tool.replacement.is_none()
                        && !tool.target_remove
                        && tool.target_replacement.is_none()
                })
                && callbacks.iter().any(|peer| paired(callback, peer))
        })
}

pub(super) fn paired(first: &Callback, second: &Callback) -> bool {
    let (Some(a), Some(b)) = (
        &first.effects.random_outcome,
        &second.effects.random_outcome,
    ) else {
        return false;
    };
    first.key != second.key
        && a.peer == second.key
        && b.peer == first.key
        && u16::from(a.percent) + u16::from(b.percent) == 100
        && a.base_appearance == b.base_appearance
        && first.quest == second.quest
        && first.selector == second.selector
        && first
            .item_on_target
            .as_ref()
            .zip(second.item_on_target.as_ref())
            .is_some_and(|(first, second)| {
                first.item == second.item && first.alternatives == second.alternatives
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_outcome_registry_binds_three_stages_with_mutually_exclusive_effects()
    -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("tinder-box-test")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::super::load_for(loaded.catalogue())?;
        let stages: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/tinder-box/ice-")
            })
            .collect();
        assert_eq!(stages.len(), 12);
        for callback in stages {
            let outcome = callback
                .effects
                .random_outcome
                .as_ref()
                .ok_or("random outcome")?;
            let peer = callbacks
                .iter()
                .find(|row| row.key == outcome.peer)
                .ok_or("peer")?;
            assert!(paired(callback, peer));
            assert!(valid_pair(callback, &callbacks));
            assert!(!valid_pair(callback, &[]));
            let season = callback.effects.annual_window.ok_or("annual window")?;
            assert!(!season.admits([3, 31]));
            assert!(season.admits([4, 1]));
            assert!(season.admits([5, 1]));
            assert!(!season.admits([5, 2]));
            let tool = callback.item_on_target.as_ref().ok_or("selected tool")?;
            assert_eq!(tool.reusable, callback.effects.reset_after_ms.is_none());
            if callback.effects.mount_reward.is_some() {
                assert_eq!(callback.selector.appearance, Some(20360));
                assert_eq!(callback.effects.transform, Some(20361));
                assert_eq!(callback.effects.reset_after_ms, Some(600_000));
            }
        }
        Ok(())
    }

    #[test]
    fn weighted_callback_roll_uses_inclusive_percentage() {
        let outcome = RandomOutcome {
            peer: String::new(),
            percent: 90,
            base_appearance: 20358,
        };
        assert_eq!((1..=100).filter(|roll| outcome.wins(*roll)).count(), 90);
        assert!(!outcome.wins(0));
        assert!(!outcome.wins(91));
    }
}
