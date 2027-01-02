use super::*;
use oteryn_client_runtime::quest_log::{
    MAX_FREE_TRACKED_MISSIONS, MAX_PREMIUM_TRACKED_MISSIONS, QuestLine, QuestLogQuery,
    QuestMission, QuestRefusal, TrackedMission, decode_quest_log_query, decode_quest_mission_track,
};
use std::time::Instant;

fn line(quest_index: u32) -> QuestLine {
    QuestLine {
        quest_index,
        completed: false,
        missions: vec![QuestMission {
            mission_index: 1,
            name: format!("Mission {quest_index}"),
            text: String::new(),
            done: false,
        }],
    }
}

#[test]
fn native_manual_tracking_uses_observed_allowance_and_submits_when_unknown() -> Result<(), String> {
    for (observed, limit) in [
        (None, MAX_FREE_TRACKED_MISSIONS),
        (Some(MAX_FREE_TRACKED_MISSIONS), MAX_FREE_TRACKED_MISSIONS),
        (
            Some(MAX_PREMIUM_TRACKED_MISSIONS),
            MAX_PREMIUM_TRACKED_MISSIONS,
        ),
    ] {
        let candidate = limit as u32 + 1;
        let log = QuestLog {
            tracked: (1..candidate).map(line).collect(),
            view: Some(QuestLogView::Line(line(candidate))),
            ..QuestLog::default()
        };
        let (link, mut commands, outbox) = play_channel();
        {
            let mut mailbox = mailbox::lock(&outbox.0);
            let quest = &mut mailbox.quest;
            quest.state.selected = true;
            quest.state.mission_tracking = true;
            quest.state.log = log.clone();
            if let Some(cap) = observed {
                quest.tracker.mission_cap_reached(cap);
            }
        }
        link.quest_set_open(true);
        assert!(link.quest_select_mission(candidate, 1));
        let queued = link.quest_toggle_tracking();
        assert_eq!(link.quest_panel().state.log.tracked, log.tracked);
        if let Some(cap) = observed {
            assert!(!queued);
            assert!(commands.try_recv().is_err());
            assert_eq!(
                link.quest_panel().state.refusal,
                Some(QuestRefusal::TrackingCapReached { cap: cap as u32 })
            );
        } else {
            assert!(queued);
            let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
                return Err("expected a mission replacement".into());
            };
            assert_eq!(
                decode_quest_mission_track(&payload),
                Ok((1..=candidate)
                    .map(|quest_index| TrackedMission {
                        quest_index,
                        mission_index: 1,
                    })
                    .collect())
            );
        }
    }
    Ok(())
}

#[test]
fn disabling_auto_add_discards_discoveries_for_both_trackers() -> Result<(), String> {
    for mission_tracking in [false, true] {
        let (link, mut commands, outbox) = play_channel();
        {
            let mut mailbox = mailbox::lock(&outbox.0);
            let quest = &mut mailbox.quest;
            quest.state.selected = true;
            quest.state.mission_tracking = mission_tracking;
            quest.tracker_open = true;
            quest.tracker.observe(&[]);
        }
        link.quest_toggle_tracker_automation(false);
        {
            let mut mailbox = mailbox::lock(&outbox.0);
            let quest = &mut mailbox.quest;
            quest.state.list = vec![QuestListEntry {
                quest_index: 11,
                completed: false,
            }];
            quest.tracker.observe(&quest.state.list);
        }
        // No frame is drawn while the toggle is off.
        link.quest_toggle_tracker_automation(false);
        assert!(commands.try_recv().is_err());
        link.quest_toggle_tracker_automation(false);
        link.quest_tracker_tick(Instant::now());
        let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
            return Err("expected the regular list poll".into());
        };
        assert_eq!(
            decode_quest_log_query(&payload),
            Ok(QuestLogQuery::ListOnly)
        );
    }
    Ok(())
}

#[test]
fn native_auto_add_submits_sixth_mission_when_allowance_is_unknown() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let candidate = (MAX_FREE_TRACKED_MISSIONS + 1) as u32;
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        let quest = &mut mailbox.quest;
        quest.state.selected = true;
        quest.state.mission_tracking = true;
        quest.state.log.tracked = (1..candidate).map(line).collect();
        quest.tracker.set_auto_add(true);
        quest.tracker.observe(&[]);
        quest.tracker.observe(&[QuestListEntry {
            quest_index: candidate,
            completed: false,
        }]);
        quest.tracker.observe_candidate(
            candidate,
            Some(TrackedMission {
                quest_index: candidate,
                mission_index: 1,
            }),
        );
        assert_eq!(quest.tracker.mission_cap(), None);
    }
    link.quest_tracker_tick(Instant::now());
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("expected a mission replacement".into());
    };
    assert_eq!(
        decode_quest_mission_track(&payload),
        Ok((1..=candidate)
            .map(|quest_index| TrackedMission {
                quest_index,
                mission_index: 1,
            })
            .collect())
    );
    Ok(())
}

#[test]
fn track_rejects_unpainted_quest_and_mission_updates() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    for (shown_quest, shown_mission) in [(73, 1), (41, 2)] {
        {
            let mut mailbox = mailbox::lock(&outbox.0);
            let panel = &mut mailbox.quest;
            panel.state.selected = true;
            panel.state.mission_tracking = true;
            panel.open = true;
            panel.state.log.view = Some(QuestLogView::Line(line(41)));
            panel.mission = Some(1);
        }
        assert!(!link.quest_toggle_displayed_tracking(Some(shown_quest), Some(shown_mission)));
        assert!(commands.try_recv().is_err());
    }
    assert!(link.quest_toggle_displayed_tracking(Some(41), Some(1)));
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("expected a mission replacement after repaint".into());
    };
    assert_eq!(
        decode_quest_mission_track(&payload),
        Ok(vec![TrackedMission {
            quest_index: 41,
            mission_index: 1
        }])
    );
    Ok(())
}

#[test]
fn staged_manual_cleanup_retries_the_removal_that_made_it_fit() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let free = MAX_FREE_TRACKED_MISSIONS as u32;
    let mut log = QuestLog {
        tracked: (1..=free + 2).map(line).collect(),
        view: Some(QuestLogView::Line(line(1))),
        ..QuestLog::default()
    };
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.quest.state.selected = true;
        mailbox.quest.state.mission_tracking = true;
        mailbox.quest.state.revision = Some(1);
        mailbox.quest.state.log = log.clone();
        mailbox.quest.tracker.mission_cap_reached(free as usize);
        mailbox.quest.open = true;
    }
    assert!(link.quest_select_mission(1, 1));
    assert!(link.quest_toggle_tracking());
    assert_eq!(
        link.quest_panel()
            .mission_removals
            .into_iter()
            .collect::<Vec<_>>(),
        [TrackedMission {
            quest_index: 1,
            mission_index: 1
        }]
    );
    assert!(commands.try_recv().is_err());

    mailbox::lock(&outbox.0).quest.state.log.view = Some(QuestLogView::Line(line(2)));
    assert!(link.quest_select_mission(2, 1));
    assert!(link.quest_toggle_tracking());
    let pairs = (3..=free + 2)
        .map(|quest_index| TrackedMission {
            quest_index,
            mission_index: 1,
        })
        .collect::<Vec<_>>();
    let expect_replacement = |command| -> Result<(), String> {
        let Ok(PlayCommand::QuestLog(payload)) = command else {
            return Err("expected the complete staged replacement".into());
        };
        assert_eq!(decode_quest_mission_track(&payload), Ok(pairs.clone()));
        Ok(())
    };
    expect_replacement(commands.try_recv())?;
    assert_eq!(link.quest_panel().state.log.tracked, log.tracked);
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        status: oteryn_session::CommandStatus::Rejected,
        server_sequence: 1,
        payload: vec![],
    });
    assert_eq!(link.quest_panel().mission_removals.len(), 2);
    link.quest_tracker_tick(Instant::now());
    assert!(commands.try_recv().is_err());
    link.quest_tracker_tick(Instant::now() + std::time::Duration::from_secs(1));
    expect_replacement(commands.try_recv())?;
    assert_eq!(link.quest_panel().state.log.tracked, log.tracked);

    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        status: oteryn_session::CommandStatus::Accepted,
        server_sequence: 2,
        payload: vec![],
    });
    log.tracked.drain(..2);
    outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
        server_sequence: 3,
        base_revision: 1,
        new_revision: 2,
        value: log.clone(),
    })]);
    let panel = link.quest_panel();
    assert_eq!(panel.state.log.tracked, log.tracked);
    assert!(panel.mission_removals.is_empty());
    assert!(panel.pending_missions.is_none());
    Ok(())
}

/// Only the tracker beside the game window is open, and the server refused the first request.
#[test]
fn a_mission_removed_in_the_tracker_is_asked_for_again() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.quest.state.selected = true;
        mailbox.quest.state.mission_tracking = true;
        mailbox.quest.state.revision = Some(1);
        mailbox.quest.state.log = QuestLog {
            tracked: (1..=2).map(line).collect(),
            ..QuestLog::default()
        };
        mailbox.quest.tracker_open = true;
        mailbox.quest.mission_removals.insert(TrackedMission {
            quest_index: 1,
            mission_index: 1,
        });
    }
    link.quest_tracker_tick(Instant::now());
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("the removal was not sent".into());
    };
    assert_eq!(
        decode_quest_mission_track(&payload),
        Ok(vec![TrackedMission {
            quest_index: 2,
            mission_index: 1,
        }])
    );
    Ok(())
}

#[test]
fn older_premium_lease_cannot_override_a_newer_cap_refusal() -> Result<(), String> {
    let (_, _, outbox) = play_channel();
    let old = Instant::now();
    let mut mailbox = mailbox::lock(&outbox.0);
    let tracker = &mut mailbox.quest.tracker;
    tracker.mission_cap_reached(MAX_FREE_TRACKED_MISSIONS);
    tracker.observe_mission_allowance(MAX_PREMIUM_TRACKED_MISSIONS, old);
    assert_eq!(tracker.mission_cap(), Some(MAX_FREE_TRACKED_MISSIONS));
    let renewal = Instant::now() + std::time::Duration::from_millis(1);
    tracker.observe_mission_allowance(MAX_PREMIUM_TRACKED_MISSIONS, renewal);
    assert_eq!(tracker.mission_cap(), Some(MAX_PREMIUM_TRACKED_MISSIONS));
    tracker.observe_mission_allowance(MAX_FREE_TRACKED_MISSIONS, renewal);
    assert_eq!(tracker.mission_cap(), Some(MAX_FREE_TRACKED_MISSIONS));
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum CleanupTrigger {
    Progress,
    Renewal,
    Clean,
    Clear,
}

#[test]
fn staged_cleanup_submits_after_progress_or_renewal_and_retries() -> Result<(), String> {
    staged_cleanup(CleanupTrigger::Progress)?;
    staged_cleanup(CleanupTrigger::Renewal)
}

#[test]
fn staged_cleanup_combines_additional_clean_and_clear_requests() -> Result<(), String> {
    staged_cleanup(CleanupTrigger::Clean)?;
    staged_cleanup(CleanupTrigger::Clear)
}

fn staged_cleanup(trigger: CleanupTrigger) -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let free = MAX_FREE_TRACKED_MISSIONS as u32;
    let mut log = QuestLog {
        tracked: (1..=free + 2).map(line).collect(),
        ..QuestLog::default()
    };
    log.tracked[0].missions[0].done = true;
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.quest.state.selected = true;
        mailbox.quest.state.mission_tracking = true;
        mailbox.quest.state.revision = Some(1);
        mailbox.quest.state.log = log.clone();
        mailbox.quest.open = true;
    }
    let receive = |command, expected: &[TrackedMission]| -> Result<(), String> {
        let Ok(PlayCommand::QuestLog(payload)) = command else {
            return Err(format!(
                "{trigger:?}: expected mission tracking replacement"
            ));
        };
        assert_eq!(decode_quest_mission_track(&payload), Ok(expected.to_vec()));
        Ok(())
    };
    let tracked = |from| {
        (from..=free + 2)
            .map(|quest_index| TrackedMission {
                quest_index,
                mission_index: 1,
            })
            .collect::<Vec<_>>()
    };
    assert!(link.quest_clean_tracker(true));
    receive(commands.try_recv(), &tracked(2))?;
    use oteryn_client_runtime::quest_log::QuestMissionTrackRefusal;
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        status: oteryn_session::CommandStatus::Rejected,
        server_sequence: 1,
        payload: QuestMissionTrackRefusal::TrackingCapReached { cap: free }
            .encode()
            .to_vec(),
    });
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.quest_last_reply = None;
    }
    assert!(link.quest_clean_tracker(true));
    assert_eq!(link.quest_panel().state.log.tracked, log.tracked);
    assert!(commands.try_recv().is_err());
    let expected = match trigger {
        CleanupTrigger::Progress => {
            log.tracked.remove(1);
            outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value: log.clone(),
            })]);
            link.quest_tracker_tick(Instant::now());
            tracked(3)
        }
        CleanupTrigger::Renewal => {
            mailbox::lock(&outbox.0)
                .quest
                .tracker
                .observe_mission_allowance(MAX_PREMIUM_TRACKED_MISSIONS, Instant::now());
            link.quest_tracker_tick(Instant::now());
            tracked(2)
        }
        CleanupTrigger::Clean => {
            log.tracked[1].missions[0].done = true;
            outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value: log.clone(),
            })]);
            assert!(link.quest_clean_tracker(true));
            tracked(3)
        }
        CleanupTrigger::Clear => {
            assert!(link.quest_clean_tracker(false));
            vec![]
        }
    };
    receive(commands.try_recv(), &expected)?;
    assert_eq!(link.quest_panel().state.log.tracked, log.tracked);
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        status: oteryn_session::CommandStatus::Rejected,
        server_sequence: 3,
        payload: vec![],
    });
    link.quest_tracker_tick(Instant::now() + std::time::Duration::from_secs(1));
    receive(commands.try_recv(), &expected)?;
    assert_eq!(link.quest_panel().state.log.tracked, log.tracked);
    Ok(())
}
