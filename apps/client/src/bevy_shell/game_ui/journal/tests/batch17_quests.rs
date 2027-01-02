//! The quest log read by the player's mouse over a real session.
use super::Field;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use bevy::{prelude::*, ui::UiGlobalTransform};
use oteryn_client_runtime::quest_log::{
    QuestLine, QuestListEntry, QuestLog, QuestLogQuery, QuestLogView, QuestMission,
    decode_quest_log_query,
};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    quest_log::{
        CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, DELTA_TYPE_QUEST_LOG_V1,
        SNAPSHOT_TYPE_QUEST_LOG_V1, STATE_DOMAIN_QUEST_LOG, encode_quest_log,
        encode_quest_log_query,
    },
};

/// A mission's name and journal text.
type Mission = (&'static str, &'static str);

/// Quests with the same mission indexes, so that only the right pair has the right text.
static QUESTS: [(u32, [Mission; 2]); 2] = [
    (
        7,
        [
            ("The old bridge", "Ask the ferryman about the bridge."),
            ("The toll", "Bring the ferryman ten coins."),
        ],
    ),
    (
        12,
        [
            ("The broken seal", "Look for the seal in the crypt."),
            ("The watchman", "Tell the watchman what you found."),
        ],
    ),
];
/// Listed, but the server refuses to read it, as it does for a query over its rate.
const REFUSED: u32 = 3;

/// `QuestLogState::query` in the quest dispatch's connection/quest_log.rs: an empty result, then
/// the whole domain, or an empty rejection.
fn quest_server(kind: u32, payload: &[u8], revision: &mut u64) -> Result<Answer, String> {
    if kind != COMMAND_TYPE_QUEST_LOG_QUERY {
        return Ok(Answer::reject(Vec::new()));
    }
    let view = match decode_quest_log_query(payload).map_err(fault)? {
        QuestLogQuery::List => QuestLogView::List(
            [(REFUSED, true), (7, false), (12, false)]
                .map(|(quest_index, completed)| QuestListEntry {
                    quest_index,
                    completed,
                })
                .into(),
        ),
        QuestLogQuery::Quest { quest_index } => {
            let Some((_, missions)) = QUESTS.iter().find(|(index, _)| *index == quest_index) else {
                return Ok(Answer::reject(Vec::new()));
            };
            QuestLogView::Line(QuestLine {
                quest_index,
                completed: false,
                missions: (0_u32..)
                    .zip(missions)
                    .map(|(mission_index, (name, text))| QuestMission {
                        mission_index,
                        name: (*name).into(),
                        text: (*text).into(),
                        done: false,
                    })
                    .collect(),
            })
        }
        query => return Err(format!("query {query:?}")),
    };
    let domain = encode_quest_log(&QuestLog {
        view: Some(view),
        ..QuestLog::default()
    })
    .map_err(fault)?;
    *revision += 1;
    Ok(Answer::change(
        STATE_DOMAIN_QUEST_LOG,
        *revision - 1,
        DELTA_TYPE_QUEST_LOG_V1,
        domain,
    ))
}

/// The quest log as the player opened it on this screen.
pub(super) fn opened(size: [u32; 2]) -> TestResult<Played> {
    let empty = encode_quest_log(&QuestLog::default()).map_err(fault)?;
    let mut revision = 1;
    let mut played = Played::new(
        size,
        &[6, CAPABILITY_QUEST_LOG_V1],
        &[DomainSnapshot {
            domain_id: STATE_DOMAIN_QUEST_LOG,
            revision,
            snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
            payload: &empty,
        }],
        move |kind, payload| quest_server(kind, payload, &mut revision),
    )?;
    played.open("shell.quests")?;
    asked(&mut played, &QuestLogQuery::List)?;
    played.press("Quest 7")?;
    entry(&mut played, QUESTS[0].1[0])?;
    Ok(played)
}

/// The next query of the player; the open log also reads its list again every five seconds.
fn asked(played: &mut Played, query: &QuestLogQuery) -> TestResult {
    let expected = encode_quest_log_query(query).map_err(fault)?;
    let refresh = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(fault)?;
    let mut sent = refresh.clone();
    while sent == refresh {
        sent = played.sent(COMMAND_TYPE_QUEST_LOG_QUERY)?;
    }
    assert_eq!(sent, expected);
    Ok(())
}

/// Exactly this journal entry is shown and no other mission's text.
fn entry(played: &mut Played, (name, text): Mission) -> TestResult {
    let shown = format!("{name}\n\n{text}");
    played.texts(&shown, |texts| {
        texts.contains(&shown)
            && QUESTS
                .iter()
                .flat_map(|(_, missions)| missions)
                .filter(|(_, other)| *other != text)
                .all(|(_, other)| !texts.iter().any(|shown| shown.contains(other)))
    })
}

#[test]
fn a_clicked_mission_shows_its_own_journal_entry() -> TestResult {
    scenario(|| {
        let empty = encode_quest_log(&QuestLog::default()).map_err(fault)?;
        for size in SIZES {
            let mut revision = 1;
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_QUEST_LOG_V1],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_QUEST_LOG,
                    revision,
                    snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
                    payload: &empty,
                }],
                move |kind, payload| quest_server(kind, payload, &mut revision),
            )?;
            played.open("shell.quests")?;
            asked(&mut played, &QuestLogQuery::List)?;
            for (quest_index, missions) in QUESTS {
                played.press(&format!("Quest {quest_index}"))?;
                asked(&mut played, &QuestLogQuery::Quest { quest_index })?;
                for mission in [missions[1], missions[0]] {
                    played.press(mission.0)?;
                    entry(&mut played, mission)?;
                }
            }
            played.press(&format!("Quest {REFUSED} (completed)"))?;
            asked(
                &mut played,
                &QuestLogQuery::Quest {
                    quest_index: REFUSED,
                },
            )?;
            played.reads("Quest request refused; refresh the list")?;
            entry(&mut played, QUESTS[1].1[0])?;
        }
        Ok(())
    })
}

/// Waits until exactly these quests are listed, from top to bottom.
fn listed(played: &mut Played, wanted: &[&str]) -> TestResult {
    const ALL: [&str; 3] = ["Quest 3 (completed)", "Quest 7", "Quest 12"];
    played.wait(&format!("the list {wanted:?}"), |app| {
        let mut rows: Vec<(f32, &str)> = ALL
            .iter()
            .filter_map(|caption| {
                let row = button_captioned(app, caption)?;
                let place = app.world().get::<UiGlobalTransform>(row)?;
                Some((place.translation.y, *caption))
            })
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.iter()
            .map(|(_, caption)| *caption)
            .eq(wanted.iter().copied())
    })
}

/// OTClient sorts the quests by name, offers the orders in a list and filters with each letter
/// (game_questlog.lua, `sortQuestList` and `onSearchTextChange`).
#[test]
fn the_quest_list_follows_each_letter_and_the_chosen_order() -> TestResult {
    scenario(|| {
        let empty = encode_quest_log(&QuestLog::default()).map_err(fault)?;
        for size in SIZES {
            let mut revision = 1;
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_QUEST_LOG_V1],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_QUEST_LOG,
                    revision,
                    snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
                    payload: &empty,
                }],
                move |kind, payload| quest_server(kind, payload, &mut revision),
            )?;
            played.open("shell.quests")?;
            asked(&mut played, &QuestLogQuery::List)?;
            listed(&mut played, &["Quest 12", "Quest 3 (completed)", "Quest 7"])?;
            played.press("Quest name A–Z")?;
            played.client.choose("Quest name Z–A")?;
            listed(&mut played, &["Quest 7", "Quest 3 (completed)", "Quest 12"])?;
            played.client.option_type(
                "the search",
                |app| {
                    let world = app.world_mut();
                    world
                        .query::<(Entity, &Field)>()
                        .iter(world)
                        .find_map(|(entity, field)| (*field == Field::Search).then_some(entity))
                },
                "12",
            )?;
            listed(&mut played, &["Quest 12"])?;
        }
        Ok(())
    })
}
