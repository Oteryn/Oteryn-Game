//! A mission tracked with the mouse and followed in the tracker window of the whole client.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    ui::toolbar::grid::{ControlButton, Extra},
};
use oteryn_client_runtime::quest_log::encode_quest_log_missions;
use oteryn_session::{AppliedDelta, SessionEvent};

const QUEST: u32 = 73;
/// With these four, the player's fifth mission is the last one a free account may track.
const TRACKED: std::ops::RangeInclusive<u8> = 80..=83;
const OLD: &str = "Return to the island guide.";
const NEW: &str = "The guide sent you to the bridge.";

fn control(app: &mut App, wanted: impl Fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action.kind).then_some(entity))
}

fn journal_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &tracker::ButtonAction)>()
        .iter(world)
        .find_map(|(entity, action)| {
            matches!(action.kind, tracker::Control::Journal).then_some(entity)
        })
}

fn tracker_button(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &ControlButton)>()
        .iter(world)
        .find_map(|(entity, button)| {
            matches!(button, ControlButton::Extra(Extra::QuestTracker)).then_some(entity)
        })
}

fn tracked_row(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &tracker::ButtonAction)>()
        .iter(world)
        .find_map(|(entity, action)| {
            matches!(action.kind, tracker::Control::Mission(QUEST, 1)).then_some(entity)
        })
}

/// Every text of the tracker window.
fn tracker_texts(app: &mut App) -> Vec<String> {
    let Some(mut root) = journal_button(app) else {
        return Vec::new();
    };
    let world = app.world();
    while world.get::<tracker::Window>(root).is_none()
        && let Some(parent) = world.get::<ChildOf>(root)
    {
        root = parent.parent();
    }
    let mut open = vec![root];
    let mut texts = Vec::new();
    while let Some(entity) = open.pop() {
        texts.extend(world.get::<Text>(entity).map(|text| text.0.clone()));
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter());
        }
    }
    texts
}

fn mission(mission_index: u32, name: &str, text: &str) -> QuestMission {
    QuestMission {
        mission_index,
        name: name.into(),
        text: text.into(),
        done: false,
    }
}

fn line(quest_index: u32, missions: Vec<QuestMission>) -> QuestLine {
    QuestLine {
        quest_index,
        completed: false,
        missions,
    }
}

/// The open quest line with this text of its first mission, and the tracked missions.
fn log(text: &str, followed: bool) -> QuestLog {
    let mut tracked: Vec<_> = TRACKED
        .map(|quest| line(quest.into(), vec![mission(1, "Another mission", "")]))
        .collect();
    if followed {
        tracked.push(line(QUEST, vec![mission(1, "Find the guide", text)]));
    }
    QuestLog {
        view: Some(QuestLogView::Line(line(
            QUEST,
            vec![
                mission(1, "Find the guide", text),
                mission(2, "Cross the bridge", "Look for the bridge."),
            ],
        ))),
        tracked,
        map_marks: vec![],
    }
}

/// A `QuestMissionTrackV1` of these pairs of quest and mission.
fn track(pairs: &[(u8, u8)]) -> Vec<u8> {
    pairs
        .iter()
        .flat_map(|(quest, mission)| [0x0a, 4, 0x08, *quest, 0x10, *mission])
        .collect()
}

fn quests() -> Vec<QuestListEntry> {
    std::iter::once(73_u8)
        .chain(TRACKED)
        .map(|quest| QuestListEntry {
            quest_index: quest.into(),
            completed: false,
        })
        .collect()
}

/// Hears a request for the list alone and answers with every quest.
fn answer_list(client: &mut Client) -> TestResult {
    client.command("quest list", |command| match command {
        PlayCommand::QuestLog(payload) if payload == [0x22, 0] => Some(()),
        _ => None,
    })?;
    send_list(client)
}

fn send_list(client: &Client) -> TestResult {
    let payload = encode_quest_log_missions(&QuestLog {
        view: Some(QuestLogView::List(quests())),
        ..Default::default()
    })
    .map_err(|error| format!("{error:?}"))?;
    client.outbox.bevy_journal_quest_result(&result(payload));
    Ok(())
}

/// Selects the mission of the open quest, clicks Track once and returns the bytes sent.
///
/// The journal asks for the list again every five seconds. A click before that answer, or within
/// the second after it, is sent as soon as the server takes the next request.
fn click_track(client: &mut Client, mission: u32) -> TestResult<Vec<u8>> {
    client.option_press("the mission", |app| {
        control(
            app,
            |kind| matches!(kind, Kind::Mission(QUEST, found) if found == mission),
        )
    })?;
    client.option_press("Track", |app| {
        control(app, |kind| matches!(kind, Kind::Track))
    })?;
    tracking(client)
}

/// The next mission tracking sent, with every request for the list answered before it.
fn tracking(client: &mut Client) -> TestResult<Vec<u8>> {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while std::time::Instant::now() < end {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            match command {
                PlayCommand::QuestLog(payload) if payload == [0x22, 0] => send_list(client)?,
                PlayCommand::QuestLog(payload) => return Ok(payload),
                _ => {}
            }
        }
        std::thread::yield_now();
    }
    Err("no mission tracking command".into())
}

fn quest_delta(client: &Client, base_revision: u64, value: QuestLog) {
    client
        .outbox
        .push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence: base_revision,
            base_revision,
            new_revision: base_revision + 1,
            value,
        })]);
}

/// The server answers and pushes the log in
/// crates/gameplay/dispatch-quests/src/gameplay_transport/connection/quest_log.rs, and the
/// free account's limit there is a rejection with the cap.
#[test]
fn a_tracked_mission_shows_its_progress_in_place_of_the_old_text() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_journal_quest_state(QuestState {
                    mission_tracking: true,
                    log: log(OLD, false),
                    list: quests(),
                    ..quest_state()
                });
                Ok(())
            })?;
            client.click("the quest tracker button", tracker_button)?;
            answer_list(&mut client)?;
            // The journal leaves the spells, which share its window.
            client.link()?.spellbook_set_open(true);
            client.app.update();
            client.click_scrolled("Open quest journal", journal_button)?;
            assert!(!client.link()?.spellbook_window_open());
            answer_list(&mut client)?;

            let mut pairs: Vec<_> = TRACKED.map(|quest| (quest, 1)).collect();
            pairs.push((73, 1));
            assert_eq!(click_track(&mut client, 1)?, track(&pairs));
            let before = tracker_texts(&mut client.app);
            assert!(!before.iter().any(|text| text == OLD), "{before:?}");
            client.outbox.bevy_journal_quest_result(&result(Vec::new()));
            quest_delta(&client, 1, log(OLD, true));
            let mut shown = Vec::new();
            client
                .wait("the tracked mission", |app| {
                    shown = tracker_texts(app);
                    shown.iter().any(|text| text == OLD)
                })
                .map_err(|error| format!("{error}: {shown:?}"))?;

            pairs.push((73, 2));
            assert_eq!(click_track(&mut client, 2)?, track(&pairs));
            client
                .outbox
                .bevy_journal_quest_result(&GatedCommandResult {
                    status: CommandStatus::Rejected,
                    ..result(vec![0x08, 5])
                });
            let mut status = String::new();
            client
                .wait("the refusal", |app| {
                    let world = app.world_mut();
                    status = world
                        .query_filtered::<&Text, With<Status>>()
                        .iter(world)
                        .map(|text| text.0.as_str())
                        .collect();
                    status.contains("You can track up to 5 missions. Untrack a mission first.")
                })
                .map_err(|error| format!("{error}: {status:?}"))?;
            let refused = tracker_texts(&mut client.app);
            assert!(refused.iter().any(|text| text == OLD), "{refused:?}");
            assert!(
                !refused.iter().any(|text| text == "Cross the bridge"),
                "{refused:?}"
            );

            client.click("Close", |app| {
                control(app, |kind| matches!(kind, Kind::Close))
            })?;
            quest_delta(&client, 2, log(NEW, true));
            client.reach_in_widget("the new text", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Text)>()
                    .iter(world)
                    .find_map(|(entity, text)| (text.0 == NEW).then_some(entity))
            })?;
            let progressed = tracker_texts(&mut client.app);
            assert!(!progressed.iter().any(|text| text == OLD), "{progressed:?}");
        }
        Ok(())
    })
}

/// OTClient docks the tracker in the side panel and opens a menu on it with the right button
/// (game_questlog.lua, `onTrackOptions` and the menu of the tracker window).
#[test]
fn the_right_button_removes_missions_from_the_docked_tracker() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_journal_quest_state(QuestState {
                    mission_tracking: true,
                    log: log(OLD, true),
                    list: quests(),
                    ..quest_state()
                });
                Ok(())
            })?;
            client.click("the quest tracker button", tracker_button)?;
            answer_list(&mut client)?;
            client.reach_in_widget("the tracked mission", tracked_row)?;
            client.player_right_click("the tracked mission", tracked_row)?;
            client.choose("Remove")?;
            let pairs: Vec<_> = TRACKED.map(|quest| (quest, 1)).collect();
            assert_eq!(tracking(&mut client)?, track(&pairs));
            client.outbox.bevy_journal_quest_result(&result(Vec::new()));
            quest_delta(&client, 1, log(OLD, false));
            client.wait("the mission gone", |app| tracked_row(app).is_none())?;

            client.scroll_sidebar_to("Open quest journal", journal_button)?;
            client.player_right_click("the tracker window", journal_button)?;
            client.choose("Remove all quests")?;
            assert_eq!(tracking(&mut client)?, Vec::<u8>::new());
        }
        Ok(())
    })
}

/// A mission clicked while the server still answers is tracked after that answer.
#[test]
fn two_quick_clicks_track_two_missions() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            outbox.bevy_journal_quest_state(QuestState {
                mission_tracking: true,
                log: QuestLog {
                    tracked: Vec::new(),
                    ..log(OLD, false)
                },
                list: quests(),
                ..quest_state()
            });
            Ok(())
        })?;
        client.click("the quest tracker button", tracker_button)?;
        answer_list(&mut client)?;
        client.click_scrolled("Open quest journal", journal_button)?;
        answer_list(&mut client)?;
        assert_eq!(click_track(&mut client, 1)?, track(&[(73, 1)]));
        client.option_press("the second mission", |app| {
            control(app, |kind| matches!(kind, Kind::Mission(QUEST, 2)))
        })?;
        client.option_press("Track", |app| {
            control(app, |kind| matches!(kind, Kind::Track))
        })?;
        client.outbox.bevy_journal_quest_result(&result(Vec::new()));
        quest_delta(
            &client,
            1,
            QuestLog {
                tracked: vec![line(QUEST, vec![mission(1, "Find the guide", OLD)])],
                ..log(OLD, false)
            },
        );
        assert_eq!(tracking(&mut client)?, track(&[(73, 1), (73, 2)]));
        Ok(())
    })
}
