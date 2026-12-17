//! Exact bindings for the Bewitched world occurrence.
pub const QUEST: &str = "oteryn:quest.authored.bewitched";
pub const FAVOUR: &str = "oteryn:quest-progress/bewitched/favour";
pub const FIREWOOD: &str = "oteryn:item.tibia.i11982";
pub const LEGACY_DAILY: &str = "oteryn:quest-callback/qready1-bewitched-contribution";
pub const SOURCE: &str = "https://www.tibiawiki.com.br/index.php?curid=3285&oldid=437123";

pub(super) const SPIDER_FANGS: &str = "oteryn:quest-progress/authored/bewitched/s2";
pub(super) const DRY_WOOD: &str = "oteryn:quest-progress/authored/bewitched/s3";

pub(super) fn ingredient_track(key: &str) -> bool {
    matches!(key, SPIDER_FANGS | DRY_WOOD)
}

pub(super) fn ingredient_stage(stage: &super::authored_bindings::Stage) -> bool {
    matches!(&stage.trigger, super::authored_bindings::Trigger::Collect { collection }
        if matches!(collection.key.as_str(),
            "oteryn:quest-collection/bewitched/spider-fangs"
                | "oteryn:quest-collection/bewitched/dry-wood"))
}

pub fn contribution(key: &str) -> bool {
    key.starts_with("oteryn:quest-callback/bewitched/offer-")
}

pub(super) fn retain_predecessor(catalogue: &mut super::QuestStateCatalogue) -> Result<(), String> {
    if catalogue.track(FAVOUR).is_none() {
        return Ok(());
    }
    let track_is_new = |track: &str| track.starts_with("oteryn:quest-progress/bewitched/");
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
