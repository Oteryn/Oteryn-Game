use super::*;
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::quest_log::{
    QuestListEntry, QuestLog, QuestLogView, QuestState, encode_quest_log,
};
use oteryn_session::GatedSnapshot;

#[path = "list_options.rs"]
mod list_options;

#[path = "snapshot.rs"]
mod snapshot;

#[test]
fn tracker_read_only_reply_preserves_the_current_quest_and_revision() -> Result<(), String> {
    use oteryn_client_runtime::quest_log::{QuestLine, QuestLogQuery};
    let (link, mut commands, outbox) = play_channel();
    let visible = QuestLog { map_marks: Vec::new(), view: Some(QuestLogView::Line(QuestLine {
            quest_index: 1,
            completed: false,
            missions: vec![],
        })),
        tracked: vec![],
    };
    {
        let mut m = mailbox::lock(&outbox.0);
        m.quest.state.selected = true;
        m.quest.state.revision = Some(42);
        m.quest.state.log = visible.clone();
        m.quest.tracker.auto_add = true;
        m.quest.tracker.observe(&[QuestListEntry {
            quest_index: 1,
            completed: false,
        }]);
    }
    link.quest_request(&QuestLogQuery::ListOnly);
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    let list = vec![
        QuestListEntry {
            quest_index: 1,
            completed: false,
        },
        QuestListEntry {
            quest_index: 2,
            completed: false,
        },
    ];
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        server_sequence: 1,
        payload: encode_quest_log(&QuestLog { map_marks: Vec::new(), view: Some(QuestLogView::List(list.clone())),
            tracked: vec![],
        })
        .map_err(|e| format!("{e:?}"))?,
    });
    let panel = link.quest_panel();
    assert_eq!(panel.state.list, list);
    assert_eq!(panel.state.log, visible);
    assert_eq!(panel.state.revision, Some(42));
    assert!(!mailbox::lock(&outbox.0).quest_pending);
    let query = oteryn_client_ui::quest_log::tracker_query(
        &mut mailbox::lock(&outbox.0).quest,
        std::time::Instant::now(),
    )
    .ok_or("Expected automatic tracking")?;
    let expected = QuestLogQuery::Track {
        quest_indexes: vec![2],
    };
    assert_eq!(query, expected);
    link.quest_request(&query);
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("Expected real quest command".into());
    };
    assert_eq!(
        oteryn_client_runtime::quest_log::decode_quest_log_query(&payload),
        Ok(expected.clone())
    );
    assert!(link.quest_panel().state.log.tracked.is_empty());
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        status: oteryn_client_runtime::CommandStatus::Rejected,
        server_sequence: 2,
        payload: vec![],
    });
    let retry_at = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let poll =
        oteryn_client_ui::quest_log::tracker_query(&mut mailbox::lock(&outbox.0).quest, retry_at)
            .ok_or("Expected refresh")?;
    assert_eq!(poll, QuestLogQuery::ListOnly);
    link.quest_request(&poll);
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 3,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        server_sequence: 3,
        payload: encode_quest_log(&QuestLog { map_marks: Vec::new(), view: Some(QuestLogView::List(list)),
            tracked: vec![],
        })
        .map_err(|e| format!("{e:?}"))?,
    });
    let retry = oteryn_client_ui::quest_log::tracker_query(
        &mut mailbox::lock(&outbox.0).quest,
        retry_at + std::time::Duration::from_secs(1),
    )
    .ok_or("Expected retry after refresh")?;
    assert_eq!(retry, expected);
    link.quest_request(&retry);
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("Expected retried command".into());
    };
    assert_eq!(
        oteryn_client_runtime::quest_log::decode_quest_log_query(&payload),
        Ok(expected)
    );
    assert!(link.quest_panel().state.log.tracked.is_empty());
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 4,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        server_sequence: 4,
        payload: vec![],
    });
    // Both authoritative receipts can arrive between native UI iterations.
    for (base, tracked) in [
        (
            42,
            vec![QuestLine {
                quest_index: 2,
                completed: false,
                missions: vec![],
            }],
        ),
        (43, vec![]),
    ] {
        outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence: base + 1,
            base_revision: base,
            new_revision: base + 1,
            value: QuestLog { map_marks: Vec::new(), view: visible.view.clone(),
                tracked,
            },
        })]);
    }
    link.quest_request(&QuestLogQuery::ListOnly);
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 5,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        server_sequence: 7,
        payload: encode_quest_log(&QuestLog { map_marks: Vec::new(), view: Some(QuestLogView::List(
                (1..=3)
                    .map(|quest_index| QuestListEntry {
                        quest_index,
                        completed: false,
                    })
                    .collect(),
            )),
            tracked: vec![],
        })
        .map_err(|e| format!("{e:?}"))?,
    });
    assert_eq!(
        oteryn_client_ui::quest_log::tracker_query(
            &mut mailbox::lock(&outbox.0).quest,
            retry_at + std::time::Duration::from_secs(2)
        ),
        Some(QuestLogQuery::Track {
            quest_indexes: vec![3]
        })
    );
    Ok(())
}

#[test]
fn standalone_tracker_chord_keeps_quest_log_closed_and_uses_session_query() -> Result<(), String> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = play_channel();
    mailbox::lock(&outbox.0).quest.state.selected = true;
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(20).map_err(|e| format!("{e:?}"))?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE
            .with(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
        repeat: false,
    };
    assert!(link.quest_input(&[event]));
    let p = link.quest_panel();
    assert!(p.tracker_open);
    assert!(!p.open);
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("missing quest query".into());
    };
    assert_eq!(
        oteryn_client_runtime::quest_log::decode_quest_log_query(&payload),
        Ok(oteryn_client_runtime::quest_log::QuestLogQuery::ListOnly)
    );
    Ok(())
}

#[path = "tracker_filters.rs"]
mod tracker_filters;

#[path = "../native.rs"]
mod native_projection;

#[cfg(bevy_shell)]
#[test]
fn disabling_auto_add_discards_discoveries_for_both_trackers() -> Result<(), Box<dyn std::error::Error>> {
    use mailbox::lock;
    use oteryn_client_runtime::quest_log::{QuestLine, QuestMission};
    use oteryn_client_runtime::quest_log::{QuestLogQuery, decode_quest_log_query};
    for mission_tracking in [false, true] {
        let (link, mut commands, outbox) = play_channel();
        let mut mailbox = lock(&outbox.0);
        let quest = &mut mailbox.quest;
        quest.state.selected = true;
        quest.state.mission_tracking = mission_tracking;
        quest.tracker_open = true;
        let limit = if mission_tracking { 5 } else { 10 };
        quest.state.log.tracked = (1..=limit)
            .map(|quest_index| QuestLine {
                quest_index,
                completed: false,
                missions: vec![QuestMission {
                    mission_index: 1,
                    name: "Mission".into(),
                    text: String::new(),
                    done: false,
                }],
            })
            .collect();
        quest.mission_tracking_cap = Some(5);
        quest.mission_tracking_cap_observed = Some(std::time::Instant::now());
        quest.tracker.observe(&[]);
        drop(mailbox);
        link.quest_toggle_tracker_automation(false);
        let mut mailbox = lock(&outbox.0);
        let quest = &mut mailbox.quest;
        quest.state.list = vec![QuestListEntry {
            quest_index: limit + 1,
            completed: false,
        }];
        quest.tracker.observe(&quest.state.list);
        drop(mailbox);

        link.quest_toggle_tracker_automation(false);
        lock(&outbox.0).quest.state.log.tracked.pop();
        link.quest_tracker_tick(std::time::Instant::now());
        assert!(commands.try_recv().is_err());
        link.quest_toggle_tracker_automation(false);
        link.quest_tracker_tick(std::time::Instant::now());
        let PlayCommand::QuestLog(payload) = commands.try_recv()? else {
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
fn native_manual_tracking_uses_observed_allowance_and_submits_when_unknown()
-> Result<(), Box<dyn std::error::Error>> {
    use mailbox::lock;
    use oteryn_client_runtime::quest_log::{
        COMMAND_TYPE_QUEST_MISSION_TRACK, MAX_FREE_TRACKED_MISSIONS, MAX_PREMIUM_TRACKED_MISSIONS,
        QuestLine, QuestMission, QuestRefusal, TrackedMission, decode_quest_mission_track,
        encode_quest_log_missions,
    };

    for (observed, limit) in [
        (None, MAX_FREE_TRACKED_MISSIONS),
        (Some(MAX_FREE_TRACKED_MISSIONS), MAX_FREE_TRACKED_MISSIONS),
        (
            Some(MAX_PREMIUM_TRACKED_MISSIONS),
            MAX_PREMIUM_TRACKED_MISSIONS,
        ),
    ] {
        let line = |quest_index| QuestLine {
            quest_index,
            completed: false,
            missions: vec![QuestMission {
                mission_index: 1,
                name: "Mission".into(),
                text: String::new(),
                done: false,
            }],
        };
        let candidate = limit as u32 + 1;
        let log = QuestLog {
            tracked: (1..candidate).map(line).collect(),
            view: Some(QuestLogView::Line(line(candidate))),
            ..QuestLog::default()
        };
        let snapshot = GatedSnapshot {
            domain_id: 16,
            snapshot_type: 1,
            revision: 1,
            payload: encode_quest_log_missions(&log).map_err(|error| format!("{error:?}"))?,
        };
        let state = QuestState::from_snapshot(&[16, 577], Some(&snapshot))
            .map_err(|error| format!("{error:?}"))?;
        let (link, mut commands, outbox) = play_channel();
        outbox.quest_initialize(state);
        link.quest_set_open(true);
        assert!(link.quest_select_mission(candidate, 1));
        {
            let mut mailbox = lock(&outbox.0);
            mailbox.quest.mission_tracking_cap = observed;
            mailbox.quest.mission_tracking_cap_observed =
                observed.map(|_| std::time::Instant::now());
        }
        assert_eq!(link.quest_panel().mission_tracking_cap, observed);
        let queued = link.quest_toggle_tracking(Some(candidate), Some(1));
        assert_eq!(link.quest_panel().state.log.tracked, log.tracked);
        if let Some(cap) = observed {
            assert!(!queued);
            assert!(commands.try_recv().is_err());
            assert_eq!(
                link.quest_panel().state.refusal,
                Some(QuestRefusal::TrackingCapReached { cap: cap as u32 })
            );
            continue;
        }
        assert!(queued);
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected a mission replacement".into());
        };
        assert_eq!(command.kind, COMMAND_TYPE_QUEST_MISSION_TRACK);
        assert_eq!(
            decode_quest_mission_track(&command.payload),
            Ok((1..=candidate)
                .map(|quest_index| TrackedMission {
                    quest_index,
                    mission_index: 1,
                })
                .collect())
        );
    }
    Ok(())
}

#[test]
fn native_auto_add_submits_sixth_mission_when_allowance_is_unknown()
-> Result<(), Box<dyn std::error::Error>> {
    native_automation_with_unknown_allowance(false)
}

#[test]
fn native_auto_remove_submits_remaining_six_missions_when_allowance_is_unknown()
-> Result<(), Box<dyn std::error::Error>> {
    native_automation_with_unknown_allowance(true)
}

fn native_automation_with_unknown_allowance(
    auto_remove: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use mailbox::lock;
    use oteryn_client_runtime::quest_log::{
        COMMAND_TYPE_QUEST_MISSION_TRACK, MAX_FREE_TRACKED_MISSIONS, QuestLine, QuestMission,
        TrackedMission, decode_quest_mission_track,
    };

    let free = MAX_FREE_TRACKED_MISSIONS as u32;
    let (link, mut commands, outbox) = play_channel();
    {
        let mut mailbox = lock(&outbox.0);
        let quest = &mut mailbox.quest;
        quest.state.selected = true;
        quest.state.mission_tracking = true;
        let count = if auto_remove { free + 2 } else { free };
        quest.state.log.tracked = (1..=count)
            .map(|quest_index| QuestLine {
                quest_index,
                completed: auto_remove && quest_index == count,
                missions: vec![QuestMission {
                    mission_index: 1,
                    name: "Mission".into(),
                    text: String::new(),
                    done: auto_remove && quest_index == count,
                }],
            })
            .collect();
        quest.tracker.auto_remove = auto_remove;
        quest.tracker.auto_add = !auto_remove;
        quest.tracker.observe(&[]);
        if !auto_remove {
            quest.tracker.observe(&[QuestListEntry {
                quest_index: free + 1,
                completed: false,
            }]);
            quest.tracker.observe_candidate(
                free + 1,
                Some(TrackedMission {
                    quest_index: free + 1,
                    mission_index: 1,
                }),
            );
        }
    }
    assert_eq!(link.quest_panel().mission_tracking_cap, None);
    link.quest_tracker_tick(std::time::Instant::now());
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err(format!("expected mission replacement with auto_remove={auto_remove}").into());
    };
    assert_eq!(command.kind, COMMAND_TYPE_QUEST_MISSION_TRACK);
    assert_eq!(
        decode_quest_mission_track(&command.payload),
        Ok((1..=free + 1)
            .map(|quest_index| TrackedMission {
                quest_index,
                mission_index: 1,
            })
            .collect())
    );
    Ok(())
}
