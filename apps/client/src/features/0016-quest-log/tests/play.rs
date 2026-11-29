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
fn tracker_automation_sends_mission_replacements_and_displays_cap_refusal() -> Result<(), String> {
    use oteryn_client_runtime::quest_log::{
        COMMAND_TYPE_QUEST_MISSION_TRACK, MAX_FREE_TRACKED_MISSIONS, QuestLine, QuestMission,
        QuestMissionTrackRefusal, QuestRefusal, TrackedMission, decode_quest_mission_track,
    };
    let (link, mut commands, outbox) = play_channel();
    let quest_index = 13;
    let mission_index = 7;
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        let panel = &mut mailbox.quest;
        panel.state.selected = true;
        panel.state.mission_tracking = true;
        panel.tracker.auto_add = true;
        panel.tracker.observe(&[]);
        panel.tracker.observe(&[QuestListEntry { quest_index, completed: false }]);
        panel.state.log.view = Some(QuestLogView::Line(QuestLine {
            quest_index,
            completed: false,
            missions: vec![QuestMission {
                mission_index,
                name: "New mission".into(),
                text: String::new(),
                done: false,
            }],
        }));
    }
    link.quest_tracker_tick(std::time::Instant::now());
    let PlayCommand::Feature(command) = commands.try_recv().map_err(|error| error.to_string())? else {
        return Err("automatic tracking must use the mission command".into());
    };
    assert_eq!(command.kind, COMMAND_TYPE_QUEST_MISSION_TRACK);
    assert_eq!(decode_quest_mission_track(&command.payload), Ok(vec![TrackedMission { quest_index, mission_index }]));
    let cap = MAX_FREE_TRACKED_MISSIONS as u32;
    outbox.quest_tracking_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Rejected,
        payload: QuestMissionTrackRefusal::TrackingCapReached { cap }.encode(),
    });
    let panel = link.quest_panel();
    assert!(!panel.tracking_pending());
    assert_eq!(panel.state.refusal, Some(QuestRefusal::TrackingCapReached { cap }));
    assert_eq!(panel.mission_tracking_cap, Some(MAX_FREE_TRACKED_MISSIONS));
    assert!(oteryn_client_ui::quest_log::tracker_text(&panel).contains("Tracking limit reached (5 missions)"));
    assert!(panel.state.log.tracked.is_empty());
    Ok(())
}
