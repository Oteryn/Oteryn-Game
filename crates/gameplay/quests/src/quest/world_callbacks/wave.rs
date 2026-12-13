//! Authored room waves share the fenced callback's existing storage transitions.
use super::*;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Wave {
    pub minimum: Position,
    pub maximum: Position,
    #[serde(default, skip_serializing_if = "is_false")]
    pub entrance: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<Position>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monsters: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earth_damage: Option<[u16; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_effect: Option<u16>,
}

impl Wave {
    pub fn contains(&self, at: Position) -> bool {
        at.floor == self.minimum.floor
            && (self.minimum.x..=self.maximum.x).contains(&at.x)
            && (self.minimum.y..=self.maximum.y).contains(&at.y)
    }

    pub(super) fn valid(&self, callback: &Callback) -> bool {
        callback.requires_world_admission
            && callback.actor_kind == ActorKind::Player
            && callback.has_state_writes()
            && !callback.reversible
            && !callback.opening_only
            && callback.lever.is_none()
            && callback.passages.is_empty()
            && callback.effects.encounter.is_none()
            && callback.effects.scene.is_none()
            && (!self.entrance || self.earth_damage.is_none())
            && match callback.trigger {
                Trigger::StepIn => {
                    self.entrance && callback.teleport.is_some_and(|at| self.contains(at))
                }
                Trigger::Use => {
                    !self.entrance
                        && callback.selector.appearance.is_some()
                        && callback
                            .item_on_target
                            .as_ref()
                            .is_some_and(|tool| tool.reusable && tool.selected_instance)
                        && callback.teleport.is_none_or(|at| !self.contains(at))
                        && (callback.teleport.is_none()
                            || (self.monsters.is_empty() && self.earth_damage.is_none()))
                }
                _ => false,
            }
            && (-15..=0).contains(&self.minimum.floor)
            && self.minimum.floor == self.maximum.floor
            && self
                .maximum
                .x
                .checked_sub(self.minimum.x)
                .is_some_and(|width| width < 64)
            && self
                .maximum
                .y
                .checked_sub(self.minimum.y)
                .is_some_and(|height| height < 64)
            && self.positions.len() <= 16
            && self.monsters.len() <= 8
            && self.positions.len() >= self.monsters.len()
            && self.positions.iter().all(|at| self.contains(*at))
            && self.positions.iter().collect::<BTreeSet<_>>().len() == self.positions.len()
            && self.monsters.iter().all(|key| {
                key.starts_with("oteryn:creature.")
                    && key.len() > "oteryn:creature.".len()
                    && super::super::valid_quest_key(key)
            })
            && self
                .chance_percent
                .is_none_or(|chance| (1..100).contains(&chance) && !self.monsters.is_empty())
            && self
                .earth_damage
                .is_none_or(|[min, max]| min > 0 && min <= max)
            && self
                .hit_effect
                .is_none_or(|effect| effect > 0 && self.earth_damage.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demon_oak_wave_callbacks_bind_tool_and_share_one_reward_choice() -> Result<(), String> {
        let rows = super::super::parse(include_str!(
            "../../../../../../content/quests/world-callbacks/demon-oak.json"
        ))?;
        super::super::validate_registry(&rows)?;
        let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for row in &rows {
            assert!(
                catalogue.catalogue().transition(&row.key).is_some(),
                "{}",
                row.key
            );
        }
        let cuts: Vec<_> = rows
            .iter()
            .filter(|row| {
                row.effects
                    .wave
                    .as_ref()
                    .is_some_and(|wave| wave.earth_damage.is_some())
            })
            .collect();
        assert_eq!(
            cuts.iter()
                .filter_map(|row| row.selector.appearance)
                .collect::<BTreeSet<_>>()
                .len(),
            4
        );
        let rewards: Vec<_> = rows
            .iter()
            .filter(|row| row.item_reward().is_some())
            .collect();
        assert_eq!(rewards.len(), 4);
        assert!(rewards.iter().all(|row| row.storage == rewards[0].storage));
        let mut invalid = cuts
            .first()
            .ok_or("cut callback")?
            .effects
            .wave
            .clone()
            .ok_or("wave")?;
        invalid.positions.clear();
        assert!(!invalid.valid(cuts[0]));
        Ok(())
    }
}
