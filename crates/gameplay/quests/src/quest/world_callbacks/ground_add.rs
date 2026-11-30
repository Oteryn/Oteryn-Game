//! Ground AddItem callbacks whose player is selected independently of the mover.
use super::Position;
use serde::Deserialize;
use std::sync::OnceLock;

pub const TRANSITION_PREFIX: &str = "oteryn:quest-transition/ground-add/";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub track: String,
    pub value: i64,
    pub at_most: Option<i64>,
}

impl Progress {
    pub fn successor(&self, current: i64) -> i64 {
        if self.at_most.is_none_or(|maximum| current <= maximum) {
            self.value
        } else {
            current
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundAdd {
    pub key: String,
    pub quest: String,
    pub anchor: Position,
    pub ordinal: u8,
    pub appearance: u16,
    /// The complete arriving stack is consumed, including a split from a larger stack.
    pub item: String,
    /// Only the top creature on this tile can receive the journal and teleport.
    pub recipient: Position,
    pub destination: Position,
    pub progress: Vec<Progress>,
    pub burn_effect: u16,
    pub mismatch_effect: u16,
    pub arrival_effect: u16,
}

pub fn rules() -> Result<&'static [GroundAdd], &'static serde_json::Error> {
    static RULES: OnceLock<Result<Vec<GroundAdd>, serde_json::Error>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../../../content/quests/world-callbacks/ancient-tomb-basins.json"
            ))
        })
        .as_deref()
}

pub fn at(position: Position) -> Option<&'static GroundAdd> {
    rules().ok()?.iter().find(|rule| rule.anchor == position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancient_tomb_ground_add_companion_wall_uses_existing_scene_evacuation()
    -> Result<(), Box<dyn std::error::Error>> {
        let callbacks = super::super::load()?;
        let walls: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.key.contains("/ancient-tombs-morguthis-wall-"))
            .collect();
        assert_eq!(walls.len(), 2);
        assert_ne!(walls[0].selector.native, walls[1].selector.native);
        assert_eq!(walls[0].effects.scene, walls[1].effects.scene);
        for wall in walls {
            let scene = wall.effects.scene.as_ref().ok_or("Morguthis wall scene")?;
            assert!(wall.reversible);
            assert!(wall.selector.native.is_some());
            assert!(scene.toggle_by_presence);
            assert!(scene.relocate_items_close);
            assert_eq!(scene.open[0].remove, scene.close[0].create);
            assert_eq!(scene.close[0].position, scene.evacuate_close[0].from);
            assert!(scene.evacuate_close[0].all);
        }
        Ok(())
    }

    #[test]
    fn ancient_tomb_ground_add_rules_use_distinct_retained_anchors_and_real_tracks()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let rules = rules()?;
        assert_eq!(rules.len(), 8);
        for rule in rules {
            assert_eq!(at(rule.anchor).map(|matched| &matched.key), Some(&rule.key));
            assert_eq!(rule.anchor.floor, rule.recipient.floor);
            assert_eq!(
                rule.anchor.x.abs_diff(rule.recipient.x) + rule.anchor.y.abs_diff(rule.recipient.y),
                1
            );
            assert_ne!(rule.recipient, rule.destination);
            assert!(rule.key.starts_with(TRANSITION_PREFIX));
            for progress in &rule.progress {
                let track = catalogue
                    .catalogue()
                    .track(&progress.track)
                    .ok_or("missing basin track")?;
                assert_eq!(track.quest, rule.quest);
                assert_eq!(progress.successor(track.initial), progress.value);
                if let Some(maximum) = progress.at_most {
                    assert_eq!(progress.successor(maximum + 2), maximum + 2);
                }
            }
        }
        Ok(())
    }
}
