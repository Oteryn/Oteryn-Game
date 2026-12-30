//! Exact bindings for the Bewitched world occurrence.
use crate::quest::rule_bindings::WORLD;
pub const QUEST: &str = WORLD.bewitched_quest;
pub const FAVOUR: &str = WORLD.bewitched_favour;
pub const FIREWOOD: &str = WORLD.bewitched_firewood;
pub const LEGACY_DAILY: &str = WORLD.bewitched_legacy_daily;
pub const SOURCE: &str = WORLD.bewitched_source;

pub(super) const SPIDER_FANGS: &str = WORLD.bewitched_spider_fangs;
pub(super) const DRY_WOOD: &str = WORLD.bewitched_dry_wood;

pub(super) fn ingredient_track(key: &str) -> bool {
    matches!(key, SPIDER_FANGS | DRY_WOOD)
}

pub(super) fn ingredient_stage(stage: &super::authored_bindings::Stage) -> bool {
    matches!(&stage.trigger, super::authored_bindings::Trigger::Collect { collection }
        if [WORLD.fangs_collection,WORLD.wood_collection].contains(&collection.key.as_str()))
}

pub fn contribution(key: &str) -> bool {
    key.starts_with(WORLD.offer_prefix)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Milestone {
    track: String,
    minimum: i64,
    achievement: String,
}

static MILESTONES: std::sync::LazyLock<Result<Vec<Milestone>, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/native-facts/bewitched-milestones.json"
        ))
    });

pub fn milestones(changes: &[super::QuestTrackChange]) -> impl Iterator<Item = &'static str> + '_ {
    MILESTONES
        .iter()
        .flatten()
        .filter(move |row| {
            changes.iter().any(|change| {
                change.track == row.track
                    && change.before < row.minimum
                    && change.after >= row.minimum
            })
        })
        .map(|row| row.achievement.as_str())
}

pub(super) fn retain_predecessor(catalogue: &mut super::QuestStateCatalogue) -> Result<(), String> {
    if catalogue.track(FAVOUR).is_none() {
        return Ok(());
    }
    for row in MILESTONES.as_ref().map_err(|e| e.to_string())? {
        if catalogue.track(&row.track).is_none_or(|track| {
            track.quest != QUEST || row.minimum <= track.initial || row.minimum > track.max
        }) || !row.achievement.starts_with("oteryn:achievement/")
        {
            return Err(format!(
                "invalid contribution milestone {}",
                row.achievement
            ));
        }
    }
    let track_is_new = |track: &str| track.starts_with(WORLD.track_prefix);
    let prior = super::QuestStateCatalogue::new(
        catalogue.content_revision(),
        catalogue
            .tracks
            .values()
            .filter(|track| track.quest == QUEST && !track_is_new(&track.key))
            .cloned()
            .collect(),
        catalogue
            .transitions
            .values()
            .filter(|transition| {
                transition.quest == QUEST
                    && !transition
                        .effects
                        .iter()
                        .any(|effect| track_is_new(&effect.track))
            })
            .cloned()
            .collect(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let hash = prior
        .definition_hash(QUEST)
        .ok_or("Bewitched predecessor")?;
    catalogue
        .predecessors
        .entry(QUEST.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: Default::default(),
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bewitched_catalogue_admits_cauldron_and_minzy_exchanges() -> Result<(), String> {
        use crate::quest::{loader, reward_callbacks, world_callbacks};
        let state = loader::load_embedded_quest_state("bewitched-test")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        let callbacks = world_callbacks::load_for(catalogue)?;
        let count = callbacks
            .iter()
            .filter(|callback| contribution(&callback.key))
            .filter(|callback| catalogue.transition(&callback.key).is_some())
            .count();
        assert!(count > 1);
        let rewards = reward_callbacks::offered_for(catalogue)?;
        assert!(rewards.iter().any(|reward| reward.quest == QUEST
            && reward.npc == "oteryn:npc.minzy"
            && reward.keywords.iter().any(|word| word == "mana potion")));
        assert!(catalogue.predecessors.contains_key(QUEST));
        Ok(())
    }
}
