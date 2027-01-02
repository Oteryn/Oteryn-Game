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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cries: Option<Cries>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lure: Option<Lure>,
}

/// What the room's owner shouts when the callback commits. One line is drawn.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Cries {
    pub at: Position,
    pub lines: Vec<String>,
    /// The sound of the blow, heard at the used object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blow: Option<String>,
}

/// What the room calls to the players around it while no player stands in it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lure {
    pub at: Position,
    pub lines: Vec<String>,
    pub every_ms: u32,
}

const MAX_CRIES: usize = 16;
const MAX_CRY_BYTES: usize = 255;

fn spoken(line: &str) -> bool {
    !line.trim().is_empty() && line.len() <= MAX_CRY_BYTES && !line.chars().any(char::is_control)
}

fn spoken_lines(lines: &[String]) -> bool {
    (1..=MAX_CRIES).contains(&lines.len()) && lines.iter().all(|line| spoken(line))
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
            && self.cries.as_ref().is_none_or(|cries| {
                self.contains(cries.at)
                    && spoken_lines(&cries.lines)
                    && cries
                        .blow
                        .as_ref()
                        .is_none_or(|blow| !self.entrance && spoken(blow))
            })
            && self.lure.as_ref().is_none_or(|lure| {
                self.entrance
                    && self.contains(lure.at)
                    && spoken_lines(&lure.lines)
                    && (1_000..=3_600_000).contains(&lure.every_ms)
            })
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

    /// Crystal data-global/scripts/quests/demon_oak/actions_demon_oak.lua:122-125,
    /// movements_entrance.lua:37 and globalevents_demon_oak_voices.lua:17-33.
    #[test]
    fn a_room_may_shout_at_a_blow_and_call_from_its_entrance() -> Result<(), String> {
        let rows = super::super::parse(include_str!(
            "../../../../../../content/quests/world-callbacks/demon-oak.json"
        ))?;
        let find = |entrance: bool| {
            rows.iter()
                .filter_map(|row| Some((row, row.effects.wave.clone()?)))
                .find(|(_, wave)| wave.entrance == entrance && wave.chance_percent.is_none())
                .ok_or("wave row")
        };
        let at = Position {
            x: 32716,
            y: 32349,
            floor: -7,
        };
        let cries = |blow: Option<&str>| Cries {
            at,
            lines: vec!["CURSE YOU!".into()],
            blow: blow.map(Into::into),
        };
        let lure = Lure {
            at,
            lines: vec!["I'm trapped, come here and free me fast!!".into()],
            every_ms: 15_000,
        };
        let (cut, mut wave) = find(false)?;
        wave.cries = Some(cries(Some("-krrrrak-")));
        assert!(wave.valid(cut));
        wave.lure = Some(lure.clone());
        assert!(!wave.valid(cut), "only the entrance calls");
        let (enter, mut wave) = find(true)?;
        wave.cries = Some(cries(None));
        wave.lure = Some(lure.clone());
        assert!(wave.valid(enter));
        wave.cries = Some(cries(Some("-krrrrak-")));
        assert!(!wave.valid(enter), "an entrance strikes nothing");
        wave.cries = None;
        wave.lure = Some(Lure {
            every_ms: 0,
            ..lure.clone()
        });
        assert!(!wave.valid(enter));
        wave.lure = Some(Lure {
            lines: Vec::new(),
            ..lure
        });
        assert!(!wave.valid(enter));
        Ok(())
    }
}
