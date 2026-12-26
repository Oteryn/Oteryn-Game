//! Opticording Sphere's post-battle title dialogue.
//! Retained Fandom page65057 revid1177498 lines576-579, captured structured final_rewards:
//! wiki-source-all373/source-specs-373.json entry195/source_fact_supplements/1/fact125.
//! Earlier fight progression remains owned by the quest producer.
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/planegazer-finale.json",
    pub NPC: str = npc,
    pub QUEST: str = quest,
    pub READY: str = ready,
    pub CLAIMED: str = claimed,
    pub COMPLETE: str = complete,
    GREETING: str = greeting,
    ANSWERS: [str; 6] = answers,
    REPORTED: i64 = reported,
);

/// The seven exact source words. Incorrect input cannot advance; greeting restarts the dialogue.
pub fn respond(topic: u16, message: &str) -> Option<(u16, bool)> {
    let word = message.to_ascii_lowercase();
    if word == GREETING {
        return Some((1, false));
    }
    let expected = ANSWERS.get(usize::from(topic.checked_sub(1)?))?;
    let finished = usize::from(topic) == ANSWERS.len();
    (word == *expected).then_some((if finished { 0 } else { topic + 1 }, finished))
}

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks;
    for key in [READY, CLAIMED] {
        let track = QuestTrack {
            key: key.into(),
            quest: QUEST.into(),
            initial: 0,
            min: 0,
            max: REPORTED,
        };
        if tracks.get(key).is_some_and(|existing| *existing != track) {
            return Err(format!("Planegazer source track {key}"));
        }
        tracks.insert(key.into(), track);
    }
    let mut transitions: Vec<_> = catalogue.transitions.into_values().collect();
    transitions.push(QuestTransition {
        world_change: None,
        key: COMPLETE.into(),
        quest: QUEST.into(),
        effects: vec![
            QuestEffect {
                track: READY.into(),
                from: QuestComparison::Eq(REPORTED),
                effect: QuestEffectKind::Set(REPORTED),
            },
            QuestEffect {
                track: CLAIMED.into(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Set(REPORTED),
            },
        ],
        completes: true,
        experience: None,
    });
    QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions,
    )
    .map_err(|error| format!("{error:?}"))
}
