#![allow(clippy::expect_used)]

#[test]
fn courtyard_sightline_requires_the_approach_and_keeps_the_finished_observation() {
    use oteryn_gameplay_quests::quest::{
        loader,
        log::{QuestLogFacts, QuestLogState, loader::load_embedded_quest_log},
        world_callbacks,
    };
    use std::collections::BTreeMap;

    const QUEST: &str = "oteryn:quest.authored.courtyard_sightline";
    const TRACK: &str = "oteryn:quest-progress/courtyard-sightline/stage";
    struct Observation {
        stage: i64,
        completed: bool,
    }
    impl QuestLogFacts for Observation {
        fn track_value(&self, key: &str) -> Option<i64> {
            (key == TRACK && self.stage > 0).then_some(self.stage)
        }
        fn quest_state(&self, key: &str) -> Option<QuestLogState<'_>> {
            (key == QUEST && self.stage > 0).then_some(QuestLogState {
                pinned_content_revision: "content-1",
                completed: self.completed,
            })
        }
    }

    let state = loader::load_embedded_quest_state("content-1").expect("state catalogue");
    let catalogue = state.catalogue();
    let callbacks = world_callbacks::load_for(catalogue).expect("registered callbacks");
    let registered = |suffix: &str| {
        callbacks
            .iter()
            .find(|row| row.quest == QUEST && row.key.ends_with(suffix))
            .expect("callback")
    };
    let notice = registered("-notice");
    let inspect = registered("-inspect");
    assert_eq!(notice.trigger, world_callbacks::Trigger::StepIn);
    assert_eq!(inspect.trigger, world_callbacks::Trigger::Use);
    assert!(notice.requires_world_admission && inspect.requires_world_admission);
    assert_eq!(callbacks.iter().filter(|row| row.quest == QUEST).count(), 2);

    let content = load_embedded_quest_log(&state).expect("journal").content;
    let index = content
        .active()
        .quests()
        .iter()
        .position(|q| q.key == QUEST)
        .expect("journal index") as u32;
    let mut observation = Observation {
        stage: 0,
        completed: false,
    };
    assert!(content.line(&observation, index).is_none());
    let mut stored = BTreeMap::new();
    let start = catalogue.transition(&notice.key).expect("start");
    let finish = catalogue.transition(&inspect.key).expect("finish");
    assert!(catalogue.evaluate(finish, &stored, 0).is_err());
    for transition in [start, finish] {
        let admit = |world_context| {
            oteryn_gameplay_quests::quest::admission_binding::validate_resolved_world(
                catalogue,
                transition,
                world_context,
                &callbacks,
            )
        };
        assert!(
            admit(false).is_err(),
            "only the World owner may advance this observation"
        );
        admit(true).expect("exact native World transition");
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .expect("observation");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].after, observation.stage + 1);
        observation.stage = changes[0].after;
        observation.completed = transition.completes;
        assert_eq!(transition.completes, observation.stage == 2);
        stored.insert(TRACK.to_owned(), observation.stage);
        assert!(catalogue.evaluate(transition, &stored, 0).is_err());
        let line = content.line(&observation, index).expect("visible journal");
        assert_eq!(line.completed, observation.completed);
        assert_eq!(line.missions.len(), 1);
        assert_eq!(line.missions[0].done, observation.completed);
        assert!(line.missions[0].text.contains(if observation.completed {
            "second notch"
        } else {
            "northeast corner"
        }));
    }
}
