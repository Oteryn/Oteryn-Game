use super::*;
use oteryn_client_runtime::quest_log::{
    CAPABILITY_QUEST_LOG_V1, CAPABILITY_QUEST_MISSION_TRACKING_V1, QuestLine, QuestLogQuery,
    QuestMission, SNAPSHOT_TYPE_QUEST_LOG_V1, STATE_DOMAIN_QUEST_LOG, decode_quest_log_query,
};
use oteryn_client_ui::quest_log::{panel_text, quest_row_query, quest_rows, tracker_query};
use std::time::{Duration, Instant};

#[test]
fn paradox_tower_journal_appears_during_another_quest_and_shows_completion() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for capabilities in [
                [CAPABILITY_QUEST_LOG_V1].as_slice(),
                &[
                    CAPABILITY_QUEST_LOG_V1,
                    CAPABILITY_QUEST_MISSION_TRACKING_V1,
                ],
            ] {
                paradox_tower_journal(capabilities)?;
            }
            Ok(())
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "Paradox Tower journal scenario panicked".to_owned())?
}

fn paradox_tower_journal(capabilities: &[u32]) -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    // The peer assigns quest indices. Mission indices follow the source journal order.
    let (threatened_dreams, paradox_tower) = (1, 2);
    let animal_entry = QuestListEntry {
        quest_index: threatened_dreams,
        completed: false,
    };
    let list_payload = |entries| {
        encode_quest_log(&QuestLog {
            view: Some(QuestLogView::List(entries)),
            ..QuestLog::default()
        })
        .map_err(|error| format!("{error:?}"))
    };
    let snapshot = GatedSnapshot {
        domain_id: STATE_DOMAIN_QUEST_LOG,
        snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
        revision: 0,
        payload: list_payload(vec![animal_entry])?,
    };
    outbox.quest_initialize(
        QuestState::from_snapshot(capabilities, Some(&snapshot))
            .map_err(|error| format!("{error:?}"))?,
    );
    let push_line = |base, line| {
        outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence: base + 2,
            base_revision: base,
            new_revision: base + 1,
            value: QuestLog {
                view: Some(QuestLogView::Line(line)),
                ..QuestLog::default()
            },
        })]);
    };
    let accepted = |command_id, payload| {
        outbox.quest_result(&oteryn_session::GatedCommandResult {
            command_id,
            status: oteryn_client_runtime::CommandStatus::Accepted,
            server_sequence: command_id + 1,
            payload,
        });
    };
    let mut request = |query| {
        // The player takes longer than the server's second between two requests.
        mailbox::lock(&outbox.0).quest_reply_before = None;
        link.quest_request(&query);
        let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
            return Err("expected a quest command".to_owned());
        };
        assert_eq!(decode_quest_log_query(&payload), Ok(query));
        Ok(())
    };

    link.quest_set_open(true);
    let now = Instant::now();
    assert_eq!(
        tracker_query(&mut mailbox::lock(&outbox.0).quest, now),
        None
    );
    request(QuestLogQuery::Quest {
        quest_index: threatened_dreams,
    })?;
    push_line(
        0,
        QuestLine {
            quest_index: threatened_dreams,
            completed: false,
            missions: vec![QuestMission {
                mission_index: 0,
                name: "Troubled Animals".into(),
                text: "You met the talking white deer Alkestios. It turned out he is actually a fae - and needs help. Search out a poacher camp north of the Green Claw Swamps and keep the poachers from hunting white deers.".into(),
                done: false,
            }],
        },
    );
    accepted(1, Vec::new());
    let open_line = link.quest_panel();
    assert!(panel_text(&open_line).contains("Alkestios"));
    let refresh_at = Instant::now() + Duration::from_secs(5);
    let refresh = tracker_query(&mut mailbox::lock(&outbox.0).quest, refresh_at)
        .ok_or("Paradox Tower cannot appear while another quest line is open")?;
    assert_eq!(refresh, QuestLogQuery::ListOnly);
    request(refresh)?;
    let painted = link.quest_panel();
    let refreshed_row = quest_row_query(&painted, &[threatened_dreams], 0)
        .ok_or("existing row must remain selectable during refresh")?;
    // The click during the refresh waits for its reply instead of reporting a busy log.
    assert!(link.quest_request(&refreshed_row));
    assert_eq!(
        mailbox::lock(&outbox.0).quest.wished_quest,
        Some(threatened_dreams)
    );
    assert!(!panel_text(&link.quest_panel()).contains("Quest log busy"));
    accepted(
        2,
        list_payload(vec![
            animal_entry,
            QuestListEntry {
                quest_index: paradox_tower,
                completed: false,
            },
        ])?,
    );
    let panel = link.quest_panel();
    assert_eq!(panel.state.revision, open_line.state.revision);
    assert_eq!(panel_text(&panel), panel_text(&open_line));
    assert_eq!(
        tracker_query(&mut mailbox::lock(&outbox.0).quest, refresh_at),
        None
    );
    let rows: Vec<_> = quest_rows(&panel)
        .into_iter()
        .map(|row| row.quest_index)
        .collect();
    let row = rows
        .iter()
        .position(|&id| id == paradox_tower)
        .ok_or("missing Paradox Tower row")?;
    request(quest_row_query(&panel, &rows, row).ok_or("Paradox Tower row is not selectable")?)?;

    let hugo = |text: &str, done| QuestMission {
        mission_index: 0,
        name: "The Feared Hugo".into(),
        text: text.into(),
        done,
    };
    let tower_line = |missions, completed| QuestLine {
        quest_index: paradox_tower,
        completed,
        missions,
    };
    let entry = "Oldrak told you that the fearsome Hugo was accidentally created by the mage Yenny the Gentle. Try to find out more about this.";
    push_line(1, tower_line(vec![hugo(entry, false)], false));
    accepted(3, Vec::new());
    assert!(panel_text(&link.quest_panel()).contains(entry));

    let progress = "Zoltan told you about Crunor's Caress, a druid order originating from Carlin. Try to find out more about this.";
    push_line(2, tower_line(vec![hugo(progress, false)], false));
    assert!(panel_text(&link.quest_panel()).contains(progress));

    let math = "You learnt Mathemagics. Everything is based on the simple fact that 1+1=1.";
    push_line(
        3,
        tower_line(
            vec![
                hugo(
                    "Lubo told you about a magical experiment that went wrong and created a demonbunny. Someone might be interested in this...",
                    true,
                ),
                QuestMission {
                    mission_index: 1,
                    name: "Favorite colour: Green".into(),
                    text: "Favorite colour is the green.".into(),
                    done: true,
                },
                QuestMission {
                    mission_index: 2,
                    name: "The Secret of Mathemagics".into(),
                    text: math.into(),
                    done: true,
                },
            ],
            true,
        ),
    );
    assert!(link.quest_select_mission(paradox_tower, 2));
    let panel = link.quest_panel();
    let text = panel_text(&panel);
    assert!(text.contains("The Feared Hugo (completed)"));
    assert!(text.contains("Favorite colour: Green (completed)"));
    assert!(text.contains("The Secret of Mathemagics (completed)"));
    assert!(text.contains(math));
    assert!(
        quest_rows(&panel)
            .iter()
            .any(|row| row.quest_index == paradox_tower && row.completed)
    );
    assert_eq!(panel.state.refusal, None);

    assert_eq!(panel.mission, Some(2));
    let mission = |mission_index| QuestMission {
        mission_index,
        name: "Troubled Animals".into(),
        text: "Alkestios waits.".into(),
        done: false,
    };
    push_line(
        4,
        QuestLine {
            quest_index: threatened_dreams,
            completed: false,
            missions: vec![mission(0), mission(1), mission(2)],
        },
    );
    assert_eq!(
        link.quest_panel().mission,
        Some(0),
        "another quest opens with its own first mission"
    );
    Ok(())
}
