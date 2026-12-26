//! Monster StepIn settlement rules. Only the movement owner can capture an occurrence.
use super::{Deserialize, OnceLock, Position, QuestStateCatalogue, QuestTransition};

crate::quest::native_facts::objects::facts!("world-callbacks-escort.json",
    progress_prefix: &'static str => text,
    transition_prefix: &'static str => text,
    movement_suffix: &'static str => text,
    increment: i64 => i64,
);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EscortRule {
    pub creature: String,
    pub action: u16,
    pub appearance: u16,
    pub positions: Vec<Position>,
    pub transition: String,
    pub stage_track: String,
    pub stage: i64,
    pub radius: u8,
    pub effect: u16,
    pub notice: String,
    sources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u8,
    escorts: Vec<EscortRule>,
}

pub fn rules() -> Result<&'static [EscortRule], String> {
    static RULES: OnceLock<Result<Vec<EscortRule>, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let data: Document = serde_json::from_str(include_str!(
                "../../../../../../content/quests/world-callbacks/dangerous-depths-escort.json"
            ))
            .map_err(|err| err.to_string())?;
            if data.schema != 1
                || data.escorts.iter().any(|rule| {
                    rule.action == 0
                        || rule.appearance == 0
                        || rule.effect == 0
                        || rule.positions.is_empty()
                        || rule.positions.len() > 32
                        || rule.sources.is_empty()
                        || rule.notice.is_empty()
                        || !(1..=5).contains(&rule.radius)
                        || !rule.creature.starts_with("oteryn:creature.")
                        || !rule
                            .positions
                            .iter()
                            .all(|p| p.x > 0 && p.y > 0 && (-15..=0).contains(&p.floor))
                })
            {
                return Err("invalid monster escort callback".into());
            }
            Ok(data.escorts)
        })
        .as_deref()
        .map_err(Clone::clone)
}

impl EscortRule {
    pub fn contains(&self, origin: Position, player: Position) -> bool {
        let radius = u16::from(self.radius);
        origin.floor == player.floor
            && origin.x.abs_diff(player.x) <= radius
            && origin.y.abs_diff(player.y) <= radius
    }

    pub fn transition<'a>(
        &self,
        catalogue: &'a QuestStateCatalogue,
    ) -> Option<&'a QuestTransition> {
        let transition = catalogue.transition(&self.transition)?;
        let stage = catalogue.track(&self.stage_track)?;
        (!transition.completes
            && transition.experience.is_none()
            && transition.world_change.is_none()
            && transition.quest == stage.quest
            && (stage.min..=stage.max).contains(&self.stage)
            && transition.effects.len() == 1
            && transition.effects[0].track != self.stage_track
            && transition.effects[0]
                .track
                .strip_prefix(FACTS.progress_prefix)
                .is_some_and(|counter| {
                    self.transition.strip_prefix(FACTS.transition_prefix)
                        .and_then(|key| key.strip_suffix(FACTS.movement_suffix)) == Some(counter)
                })
            && matches!(transition.effects[0].from, super::QuestComparison::Lt(cap) if cap > 0)
            && matches!(transition.effects[0].effect, super::QuestEffectKind::Add(amount) if amount == FACTS.increment))
        .then_some(transition)
    }
}

#[cfg(test)]
#[test]
fn dangerous_depths_escort_rules_bind_start_finish_and_same_floor_radius() -> Result<(), String> {
    let callbacks = super::load()?;
    let rules = rules()?;
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    for creature in [
        "oteryn:creature.gnome_pack_crawler",
        "oteryn:creature.lost_gnome",
    ] {
        assert_eq!(
            rules
                .iter()
                .filter(|rule| rule.creature == creature)
                .count(),
            1
        );
    }
    assert!(callbacks.iter().any(|entry| {
        entry
            .key
            .starts_with("oteryn:quest-callback/dangerous-depths/ordnance-")
    }));
    for rule in rules {
        assert!(
            rule.transition(loaded.catalogue()).is_some(),
            "{}",
            rule.transition
        );
        let origin = rule.positions[0];
        let edge = Position {
            x: origin.x + u16::from(rule.radius),
            ..origin
        };
        assert!(rule.contains(origin, edge));
        assert!(!rule.contains(
            origin,
            Position {
                x: edge.x + 1,
                ..edge
            }
        ));
        assert!(!rule.contains(
            origin,
            Position {
                floor: origin.floor + 1,
                ..edge
            }
        ));
    }
    Ok(())
}
