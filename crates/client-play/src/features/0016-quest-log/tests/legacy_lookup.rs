use super::*;
use oteryn_client_runtime::quest_log::{
    QuestLine, QuestLogQuery, QuestMission, TrackedMission, decode_quest_log_query,
    decode_quest_mission_track,
};
use oteryn_session::{CommandStatus, GatedCommandResult};
use std::time::{Duration, Instant};

fn line(quest_index: u32, mission_index: u32) -> QuestLogView {
    QuestLogView::Line(QuestLine {
        quest_index,
        completed: false,
        missions: vec![QuestMission {
            mission_index,
            name: format!("Mission {mission_index}"),
            text: "Objective".into(),
            done: false,
        }],
    })
}

fn exercise_legacy_restore(
    foreground: QuestLogView,
    restore: QuestLogQuery,
    retire_foreground: bool,
) -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let known = QuestListEntry {
        quest_index: 73,
        completed: false,
    };
    let discovered = QuestListEntry {
        quest_index: 19,
        completed: false,
    };
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        let panel = &mut mailbox.quest;
        panel.open = true;
        panel.state.selected = true;
        panel.state.mission_tracking = true;
        panel.state.revision = Some(1);
        panel.state.log.view = Some(foreground.clone());
        panel.state.list = vec![discovered, known];
        panel.tracker.set_auto_add(true);
        panel.tracker.observe(&panel.state.list[1..]);
        panel.tracker.observe(&panel.state.list);
    }
    let reply = |command_id, server_sequence, status| {
        outbox.quest_result(&GatedCommandResult {
            command_id,
            status,
            server_sequence,
            payload: vec![],
        });
    };
    let push_view = |base_revision, server_sequence, view| {
        outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence,
            base_revision,
            new_revision: base_revision + 1,
            value: QuestLog {
                view: Some(view),
                ..QuestLog::default()
            },
        })]);
    };
    let now = Instant::now();
    let request = |commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>, expected| {
        let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
            return Err::<(), String>(format!("missing quest query {expected:?}"));
        };
        assert_eq!(decode_quest_log_query(&payload), Ok(expected));
        Ok(())
    };
    link.quest_tracker_tick(now);
    request(
        &mut commands,
        QuestLogQuery::FirstUnfinishedMission { quest_index: 19 },
    )?;
    reply(1, 1, CommandStatus::Rejected);

    link.quest_tracker_tick(now + Duration::from_secs(2));
    request(&mut commands, QuestLogQuery::Quest { quest_index: 19 })?;
    reply(2, 2, CommandStatus::Rejected);
    link.quest_tracker_tick(now + Duration::from_secs(4));
    request(&mut commands, QuestLogQuery::Quest { quest_index: 19 })?;
    reply(3, 3, CommandStatus::Accepted);
    assert!(link.quest_panel().pending_query.is_some());
    assert!(commands.try_recv().is_err());

    push_view(1, 4, line(19, 1));
    push_view(2, 5, line(19, 2));
    assert_eq!(link.quest_panel().state.log.view, Some(foreground.clone()));
    link.quest_tracker_tick(now + Duration::from_secs(6));
    request(&mut commands, restore.clone())?;
    reply(4, 6, CommandStatus::Rejected);
    link.quest_tracker_tick(now + Duration::from_secs(8));
    request(&mut commands, restore)?;
    let after_restore = if retire_foreground {
        reply(5, 7, CommandStatus::Rejected);
        link.quest_tracker_tick(now + Duration::from_secs(10));
        request(&mut commands, QuestLogQuery::ListOnly)?;
        let list = QuestLogView::List(vec![QuestListEntry {
            quest_index: 19,
            completed: false,
        }]);
        let payload = encode_quest_log(&QuestLog {
            view: Some(list.clone()),
            ..QuestLog::default()
        })
        .map_err(|error| format!("{error:?}"))?;
        outbox.quest_result(&GatedCommandResult {
            command_id: 6,
            status: CommandStatus::Accepted,
            server_sequence: 8,
            payload,
        });
        assert_eq!(link.quest_panel().state.log.view, Some(list));
        assert!(link.quest_panel().mission.is_none());
        now + Duration::from_secs(12)
    } else {
        reply(5, 7, CommandStatus::Accepted);
        push_view(3, 8, foreground.clone());
        assert_eq!(link.quest_panel().state.log.view, Some(foreground));
        now + Duration::from_secs(10)
    };

    link.quest_tracker_tick(after_restore);
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("expected a replacement after restoring the foreground view".into());
    };
    assert_eq!(
        decode_quest_mission_track(&payload),
        Ok(vec![TrackedMission {
            quest_index: 19,
            mission_index: 2
        }])
    );
    Ok(())
}

#[test]
fn native_tracker_falls_back_on_legacy_peer_without_changing_selection() -> Result<(), String> {
    exercise_legacy_restore(line(73, 1), QuestLogQuery::Quest { quest_index: 73 }, false)
}

#[test]
fn native_tracker_restores_legacy_peer_list_before_tracking() -> Result<(), String> {
    exercise_legacy_restore(
        QuestLogView::List(vec![
            QuestListEntry {
                quest_index: 19,
                completed: false,
            },
            QuestListEntry {
                quest_index: 73,
                completed: false,
            },
        ]),
        QuestLogQuery::List,
        false,
    )
}

#[test]
fn native_tracker_resumes_after_permanently_rejected_foreground_restore() -> Result<(), String> {
    exercise_legacy_restore(line(73, 1), QuestLogQuery::Quest { quest_index: 73 }, true)
}
