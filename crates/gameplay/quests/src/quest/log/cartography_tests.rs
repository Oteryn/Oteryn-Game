use super::load_embedded_quest_log;

#[test]
fn cartography_survey_counts_each_landmark_once_and_requires_full_report() -> Result<(), String> {
    use std::collections::BTreeMap;
    const QUEST: &str = "oteryn:quest.authored.cartography_101_quest";
    const COUNT: &str = "oteryn:quest-progress/cartography-101/surveyed";
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let rewards = crate::quest::reward_callbacks::offered_for(catalogue)?;
    let assignment = rewards
        .iter()
        .find(|c| c.quest == QUEST && c.key.ends_with("/assign"))
        .ok_or("Rotem assignment")?;
    let report = rewards
        .iter()
        .find(|c| c.quest == QUEST && c.completes)
        .ok_or("Rotem report")?;
    let transition = |key| {
        catalogue
            .transition(key)
            .ok_or_else(|| format!("missing {key}"))
    };
    let finish = transition(&report.key)?;
    let mut tracks = BTreeMap::new();
    let callbacks = crate::quest::world_callbacks::load()?;
    let landmarks: Vec<_> = callbacks.iter().filter(|c| c.quest == QUEST).collect();
    let count = catalogue.track(COUNT).ok_or("surveyed track")?;
    assert_eq!(
        landmarks.len(),
        usize::try_from(count.max).map_err(|e| e.to_string())?
    );
    assert_eq!(
        report.achievement.as_deref(),
        Some("oteryn:achievement/cartography_101")
    );
    assert!(
        catalogue
            .evaluate(transition(&landmarks[0].key)?, &tracks, 0)
            .is_err()
    );
    for change in catalogue
        .evaluate(transition(&assignment.key)?, &tracks, 0)
        .map_err(|e| format!("assignment: {e:?}"))?
    {
        tracks.insert(change.track, change.after);
    }
    struct Facts<'a>(&'a BTreeMap<String, i64>);
    impl super::super::QuestLogFacts for Facts<'_> {
        fn track_value(&self, key: &str) -> Option<i64> {
            self.0.get(key).copied()
        }
        fn quest_state(&self, quest: &str) -> Option<super::super::QuestLogState<'_>> {
            (quest == QUEST).then_some(super::super::QuestLogState {
                pinned_content_revision: "content-1",
                completed: false,
            })
        }
    }
    let log = load_embedded_quest_log(&lowered)?;
    let index = log
        .content
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST)
        .ok_or("Cartography journal")?;
    let index = u32::try_from(index).map_err(|e| e.to_string())?;
    let percent = |tracks: &BTreeMap<String, i64>, expected| {
        log.content.line(&Facts(tracks), index).is_some_and(|line| {
            line.missions[0]
                .text
                .contains(&format!("progress: {expected}%."))
        })
    };
    assert!(percent(&tracks, 0));
    for (index, callback) in landmarks.iter().rev().enumerate() {
        assert!(catalogue.evaluate(finish, &tracks, 0).is_err());
        let rule = transition(&callback.key)?;
        assert!(
            callback
                .item_on_target
                .as_ref()
                .is_some_and(|tool| tool.selected_instance && tool.reusable)
        );
        let [minimum, maximum] = callback
            .effects
            .direct_use_area
            .ok_or("Cartography survey area")?;
        let anchor = callback
            .selector
            .position
            .ok_or("Cartography landmark position")?;
        assert!(callback.admits_direct_use(anchor));
        assert!(callback.admits_direct_use(minimum) && callback.admits_direct_use(maximum));
        assert!(
            !callback.admits_direct_use(crate::quest::world_callbacks::Position {
                x: maximum.x + 1,
                ..maximum
            })
        );
        for change in catalogue
            .evaluate(rule, &tracks, 0)
            .map_err(|e| format!("survey: {e:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        if index == landmarks.len() / 2 - 1 {
            assert!(percent(&tracks, 50));
        }
        assert!(catalogue.evaluate(rule, &tracks, 0).is_err());
    }
    assert_eq!(tracks.get(COUNT), Some(&count.max));
    assert!(catalogue.evaluate(finish, &tracks, 0).is_ok());
    assert!(percent(&tracks, 100));
    Ok(())
}
