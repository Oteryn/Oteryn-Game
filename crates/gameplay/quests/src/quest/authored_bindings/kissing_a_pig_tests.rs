//! Q34: the Pig reward is reachable only after every step of the journey, and only once.
use super::*;

const STORY: &str = "oteryn:quest-progress/authored/kissing-a-pig/story";
const QUEST: &str = "oteryn:quest.authored.kissing_a_pig_quest";

#[test]
fn kissing_a_pig_final_reward_requires_every_step_and_fires_once() -> Result<(), String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/quests/authored-bindings/kissing_a_pig_journey.json");
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let bindings = Bindings::parse(&bytes)?;
    bindings.verify_embedded_recipe_evidence()?;
    let embedded = embedded::load()?.ok_or("embedded bindings")?;
    assert!(embedded.quests.iter().any(|quest| quest.quest == QUEST));
    let quest = bindings.quests.first().ok_or("quest")?;
    assert_eq!(quest.quest, QUEST);
    assert_eq!(quest.stages.len(), 22);
    let base = QuestStateCatalogue::empty("kissing-a-pig").ok_or("base")?;
    let catalogue = bindings.attach(&base)?;
    // Every transition of a stage that moves the story track forward, in stage order.
    let stages = quest
        .stages
        .iter()
        .map(|stage| stage.transitions(&quest.quest))
        .collect::<Result<Vec<_>, _>>()?;
    let (last_stage, earlier) = stages.split_last().ok_or("stages")?;
    assert!(quest.stages.last().is_some_and(|stage| stage.completes));
    assert!(
        quest
            .stages
            .iter()
            .rev()
            .skip(1)
            .all(|stage| !stage.completes)
    );
    let mut state = std::collections::BTreeMap::<String, i64>::new();
    // The first transition of a stage that moves the story track forward from `state`.
    let advance = |state: &std::collections::BTreeMap<String, i64>,
                   transitions: &[QuestTransition]|
     -> Option<Vec<_>> {
        let current = state.get(STORY).copied().unwrap_or(0);
        transitions.iter().find_map(|transition| {
            let changes = catalogue.evaluate(transition, state, 0).ok()?;
            changes
                .iter()
                .any(|change| change.track == STORY && change.after > current)
                .then_some(changes)
        })
    };
    // The final reward cannot be reached from a fresh character.
    assert!(advance(&state, last_stage).is_none());
    let mut previous = 0;
    for (index, transitions) in earlier.iter().enumerate() {
        // A step cannot be skipped: the next one is refused until this one is done.
        assert!(
            advance(&state, &stages[index + 1]).is_none(),
            "step {} must not run before step {index}",
            index + 1
        );
        // A stage may hold several rounds (the dice); run it until it stops advancing.
        let mut rounds = 0;
        while let Some(changes) = advance(&state, transitions) {
            for change in changes {
                state.insert(change.track, change.after);
            }
            rounds += 1;
        }
        assert!(rounds > 0, "step {index} does not advance");
        let story = *state.get(STORY).ok_or("story")?;
        assert!(story > previous);
        previous = story;
    }
    let changes = advance(&state, last_stage).ok_or("final reward unreachable")?;
    for change in changes {
        state.insert(change.track, change.after);
    }
    assert_eq!(state.get(STORY), Some(&24));
    // The Pig reward fires exactly once.
    assert!(advance(&state, last_stage).is_none());
    Ok(())
}
