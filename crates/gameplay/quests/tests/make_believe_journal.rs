use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::{QuestLogFacts, QuestLogState, loader::load_embedded_quest_log},
};

const QUEST: &str = "oteryn:quest.authored.make_believe_quest";

struct Story(i64);

impl QuestLogFacts for Story {
    fn track_value(&self, key: &str) -> Option<i64> {
        (key == "oteryn:quest-progress/make-believe/story").then_some(self.0)
    }

    fn quest_state(&self, key: &str) -> Option<QuestLogState<'_>> {
        (key == QUEST && self.0 > 0).then_some(QuestLogState {
            pinned_content_revision: "content-1",
            completed: false,
        })
    }
}

#[test]
fn make_believe_shows_the_storehouse_direction_only_after_the_briefing() -> Result<(), String> {
    let state = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let log = load_embedded_quest_log(&state)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST)
        .and_then(|index| u32::try_from(index).ok())
        .ok_or("missing Make Believe journal")?;

    assert!(log.line(&Story(0), index).is_none());
    for stage in [1, 2, 3] {
        let line = log
            .line(&Story(stage), index)
            .ok_or("missing journal line")?;
        assert!(!line.completed);
        assert_eq!(line.missions.len(), 1);
        let mission = &line.missions[0];
        assert_eq!(mission.done, stage == 3);
        let expected = match stage {
            1 => "Ask Wayland about infiltration to hear the Venore storehouse briefing.",
            2 => "Enter the Venore storehouse and use the cargo crate.",
            _ => "You reached Salgadora. Speak to Mayor Pocaro.",
        };
        assert_eq!(mission.text, expected, "story stage {stage}");
    }
    Ok(())
}
