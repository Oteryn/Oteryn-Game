use super::{TestResult, debug};

const STORY: &str = "oteryn:quest-progress/authored/kissing-a-pig/story";

#[test]
fn kissing_a_pig_native_chain_gates_each_step_on_the_previous_one() -> TestResult {
    use oteryn_gameplay_quests::quest::{loader, reward_callbacks};

    let loaded = loader::load_embedded_quest_state("kissing-a-pig").map_err(debug)?;
    let callbacks = reward_callbacks::offered_for(loaded.catalogue()).map_err(debug)?;
    let ours: Vec<_> = callbacks
        .iter()
        .filter(|callback| callback.quest == "oteryn:quest.authored.kissing_a_pig_quest")
        .collect();
    assert!(!ours.is_empty(), "the Kissing a Pig dialogue is offered");
    // The Pig finale is only reachable from the step before it, and it writes the
    // second to last value; the cellar chest owns the last value.
    let finale = ours
        .iter()
        .find(|callback| callback.key == "oteryn:quest-reward/kissing-a-pig/pig-final-yes")
        .ok_or("pig finale")?;
    let guard = finale
        .storage
        .iter()
        .find(|storage| storage.track == STORY)
        .ok_or("story guard")?;
    assert_eq!((guard.minimum, guard.maximum, guard.set), (22, 22, 23));
    assert!(
        ours.iter()
            .flat_map(|callback| &callback.storage)
            .filter(|storage| storage.track == STORY)
            .all(|storage| storage.set < 24),
        "no dialogue callback may write the final story value"
    );
    Ok(())
}
