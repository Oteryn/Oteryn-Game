use crate::quest::{authored_bindings::Bindings, loader, world_callbacks};

#[test]
fn botany_web_accepts_destroy_weapons_but_not_arbitrary_tools() -> Result<(), String> {
    let bindings = Bindings::parse(include_bytes!(
        "../../../../../../content/quests/authored-bindings/an_interest_in_botany_journey.json"
    ))?;
    let loaded = loader::load_embedded_quest_state_with_bindings("content-1", &bindings)
        .map_err(|e| format!("{e:?}"))?;
    let callbacks = world_callbacks::load_for(loaded.catalogue())?;
    let tool = callbacks
        .iter()
        .find(|c| c.key.ends_with("/an-interest-in-botany/s3-web"))
        .and_then(|c| c.item_on_target.as_ref())
        .ok_or("web")?;
    assert!(tool.reusable && tool.selected_instance);
    assert!(
        tool.alternatives
            .iter()
            .any(|key| key == "oteryn:item.tibia.i3264")
    );
    assert!(
        !tool
            .alternatives
            .iter()
            .any(|key| key == "oteryn:item.tibia.i5908")
    );
    Ok(())
}

#[test]
fn botany_has_a_tibia_tales_mission() -> Result<(), String> {
    use crate::quest::log::{QuestLogFacts, QuestLogState};
    struct Facts(i64);
    impl QuestLogFacts for Facts {
        fn track_value(&self, key: &str) -> Option<i64> {
            (key == "oteryn:quest-progress/an-interest-in-botany/stage").then_some(self.0)
        }
        fn quest_state(&self, _: &str) -> Option<QuestLogState<'_>> {
            None
        }
    }
    let state = loader::load_embedded_quest_state("botany").map_err(|e| format!("{e:?}"))?;
    let log = crate::quest::log::loader::load_embedded_quest_log(&state)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|q| q.title == "Tibia Tales")
        .ok_or("Tibia Tales")?;
    let index = u32::try_from(index).map_err(|e| e.to_string())?;
    assert!(log.line(&Facts(0), index).is_none());
    for stage in 1..=5 {
        let line = log
            .line(&Facts(stage), index)
            .ok_or("Tibia Tales not listed")?;
        let mission = line
            .missions
            .iter()
            .find(|m| m.name == "An Interest In Botany")
            .ok_or("botany")?;
        assert!(!mission.text.is_empty());
        assert_eq!(mission.done, stage == 5);
        assert!(!line.completed);
    }
    Ok(())
}
