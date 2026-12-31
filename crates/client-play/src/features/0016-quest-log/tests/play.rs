use super::*;
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::quest_log::{
    QuestListEntry, QuestLog, QuestLogView, QuestState, encode_quest_log,
};
use oteryn_session::GatedSnapshot;

#[path = "journeys.rs"]
mod journeys;
#[path = "journey_finales.rs"]
mod journey_finales;

#[path = "legacy_lookup.rs"]
mod legacy_lookup;

#[path = "list_options.rs"]
mod list_options;

#[path = "mission_allowance.rs"]
mod mission_allowance;

#[path = "snapshot.rs"]
mod snapshot;

#[test]
fn completion_before_delayed_progress_keeps_quest_final_and_notices_once() {
    // audit row L13-319
    use oteryn_client_runtime::quest_log::{QuestLine, QuestMission};
    let (link, _commands, outbox) = play_channel();
    let log = |completed, text: &str| QuestLog { map_marks: vec![], view: Some(QuestLogView::Line(QuestLine {
        quest_index: 7, completed,
        missions: vec![QuestMission { mission_index: 1, name: "Trial".into(), text: text.into(), done: completed }],
    })), tracked: vec![] };
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.quest.state.selected = true;
        mailbox.quest.state.revision = Some(0);
        mailbox.quest.state.log = log(false, "started");
        mailbox.quest.state.list = vec![QuestListEntry { quest_index: 7, completed: false }];
        mailbox.quest.tracker.auto_add = true;
    }
    outbox.push(vec![SessionEvent::QuestLog(AppliedDelta { server_sequence: 2, base_revision: 0,
        new_revision: 2, value: log(true, "complete") })]);
    outbox.push(vec![SessionEvent::QuestLog(AppliedDelta { server_sequence: 1, base_revision: 0,
        new_revision: 1, value: log(false, "halfway") })]);
    let panel = link.quest_panel();
    assert_eq!(panel.state.revision, Some(2));
    assert!(matches!(&panel.state.log.view, Some(QuestLogView::Line(line)) if line.completed && line.missions[0].text == "complete"));
    #[cfg(bevy_shell)]
    assert_eq!(mailbox::lock(&outbox.0).achievement_banners.len(), 1);
}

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
    // The poll goes two seconds later.
    mailbox::lock(&outbox.0).quest_reply_before = None;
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
    mailbox::lock(&outbox.0).quest_reply_before = None;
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
    mailbox::lock(&outbox.0).quest_reply_before = None;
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

#[test]
fn empty_mission_tracking_refusal_does_not_imply_a_tracker_limit() {
    use oteryn_client_runtime::quest_log::{MAX_FREE_TRACKED_MISSIONS, QuestLine, QuestMission};
    let (link, mut commands, outbox) = play_channel();
    let mission = |mission_index| QuestMission {
        mission_index,
        name: format!("Mission {mission_index}"),
        text: "Objective".into(),
        done: false,
    };
    let new_mission = MAX_FREE_TRACKED_MISSIONS as u32 + 1;
    let tracked = QuestLine {
        quest_index: 1,
        completed: false,
        missions: (1..new_mission).map(mission).collect(),
    };
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        let panel = &mut mailbox.quest;
        panel.state.selected = true;
        panel.state.mission_tracking = true;
        panel.state.log.tracked.push(tracked.clone());
        panel.state.log.view = Some(QuestLogView::Line(QuestLine {
            quest_index: 1,
            completed: false,
            missions: vec![mission(new_mission)],
        }));
        panel.mission = Some(new_mission);
    }

    assert!(link.quest_toggle_tracking());
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        status: oteryn_client_runtime::CommandStatus::Rejected,
        server_sequence: 1,
        payload: Vec::new(),
    });
    let panel = link.quest_panel();
    assert_eq!(panel.state.log.tracked, [tracked]);
    assert!(panel.pending_missions.is_none());
    assert!(oteryn_client_ui::quest_log::panel_text(&panel)
        .contains("Quest request refused; refresh the list"));
}

#[test]
fn background_tracker_poll_preserves_cap_refusal() -> Result<(), String> {
    use oteryn_client_runtime::quest_log::{QuestLogQuery, QuestRefusal};
    let (link, _commands, outbox) = play_channel();
    for automatic in [true, false] {
        {
            let mut mailbox = mailbox::lock(&outbox.0);
            mailbox.quest_pending = true;
            mailbox.quest_automatic_pending = automatic;
            mailbox.quest.pending_query = Some(QuestLogQuery::ListOnly);
            mailbox.quest.state.refusal = Some(QuestRefusal::LimitExceeded);
        }
        let list = vec![QuestListEntry { quest_index: 73, completed: false }];
        let payload = encode_quest_log(&QuestLog {
            view: Some(QuestLogView::List(list.clone())),
            ..QuestLog::default()
        }).map_err(|error| format!("{error:?}"))?;
        outbox.quest_result(&oteryn_session::GatedCommandResult {
            command_id: 1, server_sequence: 1,
            status: oteryn_client_runtime::CommandStatus::Accepted, payload,
        });
        let panel = link.quest_panel();
        assert_eq!(panel.state.list, list);
        assert_eq!(panel.state.refusal, automatic.then_some(QuestRefusal::LimitExceeded));
    }
    Ok(())
}

#[test]
fn step_into_the_light_shows_the_completed_guardian_trial_in_the_native_quest_panel()
-> Result<(), String> {
    use oteryn_client_runtime::quest_log::{QuestLine, QuestLogQuery, QuestMission, decode_quest_log};
    let (link, mut commands, outbox) = play_channel();
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        let state = &mut mailbox.quest.state;
        state.selected = true;
        state.revision = Some(0);
        state.list = vec![QuestListEntry { quest_index: 7, completed: false }];
    }
    let query = oteryn_client_ui::quest_log::quest_row_query(&link.quest_panel(), &[7], 0)
        .ok_or("Step into the Light quest row")?;
    assert_eq!(query, QuestLogQuery::Quest { quest_index: 7 });
    link.quest_request(&query);
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("expected the native quest request".into());
    };
    assert_eq!(oteryn_client_runtime::quest_log::decode_quest_log_query(&payload), Ok(query));
    let update = QuestLog {
        map_marks: Vec::new(),
        view: Some(QuestLogView::Line(QuestLine {
            quest_index: 7,
            completed: false,
            missions: vec![QuestMission {
                mission_index: 5,
                name: "Step into the Light".into(),
                text: "The north portal has opened the way to Phosphorus.".into(),
                done: true,
            }],
        })),
        tracked: Vec::new(),
    };
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        server_sequence: 1,
        payload: Vec::new(),
    });
    let payload = encode_quest_log(&update).map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
        server_sequence: 2,
        base_revision: 0,
        new_revision: 1,
        value: decode_quest_log(&payload).map_err(|error| format!("{error:?}"))?,
    })]);
    let panel = link.quest_panel();
    let line = panel.journal_line().ok_or("visible Thalassara journal")?;
    assert!(!line.completed);
    assert!(line.missions.iter().any(|mission| mission.done
        && mission.name == "Step into the Light" && mission.text.contains("Phosphorus")));
    let completion = QuestLog {
        map_marks: Vec::new(),
        tracked: Vec::new(),
        view: Some(QuestLogView::Line(QuestLine {
            quest_index: 7,
            completed: true,
            missions: vec![QuestMission {
                mission_index: 7,
                name: "Return to Wayland".into(),
                text: "Wayland opened the Fate Forge and the three boss shortcuts.".into(),
                done: true,
            }],
        })),
    };
    let payload = encode_quest_log(&completion).map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
        server_sequence: 3,
        base_revision: 1,
        new_revision: 2,
        value: decode_quest_log(&payload).map_err(|error| format!("{error:?}"))?,
    })]);
    let panel = link.quest_panel();
    let line = panel.journal_line().ok_or("visible Fate Forge journal")?;
    assert!(line.completed);
    assert!(line.missions.iter().any(|mission| mission.done
        && mission.name == "Return to Wayland"
        && mission.text.contains("Fate Forge")));
    Ok(())
}

#[test]
fn another_quest_opens_at_its_first_mission() -> Result<(), String> {
    use oteryn_client_runtime::quest_log::{QuestLine, QuestMission, decode_quest_log};
    let (link, _commands, outbox) = play_channel();
    {
        let state = &mut mailbox::lock(&outbox.0).quest.state;
        state.selected = true;
        state.revision = Some(0);
    }
    let show = |revision: u64, quest_index| -> Result<(), String> {
        let log = QuestLog {
            map_marks: Vec::new(),
            tracked: Vec::new(),
            view: Some(QuestLogView::Line(QuestLine {
                quest_index,
                completed: false,
                missions: [1, 2]
                    .map(|mission_index| QuestMission {
                        mission_index,
                        name: format!("Mission {mission_index}"),
                        text: "Objective".into(),
                        done: false,
                    })
                    .into(),
            })),
        };
        let payload = encode_quest_log(&log).map_err(|error| format!("{error:?}"))?;
        outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value: decode_quest_log(&payload).map_err(|error| format!("{error:?}"))?,
        })]);
        Ok(())
    };
    show(1, 7)?;
    assert!(link.quest_select_mission(7, 2));
    show(2, 7)?;
    assert_eq!(link.quest_panel().mission, Some(2));
    show(3, 8)?;
    assert_eq!(link.quest_panel().mission, Some(1));
    Ok(())
}

#[test]
fn a_reply_clears_the_busy_notice() {
    let (_link, _commands, outbox) = play_channel();
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.quest_pending = true;
        mailbox.quest.request_busy = true;
    }
    outbox.quest_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_client_runtime::CommandStatus::Accepted,
        payload: vec![],
    });
    assert!(!mailbox::lock(&outbox.0).quest.request_busy);
}
