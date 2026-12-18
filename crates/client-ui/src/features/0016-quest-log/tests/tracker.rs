use super::*;
use std::time::{Duration, Instant};
fn entry(id: u32, completed: bool) -> QuestListEntry {
    QuestListEntry {
        quest_index: id,
        completed,
    }
}
fn line(id: u32, completed: bool) -> QuestLine {
    QuestLine {
        quest_index: id,
        completed,
        missions: vec![QuestMission {
            mission_index: 0,
            name: "Tower key".into(),
            text: "Find the key".into(),
            done: completed,
        }],
    }
}
#[test]
fn auto_tracking_baselines_old_quests_and_waits_for_server_confirmation() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.tracker.auto_add = true;
    p.tracker.observe(&[entry(1, false)]);
    assert_eq!(tracker_query(&mut p, now), Some(QuestLogQuery::ListOnly));
    p.tracker
        .observe(&[entry(1, false), entry(2, false), entry(3, true)]);
    p.state.list = vec![entry(1, false), entry(2, false), entry(3, true)];
    let expected = QuestLogQuery::Track {
        quest_indexes: vec![2],
    };
    assert_eq!(tracker_query(&mut p, now), Some(expected));
    assert!(p.state.log.tracked.is_empty());
    // A refusal must not produce a tight retry loop.
    assert_eq!(tracker_query(&mut p, now + Duration::from_secs(1)), None);
    p.state.log.tracked = vec![line(2, false)];
    p.tracker.observe(&p.state.list);
    assert_eq!(tracker_query(&mut p, now + Duration::from_secs(2)), None);
    // Explicitly untracking an already observed quest never auto-adds it again.
    p.state.log.tracked.clear();
    p.tracker.observe(&p.state.list);
    assert_eq!(tracker_query(&mut p, now + Duration::from_secs(3)), None);
}
#[test]
fn completed_removal_and_tracker_filters_preserve_authoritative_lines() {
    let mut p = QuestPanel::default();
    p.state.selected = true;
    let now = Instant::now();
    p.tracker.auto_add = true;
    p.tracker.auto_remove = true;
    p.state.log.tracked = vec![line(2, false)];
    p.tracker.observe(&[entry(2, false)]);
    p.tracker.observe(&[entry(1, false), entry(2, false)]);
    assert_eq!(
        tracker_query(&mut p, now),
        Some(QuestLogQuery::Track {
            quest_indexes: vec![2, 1]
        })
    );
    p.state.log.tracked.push(line(1, false));
    p.tracker.confirm(&p.state.log.tracked);
    p.state.log.tracked = vec![line(1, true), line(2, true)];
    p.tracker.auto_add = false;
    let now = now + Duration::from_secs(1);
    assert_eq!(
        tracker_query(&mut p, now),
        Some(QuestLogQuery::Track {
            quest_indexes: vec![2]
        })
    );
    assert_eq!(p.state.log.tracked.len(), 2);
    assert_eq!(
        tracker_query(&mut p, now + Duration::from_secs(1)),
        Some(QuestLogQuery::ListOnly)
    );
    p.state.log.tracked[1].completed = false;
    p.tracker.filter = TrackerFilter::Active;
    p.tracker.search = "KEY".into();
    assert_eq!(
        tracker_lines(&p)
            .iter()
            .map(|l| l.quest_index)
            .collect::<Vec<_>>(),
        vec![2]
    );
    p.tracker.filter = TrackerFilter::Completed;
    assert_eq!(tracker_lines(&p)[0].quest_index, 1);
    p.tracker.search = "unmatched".into();
    assert!(tracker_lines(&p).is_empty());
}
#[test]
fn automation_never_exceeds_ten_slots() -> Result<(), String> {
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.tracker.auto_add = true;
    p.tracker.observe(&[]);
    p.state.log.tracked = (0..9).map(|id| line(id, false)).collect();
    p.tracker.observe(&[entry(10, false), entry(11, false)]);
    let Some(QuestLogQuery::Track { quest_indexes }) = tracker_query(&mut p, Instant::now()) else {
        return Err("Expected a tracking command".into());
    };
    assert_eq!(quest_indexes.len(), 10);
    assert_eq!(quest_indexes.last(), Some(&10));
    Ok(())
}

#[test]
fn queued_new_quests_wait_for_the_previous_tracking_delta() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.tracker.auto_add = true;
    p.tracker.observe(&[]);
    p.tracker.observe(&[entry(1, false)]);
    assert_eq!(
        tracker_query(&mut p, now),
        Some(QuestLogQuery::Track {
            quest_indexes: vec![1]
        })
    );
    p.tracker.observe(&[entry(1, false), entry(2, false)]);
    // A command result can precede its domain delta: never replace [1] with [2].
    assert_eq!(
        tracker_query(&mut p, now + Duration::from_secs(2)),
        Some(QuestLogQuery::ListOnly)
    );
    p.state.log.tracked = vec![line(1, false)];
    assert_eq!(
        tracker_query(&mut p, now + Duration::from_secs(3)),
        Some(QuestLogQuery::Track {
            quest_indexes: vec![1, 2]
        })
    );
}

#[test]
fn rejected_new_quest_additions_retry_after_refresh_without_a_busy_loop() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.tracker.auto_add = true;
    p.tracker.observe(&[]);
    p.tracker.observe(&[entry(1, false)]);
    let expected = QuestLogQuery::Track {
        quest_indexes: vec![1],
    };
    assert_eq!(tracker_query(&mut p, now), Some(expected.clone()));
    p.tracker.command_failed();
    assert_eq!(
        tracker_query(&mut p, now + Duration::from_secs(1)),
        Some(QuestLogQuery::ListOnly)
    );
    assert_eq!(tracker_query(&mut p, now + Duration::from_secs(2)), None);
    p.tracker.observe(&[entry(1, false)]);
    assert_eq!(
        tracker_query(&mut p, now + Duration::from_secs(3)),
        Some(expected)
    );
    assert!(p.state.log.tracked.is_empty());
    p.state.log.tracked = vec![line(1, false)];
    assert_eq!(tracker_query(&mut p, now + Duration::from_secs(4)), None);
    p.state.log.tracked.clear();
    p.tracker.observe(&[entry(1, false)]);
    assert_eq!(tracker_query(&mut p, now + Duration::from_secs(5)), None);
}

#[test]
fn independent_tracker_renders_only_matching_confirmed_quests() {
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.state.log.tracked = vec![line(1, false), line(2, true)];
    p.tracker.filter = TrackerFilter::Active;
    p.tracker.search = " TOWER ".into();
    let text = tracker_text(&p);
    assert!(text.contains("Quest 1"));
    assert!(text.contains("Tower key"));
    assert!(!text.contains("Quest 2"));
    assert_eq!(p.state.log.tracked.len(), 2);
}

#[test]
fn tracker_windows_do_not_overwrite_each_others_search() {
    let mut p = QuestPanel::default();
    p.tracker.search = "saved".into();
    let mut previous = None;
    assert_eq!(
        sync_tracker_search(&mut p, &mut previous, "".into()),
        Some("saved".into())
    );
    p.tracker.search = "other window".into();
    assert_eq!(
        sync_tracker_search(&mut p, &mut previous, "saved".into()),
        Some("other window".into())
    );
    assert_eq!(
        sync_tracker_search(&mut p, &mut previous, "typed".into()),
        None
    );
    assert_eq!(p.tracker.search, "typed");
}

fn mission_line(id: u32, missions: &[(u32, bool)]) -> QuestLine {
    QuestLine {
        quest_index: id,
        completed: missions.iter().all(|(_, done)| *done),
        missions: missions
            .iter()
            .map(|(mission_index, done)| QuestMission {
                mission_index: *mission_index,
                name: "Mission".into(),
                text: "Step".into(),
                done: *done,
            })
            .collect(),
    }
}

fn pair(quest_index: u32, mission_index: u32) -> TrackedMission {
    TrackedMission {
        quest_index,
        mission_index,
    }
}

#[test]
fn mission_automation_tracks_the_first_unfinished_mission_of_a_new_quest() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.state.mission_tracking = true;
    p.state.log.tracked = vec![mission_line(1, &[(4, false)])];
    p.tracker.auto_add = true;
    p.tracker.observe(&[entry(1, false)]);
    p.tracker.observe(&[entry(1, false), entry(2, false)]);
    p.state.list = vec![entry(1, false), entry(2, false)];
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Query(
            QuestLogQuery::FirstUnfinishedMission { quest_index: 2 }
        ))
    );
    // The lookup is not repeated inside its change window; the list poll still runs.
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Query(QuestLogQuery::ListOnly))
    );
    p.tracker.observe_candidate(2, Some(pair(2, 7)));
    let later = now + Duration::from_secs(1);
    assert_eq!(
        tracker_request(&mut p, later),
        Some(TrackerRequest::Missions(vec![pair(1, 4), pair(2, 7)]))
    );
    p.state.log.tracked.push(mission_line(2, &[(7, false)]));
    p.tracker.confirm_state(&p.state);
    assert_eq!(
        tracker_request(&mut p, later + Duration::from_secs(1)),
        None
    );
    // Auto-remove drops only the automated mission once the server reports it done.
    p.tracker.auto_remove = true;
    p.state.log.tracked = vec![mission_line(1, &[(4, true)]), mission_line(2, &[(7, true)])];
    p.tracker.confirm_state(&p.state);
    assert_eq!(
        tracker_request(&mut p, later + Duration::from_secs(2)),
        Some(TrackerRequest::Missions(vec![pair(1, 4)]))
    );
}

#[test]
fn mission_automation_skips_finished_unknown_and_capped_quests() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.state.mission_tracking = true;
    p.tracker.auto_add = true;
    p.tracker.observe(&[]);
    p.tracker
        .observe(&[entry(2, false), entry(3, false), entry(4, false)]);
    p.state.list = vec![entry(2, false), entry(3, false), entry(4, false)];
    let lookup = |id| {
        Some(TrackerRequest::Query(
            QuestLogQuery::FirstUnfinishedMission { quest_index: id },
        ))
    };
    assert_eq!(tracker_request(&mut p, now), lookup(2));
    // No unfinished mission: the quest leaves the discovery queue.
    p.tracker.observe_candidate(2, None);
    let now = now + Duration::from_secs(1);
    assert_eq!(tracker_request(&mut p, now), lookup(3));
    // A server without the lookup refuses it; the quest stays manual.
    p.tracker.lookup_rejected(3);
    let now = now + Duration::from_secs(1);
    assert_eq!(tracker_request(&mut p, now), lookup(4));
    p.tracker.observe_candidate(4, Some(pair(4, 1)));
    let now = now + Duration::from_secs(1);
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Missions(vec![pair(4, 1)]))
    );
    // A cap refusal is never retried above the reported cap.
    p.tracker.mission_cap_reached(0);
    assert_eq!(
        tracker_request(&mut p, now + Duration::from_secs(1)),
        Some(TrackerRequest::Query(QuestLogQuery::ListOnly))
    );
    assert_eq!(tracker_request(&mut p, now + Duration::from_secs(2)), None);
}

#[test]
fn a_rejected_mission_candidate_is_dropped_instead_of_retried() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.state.mission_tracking = true;
    p.tracker.auto_add = true;
    p.tracker.observe(&[]);
    p.tracker.observe(&[entry(4, false), entry(5, false)]);
    p.state.list = vec![entry(4, false), entry(5, false)];
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Query(
            QuestLogQuery::FirstUnfinishedMission { quest_index: 4 }
        ))
    );
    p.tracker.observe_candidate(4, Some(pair(4, 1)));
    let now = now + Duration::from_secs(1);
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Missions(vec![pair(4, 1)]))
    );
    // The candidate became invisible and the server rejects it: never ask for it again.
    p.tracker.missions_rejected();
    p.tracker.observe(&[entry(4, false), entry(5, false)]);
    assert_eq!(
        tracker_request(&mut p, now + Duration::from_secs(1)),
        Some(TrackerRequest::Query(
            QuestLogQuery::FirstUnfinishedMission { quest_index: 5 }
        ))
    );
}

#[test]
fn a_cached_mission_cap_rises_when_more_missions_are_confirmed() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.state.mission_tracking = true;
    p.tracker.auto_add = true;
    p.tracker.observe(&[]);
    p.tracker.mission_cap_reached(1);
    // A Premium upgrade lets a six-mission replacement succeed in the same session.
    p.state.log.tracked = (1..=6).map(|id| mission_line(id, &[(1, false)])).collect();
    p.tracker.confirm_state(&p.state);
    p.tracker.observe(&[entry(9, false)]);
    p.state.list = vec![entry(9, false)];
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Query(
            QuestLogQuery::FirstUnfinishedMission { quest_index: 9 }
        ))
    );
}

#[test]
fn a_downgraded_account_holding_more_than_its_cap_sends_no_further_replacement() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.state.mission_tracking = true;
    p.tracker.auto_add = true;
    p.state.log.tracked = (1..=10).map(|id| mission_line(id, &[(1, false)])).collect();
    p.tracker.confirm_state(&p.state);
    p.tracker.observe(&[]);
    p.tracker.observe(&[entry(11, false)]);
    p.state.list = vec![entry(11, false)];
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Query(
            QuestLogQuery::FirstUnfinishedMission { quest_index: 11 }
        ))
    );
    p.tracker.observe_candidate(11, Some(pair(11, 1)));
    let now = now + Duration::from_secs(1);
    assert!(matches!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Missions(pairs)) if pairs.len() == 11
    ));
    // The free cap refuses it; the ten held missions keep that cap cached.
    p.tracker.mission_cap_reached(5);
    for step in 1..=6 {
        let at = now + Duration::from_secs(5 * step);
        p.tracker.confirm_state(&p.state);
        p.tracker.observe(&[entry(11, false)]);
        assert!(!matches!(
            tracker_request(&mut p, at),
            Some(TrackerRequest::Missions(_))
        ));
    }
}

#[test]
fn an_accepted_replacement_above_the_cap_lifts_it_below_the_grandfathered_count() {
    let now = Instant::now();
    let mut p = QuestPanel::default();
    p.state.selected = true;
    p.state.mission_tracking = true;
    p.tracker.auto_add = true;
    p.state.log.tracked = (1..=10).map(|id| mission_line(id, &[(1, false)])).collect();
    p.tracker.confirm_state(&p.state);
    p.tracker.observe(&[]);
    p.tracker.mission_cap_reached(5);
    // After a Premium upgrade the player's manual change to six missions is accepted.
    p.state.log.tracked = (1..=6).map(|id| mission_line(id, &[(1, false)])).collect();
    p.tracker.confirm_state(&p.state);
    p.tracker.observe(&[entry(20, false)]);
    p.state.list = vec![entry(20, false)];
    assert_eq!(
        tracker_request(&mut p, now),
        Some(TrackerRequest::Query(
            QuestLogQuery::FirstUnfinishedMission { quest_index: 20 }
        ))
    );
}
