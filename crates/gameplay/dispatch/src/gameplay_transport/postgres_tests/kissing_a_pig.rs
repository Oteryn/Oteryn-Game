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

#[test]
fn kissing_a_pig_zebron_dice_streak_resumes_from_a_fresh_conversation() -> TestResult {
    use oteryn_gameplay_quests::quest::{loader, reward_callbacks};

    const ZEBRON: &str = "oteryn:npc.zebron";
    let loaded = loader::load_embedded_quest_state("kissing-a-pig").map_err(debug)?;
    let callbacks = reward_callbacks::offered_for(loaded.catalogue()).map_err(debug)?;
    // The conversation-topic match: same NPC, the current topic, an exact keyword
    // and a story guard that admits the saved value.
    let choose = |topic: u16, word: &str, story: i64| -> Result<(u16, i64), String> {
        let found: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback.npc == ZEBRON
                    && callback.topic == topic
                    && callback.keywords.iter().any(|keyword| keyword == word)
                    && callback
                        .storage
                        .iter()
                        .filter(|storage| storage.track == STORY)
                        .all(|storage| (storage.minimum..=storage.maximum).contains(&story))
            })
            .collect();
        let [callback] = found.as_slice() else {
            return Err(format!(
                "{} routes for {word:?} at topic {topic}, story {story}",
                found.len()
            ));
        };
        let set = callback
            .storage
            .iter()
            .find(|storage| storage.track == STORY)
            .map_or(story, |storage| storage.set);
        Ok((callback.next_topic, set))
    };
    // A reconnect after one or two won games restarts the dialogue at topic 0
    // with the saved streak; the streak continues to the third win.
    for (saved, resume_topic) in [(13, 3452), (14, 3453)] {
        let (mut topic, mut story) = choose(0, "kiss", saved)?;
        assert_eq!((topic, story), (resume_topic, saved));
        while story < 15 {
            (topic, story) = choose(topic, "yes", story)?;
        }
        assert_eq!((topic, story), (0, 15));
    }
    Ok(())
}
