use crate::quest::world_callbacks::CorpseTransform;
use serde::{Deserialize, Serialize};

/// A source corpse appearance is insufficient without its immutable minted species.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CorpseTarget {
    pub appearance: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_age_ms: Option<u32>,
    pub maximum_age_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<CorpseTransform>,
    /// Advance the exact body through its existing Item decay schedule. The tool is retained.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub advance_decay: bool,
}

impl CorpseTarget {
    pub(super) fn valid(&self, callback: &super::RewardCallback) -> bool {
        self.appearance > 0
            && (1..=3_600_000).contains(&self.maximum_age_ms)
            && self
                .minimum_age_ms
                .is_none_or(|min| min > 0 && min < self.maximum_age_ms)
            && callback.creature_target.is_some()
            && callback.carried_item.is_some()
            && !callback.capture_creature
            && self.transform.as_ref().is_none_or(|transform| {
                transform.valid(self.appearance)
                    && !callback.fresh_corpse
                    && callback.give.is_none()
                    && callback.weighted_rewards.is_empty()
                    && callback.take.is_empty()
                    && callback.storage.iter().any(|storage| storage.preserve)
                    && callback.carried_item.as_ref().is_some_and(|tool| {
                        callback
                            .present
                            .iter()
                            .any(|input| input.item == *tool && input.count == 1)
                    })
            })
            && (!self.advance_decay
                || (!callback.fresh_corpse
                    && callback.take.is_empty()
                    && callback.give.is_none()
                    && callback.carried_item.as_ref().is_some_and(|tool| {
                        callback
                            .present
                            .iter()
                            .any(|input| input.item == *tool && input.count == 1)
                    })))
    }
}
