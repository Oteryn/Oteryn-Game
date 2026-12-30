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
    /// Advance the exact body through its existing Item decay schedule. The tool may be exchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub advance_decay: bool,
    /// Half-open interval of a single draw shared by all tools and players on this body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percentile: Option<[u8; 2]>,
}

impl CorpseTarget {
    /// A server-minted body determines its result before command selection. Rechecking
    /// it under the custody lock prevents a different branch on retry or contention.
    pub fn accepts_body(&self, body: [u8; 16]) -> bool {
        use sha2::{Digest, Sha256};
        self.percentile.is_none_or(|[low, high]| {
            let hash = Sha256::digest(body);
            let roll = u32::from_le_bytes([hash[0], hash[1], hash[2], hash[3]]) % 100;
            (u32::from(low)..u32::from(high)).contains(&roll)
        })
    }

    pub(super) fn valid(&self, callback: &super::RewardCallback) -> bool {
        self.percentile
            .is_none_or(|[low, high]| self.advance_decay && low < high && high <= 100)
            && self.appearance > 0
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
                    && self.transform.is_none()
                    && callback.carried_item.as_ref().is_some_and(|tool| {
                        match callback.take.as_slice() {
                            [] => {
                                callback.give.is_none()
                                    && callback
                                        .present
                                        .iter()
                                        .any(|input| input.item == *tool && input.count == 1)
                            }
                            [input] => {
                                input.item == *tool
                                    && input.count == 1
                                    && input.fluid_subtype.is_none()
                                    && callback.present.is_empty()
                                    && callback.give.is_some()
                                    && callback.per_occurrence_mint
                            }
                            _ => false,
                        }
                    })))
    }
}

#[cfg(test)]
mod tests {
    use super::CorpseTarget;

    #[test]
    fn a_body_selects_one_stable_branch_and_only_the_final_catch_exchanges_the_tool()
    -> Result<(), String> {
        let callbacks = crate::quest::reward_callbacks::embedded_callbacks()?;
        let branch = |stage| {
            let key = format!("oteryn:quest-reward/chosen/repenters/fire/catch-{stage}");
            callbacks.iter().find(|row| row.key == key).ok_or(key)
        };
        let target = |stage| -> Result<&CorpseTarget, String> {
            branch(stage)?
                .corpse_target
                .as_ref()
                .ok_or_else(|| "corpse".to_owned())
        };
        let miss = target(0)?;
        let first = target(1)?;
        assert_eq!(miss.percentile, Some([30, 100]));
        for stage in 1..=5 {
            let catch = target(stage)?;
            let row = branch(stage)?;
            assert_eq!(catch.percentile, Some([0, 30]));
            assert_eq!(catch.maximum_age_ms, 10_000);
            assert_eq!(row.take.is_empty(), stage < 5);
            for id in 1_u128..=256 {
                let body = id.to_be_bytes();
                assert_ne!(catch.accepts_body(body), miss.accepts_body(body));
                assert_eq!(catch.accepts_body(body), first.accepts_body(body));
            }
            let mut invalid = catch.clone();
            invalid.percentile = Some([30, 30]);
            assert!(!invalid.valid(row));
            invalid.percentile = Some([30, 101]);
            assert!(!invalid.valid(row));
        }
        Ok(())
    }
}
