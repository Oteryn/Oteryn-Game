//! The quest tracker's two automatic settings, followed over a real session.
use super::{super::tracker, App, Entity};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use oteryn_session::{
    quest_log::{
        CAPABILITY_QUEST_LOG_V1, CAPABILITY_QUEST_MISSION_TRACKING_V1,
        COMMAND_TYPE_QUEST_LOG_QUERY, COMMAND_TYPE_QUEST_MISSION_TRACK, DELTA_TYPE_QUEST_LOG_V1,
        QuestLine, QuestListEntry, QuestLog, QuestLogQuery, QuestLogView, QuestMission,
        SNAPSHOT_TYPE_QUEST_LOG_V1, STATE_DOMAIN_QUEST_LOG, TrackedMission, decode_quest_log_query,
        encode_quest_log, encode_quest_log_missions, encode_quest_log_query,
        encode_quest_mission_track,
    },
    test_support::wire::DomainSnapshot,
};

/// The quest whose mission the player had tracked by hand before.
const OLD: u32 = 7;
/// Two quests the player starts while the tracker is open.
const REFUSED: u32 = 12;
const NEW: u32 = 13;

fn menu_button(app: &mut App) -> Option<Entity> {
    super::tracker_control(app, tracker::Control::Menu)
}

fn name(quest: u32) -> &'static str {
    match quest {
        OLD => "Find the guide",
        REFUSED => "Cross the bridge",
        _ => "Feed the bear",
    }
}

/// The domain with the first mission of these quests in the tracker.
fn tracked(quests: &[u32], done: bool) -> Result<Vec<u8>, String> {
    encode_quest_log_missions(&QuestLog {
        view: None,
        tracked: quests
            .iter()
            .map(|quest| QuestLine {
                quest_index: *quest,
                completed: false,
                missions: vec![QuestMission {
                    mission_index: 1,
                    name: name(*quest).into(),
                    text: String::new(),
                    done,
                }],
            })
            .collect(),
        map_marks: Vec::new(),
    })
    .map_err(fault)
}

/// The reply to a request for the list alone.
fn list(quests: &[u32]) -> Result<Answer, String> {
    encode_quest_log(&QuestLog {
        view: Some(QuestLogView::List(
            quests
                .iter()
                .map(|quest| QuestListEntry {
                    quest_index: *quest,
                    completed: false,
                })
                .collect(),
        )),
        ..QuestLog::default()
    })
    .map(Answer::accept)
    .map_err(fault)
}

fn missions(quests: &[u32]) -> Result<Vec<u8>, String> {
    let pairs: Vec<_> = quests
        .iter()
        .map(|quest| TrackedMission {
            quest_index: *quest,
            mission_index: 1,
        })
        .collect();
    encode_quest_mission_track(&pairs).map_err(fault)
}

/// `list_only`, `first_unfinished_mission` and `track_missions` of `dispatch-quests`,
/// `connection/quest_log.rs`. The second list has two more quests; the first change of the
/// tracked missions is refused.
fn server(kind: u32, payload: &[u8], lists: &mut u8, changes: &mut u8) -> Result<Answer, String> {
    match kind {
        COMMAND_TYPE_QUEST_LOG_QUERY => match decode_quest_log_query(payload).map_err(fault)? {
            QuestLogQuery::ListOnly => {
                *lists = lists.saturating_add(1);
                if *lists == 1 {
                    list(&[OLD])
                } else {
                    list(&[OLD, REFUSED, NEW])
                }
            }
            QuestLogQuery::FirstUnfinishedMission { quest_index } => {
                missions(&[quest_index]).map(Answer::accept)
            }
            other => Err(fault(other)),
        },
        COMMAND_TYPE_QUEST_MISSION_TRACK => {
            *changes += 1;
            let change = |base, quests: &[u32], done| {
                tracked(quests, done).map(|payload| {
                    Answer::change(
                        STATE_DOMAIN_QUEST_LOG,
                        base,
                        DELTA_TYPE_QUEST_LOG_V1,
                        payload,
                    )
                })
            };
            match *changes {
                1 => Ok(Answer::reject(Vec::new())),
                2 => change(1, &[OLD, NEW], false),
                3 => change(3, &[OLD], true),
                _ => Err("one more change of the tracked missions".into()),
            }
        }
        _ => Ok(Answer::reject(Vec::new())),
    }
}

/// The next query that is no request for the list. The list is asked for every five seconds.
fn lookup(played: &mut Played) -> TestResult<Vec<u8>> {
    let list = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(fault)?;
    for _ in 0..6 {
        // The deadline of one wait can pass just before the next request.
        if let Ok(payload) = played.sent(COMMAND_TYPE_QUEST_LOG_QUERY)
            && payload != list
        {
            return Ok(payload);
        }
    }
    Err("no query but for the list".into())
}

fn first_unfinished(quest_index: u32) -> Result<Vec<u8>, String> {
    encode_quest_log_query(&QuestLogQuery::FirstUnfinishedMission { quest_index }).map_err(fault)
}

#[test]
fn a_new_quest_enters_the_tracker_by_itself_and_leaves_it_when_done() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let (mut lists, mut changes) = (0, 0);
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_QUEST_LOG_V1,
                    CAPABILITY_QUEST_MISSION_TRACKING_V1,
                ],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_QUEST_LOG,
                    revision: 1,
                    snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
                    payload: &tracked(&[OLD], false)?,
                }],
                move |kind, payload| server(kind, payload, &mut lists, &mut changes),
            )?;
            let shows = |texts: &[String], quest| texts.iter().any(|text| text == name(quest));
            played.open("tibia.quest_tracker")?;
            played.texts("the mission tracked by hand", |texts| shows(texts, OLD))?;
            for option in ["Auto-track new quests", "Auto-untrack completed quests"] {
                played.client.click("the tracker menu", menu_button)?;
                played.client.choose(&format!("{option}: Off"))?;
            }
            played.client.click("the tracker menu", menu_button)?;
            played.reads("Auto-track new quests: On")?;
            played.reads("Auto-untrack completed quests: On")?;

            // The quests known from the first list stay as the player left them: the first
            // lookup is for a quest that came later.
            assert_eq!(lookup(&mut played)?, first_unfinished(REFUSED)?);
            assert_eq!(
                played.sent(COMMAND_TYPE_QUEST_MISSION_TRACK)?,
                missions(&[OLD, REFUSED])?
            );
            // The refused quest is left alone; the next one follows.
            assert_eq!(lookup(&mut played)?, first_unfinished(NEW)?);
            assert_eq!(
                played.sent(COMMAND_TYPE_QUEST_MISSION_TRACK)?,
                missions(&[OLD, NEW])?
            );
            played.texts("the new mission", |texts| {
                shows(texts, OLD) && shows(texts, NEW) && !shows(texts, REFUSED)
            })?;

            // Both missions are done: only the one the tracker added goes.
            played.push(
                STATE_DOMAIN_QUEST_LOG,
                2,
                DELTA_TYPE_QUEST_LOG_V1,
                tracked(&[OLD, NEW], true)?,
            )?;
            assert_eq!(
                played.sent(COMMAND_TYPE_QUEST_MISSION_TRACK)?,
                missions(&[OLD])?
            );
            played.texts("the mission tracked by hand alone", |texts| {
                shows(texts, OLD) && !shows(texts, NEW)
            })?;
            assert!(played.unread(COMMAND_TYPE_QUEST_MISSION_TRACK).is_empty());
        }
        Ok(())
    })
}
