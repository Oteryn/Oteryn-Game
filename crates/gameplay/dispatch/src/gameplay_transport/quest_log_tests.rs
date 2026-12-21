#![allow(clippy::expect_used)]

use std::collections::BTreeMap;

use super::*;
use crate::durability::quest_state::QuestStateCopy;
use oteryn_gameplay_quests::quest::log::QuestLogState as CopyQuestState;
use oteryn_gameplay_quests::quest::log::{
    JournalText, QuestJournal, QuestLogCatalogue, QuestLogKind, QuestLogMission, QuestLogQuest,
};
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, QuestTrack};
use oteryn_protocol_oteryn::quest_log::{
    MAX_JOURNAL_TEXT_BYTES, MAX_MISSION_NAME_BYTES, decode_quest_log,
};

const RATS: &str = "oteryn:quest/test.rats";
const TOMB: &str = "oteryn:quest/test.tomb";
const RATS_START: &str = "oteryn:quest-progress/test.rats.start";
const RATS_STAGE: &str = "oteryn:quest-progress/test.rats.stage";
const TOMB_START: &str = "oteryn:quest-progress/test.tomb.start";

/// Canonical indexes: ascending keys.
const RATS_INDEX: u32 = 0;
const TOMB_INDEX: u32 = 1;

/// A session copy as the owner would hold it.
#[derive(Debug, Default, Clone)]
struct Facts {
    tracks: BTreeMap<String, i64>,
    states: BTreeMap<String, (String, bool)>,
}

impl Facts {
    fn with(tracks: &[(&str, i64)]) -> Self {
        Self {
            tracks: tracks
                .iter()
                .map(|(track, value)| ((*track).to_owned(), *value))
                .collect(),
            states: BTreeMap::new(),
        }
    }
}

impl QuestLogFacts for Facts {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.tracks.get(track).copied()
    }

    fn quest_state(&self, quest: &str) -> Option<CopyQuestState<'_>> {
        self.states
            .get(quest)
            .map(|(revision, completed)| CopyQuestState {
                pinned_content_revision: revision,
                completed: *completed,
            })
    }
}

fn track(key: &str, quest: &str) -> QuestTrack {
    QuestTrack {
        key: key.into(),
        quest: quest.into(),
        initial: 0,
        min: 0,
        max: 10,
    }
}

fn quest(key: &str, start: &str, missions: Vec<QuestLogMission>) -> QuestLogQuest {
    QuestLogQuest {
        title: "Rat Investigation".into(),
        key: key.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((start.into(), 1)),
        hide_when_completed: false,
        missions,
    }
}

fn mission(name: &str, track: &str, start: i64, end: i64, text: &str) -> QuestLogMission {
    QuestLogMission {
        name: name.into(),
        track: track.into(),
        start_value: start,
        end_value: end,
        journal: QuestJournal::Fixed(JournalText::Text(text.into())),
    }
}

fn state_catalogue() -> QuestStateCatalogue {
    QuestStateCatalogue::new(
        "content-1",
        vec![
            track(RATS_START, RATS),
            track(RATS_STAGE, RATS),
            track(TOMB_START, TOMB),
        ],
        vec![],
    )
    .expect("state catalogue")
}

fn content() -> QuestLogLines {
    let rats = quest(
        RATS,
        RATS_START,
        vec![mission("Rats", RATS_STAGE, 1, 2, "Hunt the rats.")],
    );
    let tomb = quest(
        TOMB,
        TOMB_START,
        vec![mission("Tomb", TOMB_START, 1, 3, "Enter the tomb.")],
    );
    let catalogue = QuestLogCatalogue::new(&state_catalogue(), vec![rats, tomb]).expect("log");
    QuestLogLines::new(QuestLogContent::new(catalogue, vec![])).expect("lines fit")
}

fn source(facts: Facts, version: u64) -> QuestLogSource {
    QuestLogSource {
        map_marks: Vec::new(),
        content: content(),
        copy: Arc::new(facts),
        version,
    }
}

fn changed(facts: Facts, version: u64) -> QuestLogObservation {
    QuestLogObservation::Changed(source(facts, version))
}

fn rats_line(text: &str, done: bool) -> QuestLine {
    QuestLine {
        quest_index: RATS_INDEX,
        completed: false,
        missions: vec![QuestMission {
            mission_index: 0,
            name: "Rats".into(),
            text: text.into(),
            done,
        }],
    }
}

fn shown(domain: &QuestLogDomain) -> QuestLog {
    decode_quest_log(&domain.payload).expect("domain 16 payload")
}

#[test]
fn arena_receipts_update_the_source_journal_through_dispatch() {
    use crate::gameplay_transport::quest_admission::QuestSession;
    use oteryn_gameplay_quests::quest::{loader, log};
    use oteryn_protocol_oteryn::arena::{ArenaAction, ArenaDisposition, ArenaResult, ArenaState};

    let lowered = loader::load_embedded_quest_state("content-1").expect("state");
    let log = log::loader::load_embedded_quest_log(&lowered).expect("source journal");
    let content = QuestLogLines::new(log.content).expect("journal fits the wire");
    let mut session = QuestSession {
        map_marks_world: None,
        map_marks: Vec::new(),
        copy: Some(QuestStateCopy::default()),
        experience_deferred: false,
        version: 0,
        retry_at: None,
        seasons: Default::default(),
    };
    let observation = |session: &QuestSession| {
        QuestLogObservation::Changed(QuestLogSource {
            content: content.clone(),
            copy: Arc::new(session.copy.clone().expect("quest copy")),
            version: session.version,
            map_marks: Vec::new(),
        })
    };
    let mut continuity = QuestLogContinuity::FRESH;
    let (mut log, _) =
        QuestLogState::snapshot(&mut continuity, observation(&session), false, false)
            .expect("snapshot");

    let entry = |disposition, rank| ArenaResult {
        disposition,
        state: ArenaState {
            active_rank: rank,
            pit: 1,
            phase: 1,
            completed_rank: rank - 1,
            ..ArenaState::default()
        },
    };
    session.publish_arena_journal(
        ArenaAction::Enter,
        &entry(ArenaDisposition::InsufficientGold, 1),
    );
    assert_eq!(session.version, 0);
    let paid = entry(ArenaDisposition::Applied, 1);
    session.publish_arena_journal(ArenaAction::Enter, &paid);

    let QuestLogObservation::Changed(source) = observation(&session) else {
        unreachable!("loaded quest copy");
    };
    let index = source
        .titles()
        .into_iter()
        .find(|(_, title)| title == "The Ultimate Challenges")
        .expect("paid Greenhorn must list the source quest")
        .0;
    let line = log
        .query(
            &mut continuity,
            &QuestLogQuery::Quest { quest_index: index },
            observation(&session),
        )
        .expect("listed quest accepts query")
        .expect("wire delta");
    let Some(QuestLogView::Line(line)) = shown(&line).view else {
        unreachable!("quest line");
    };
    assert_eq!(line.missions.len(), 1);
    assert_eq!(line.missions[0].name, "Barbarian Arena - Greenhorn Mode");
    assert!(!line.missions[0].done);

    for rank in 1..=3 {
        if rank > 1 {
            session
                .publish_arena_journal(ArenaAction::Enter, &entry(ArenaDisposition::Applied, rank));
        }
        session.publish_arena_journal(
            ArenaAction::Advance,
            &ArenaResult {
                disposition: ArenaDisposition::Applied,
                state: ArenaState {
                    active_rank: rank,
                    completed_rank: rank,
                    phase: 3,
                    ..ArenaState::default()
                },
            },
        );
        let result = log
            .refresh(&mut continuity, observation(&session))
            .expect("wire refresh")
            .expect("completed tier changes the line");
        let Some(QuestLogView::Line(line)) = shown(&result).view else {
            unreachable!("quest line");
        };
        assert_eq!(line.missions.len(), usize::from(rank));
        assert!(line.missions.iter().all(|mission| mission.done));
        assert_eq!(line.completed, rank == 3);
    }
    let version = session.version;
    session.publish_arena_journal(ArenaAction::Enter, &paid);
    assert_eq!(
        session.version, version,
        "old entry replay cannot reopen a tier"
    );
}

#[test]
fn queries_are_limited_to_2_per_second_per_game_session() {
    let mut window = QueryWindow::EMPTY;
    let start = Instant::now();
    // max = 2 within one second.
    assert!(window.admit(start));
    assert!(window.admit(start + Duration::from_millis(10)));
    // max + 1 within the window is refused, up to its last instant.
    assert!(!window.admit(start + Duration::from_millis(20)));
    assert!(!window.admit(start + QUEST_LOG_QUERY_WINDOW - Duration::from_millis(1)));
    // The window slides: the first query leaves it after one second.
    assert!(window.admit(start + QUEST_LOG_QUERY_WINDOW));
    assert!(!window.admit(start + QUEST_LOG_QUERY_WINDOW));
    assert!(window.admit(start + QUEST_LOG_QUERY_WINDOW + Duration::from_millis(10)));
}

#[test]
fn the_tracked_set_holds_10_quests_and_refuses_more() {
    let ten: Vec<u32> = (0..MAX_TRACKED_QUESTS as u32).collect();
    assert_eq!(
        TrackedQuests::new(&ten).expect("ten").as_slice(),
        ten.as_slice()
    );
    assert_eq!(TrackedQuests::new(&(0..11).collect::<Vec<_>>()), None);
    assert!(TrackedQuests::NONE.as_slice().is_empty());
}

#[test]
fn content_whose_worst_case_line_is_over_the_bound_does_not_load() {
    let missions = |count: usize| {
        (0..count)
            .map(|n| {
                mission(
                    &format!("{n:0>width$}", width = MAX_MISSION_NAME_BYTES),
                    RATS_STAGE,
                    0,
                    1,
                    &"t".repeat(MAX_JOURNAL_TEXT_BYTES),
                )
            })
            .collect::<Vec<_>>()
    };
    let build = |count: usize| {
        let catalogue = QuestLogCatalogue::new(
            &state_catalogue(),
            vec![quest(RATS, RATS_START, missions(count))],
        )
        .expect("each mission is within its own bounds");
        QuestLogLines::new(QuestLogContent::new(catalogue, vec![]))
    };
    // A worst-case mission element is 3 + 6 + 131 + 1027 + 2 = 1,169 bytes: 14 fit 16,384 with
    // the 8-byte header, 15 do not.
    assert!(build(14).is_some());
    assert!(build(15).is_none());
    // A pinned revision over the bound fails the whole content too.
    let small = QuestLogCatalogue::new(&state_catalogue(), vec![quest(RATS, RATS_START, vec![])])
        .expect("active");
    let old_state = QuestStateCatalogue::new(
        "content-0",
        vec![track(RATS_START, RATS), track(RATS_STAGE, RATS)],
        vec![],
    )
    .expect("old state");
    let large = QuestLogCatalogue::new(&old_state, vec![quest(RATS, RATS_START, missions(15))])
        .expect("pinned");
    assert!(QuestLogLines::new(QuestLogContent::new(small, vec![large])).is_none());
}

#[test]
fn the_session_copy_is_read_as_the_projection_facts() {
    use crate::domain::{CharacterId, CharacterRevision};
    use crate::durability::quest_state::{CommittedQuestTransition, QuestCause};
    use crate::foundation::{CommandId, CommandRef, GameSessionId};
    use oteryn_gameplay_quests::quest::QuestTrackChange;

    let mut id = [0x42; 16];
    id[6] = 0x72;
    id[8] = 0x82;
    let receipt = |completes: bool, after: i64| CommittedQuestTransition {
        hoard_reward: None,
        reward_roll: None,
        character_id: CharacterId::from_bytes(id).expect("character"),
        cause: QuestCause::Command(CommandRef::new(
            GameSessionId::decode(&id).expect("session"),
            CommandId::new(1).expect("command"),
        )),
        transition_key: "oteryn:t/1".into(),
        quest_key: RATS.into(),
        original_character_revision: CharacterRevision::new(1).expect("revision"),
        committed_character_revision: CharacterRevision::new(2).expect("revision"),
        pinned_content_revision: "content-1".into(),
        definition_hash: [7; 32],
        completes,
        changes: vec![QuestTrackChange {
            track: RATS_START.into(),
            before: 0,
            after,
        }],
        experience: None,
    };
    let mut copy = QuestStateCopy::default();
    assert_eq!(copy.track_value(RATS_START), None);
    assert_eq!(copy.quest_state(RATS), None);
    assert!(copy.apply(&receipt(false, 1)));
    assert_eq!(copy.track_value(RATS_START), Some(1));
    assert_eq!(
        copy.quest_state(RATS),
        Some(CopyQuestState {
            pinned_content_revision: "content-1",
            completed: false
        })
    );
    // The projection reads it: the quest is listed and in progress against its pin.
    let lines = content();
    assert!(lines.0.is_listed(&copy, RATS_INDEX));
    assert!(copy.apply(&receipt(true, 2)));
    assert_eq!(
        copy.quest_state(RATS).map(|state| state.completed),
        Some(true)
    );
    assert!(
        lines.0.list(&copy)[0].completed,
        "a completed receipt marks the quest completed"
    );
}

#[test]
fn the_snapshot_has_no_view_and_the_carried_tracked_quests() {
    let mut continuity = QuestLogContinuity::FRESH;
    // No copy: an empty domain at revision 1.
    let (state, domain) = QuestLogState::snapshot(
        &mut continuity,
        QuestLogObservation::Unavailable,
        false,
        false,
    )
    .expect("snapshot");
    assert_eq!(domain.to, 1);
    assert!(domain.payload.is_empty());
    assert_eq!(state.version(), None);
    // A later connection with a tracked quest: above every revision, with that quest's line.
    continuity.tracked = TrackedQuests::new(&[RATS_INDEX]).expect("tracked");
    let facts = Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)]);
    let (state, domain) = QuestLogState::snapshot(&mut continuity, changed(facts, 5), false, false)
        .expect("snapshot");
    assert_eq!(domain.to, 2);
    assert_eq!(continuity.revision, 2);
    assert_eq!(state.version(), Some(5));
    assert_eq!(
        shown(&domain),
        QuestLog {
            map_marks: Vec::new(),
            view: None,
            tracked: vec![rats_line("Hunt the rats.", false)],
        }
    );
}

#[test]
fn list_and_quest_queries_send_the_whole_domain() {
    let mut continuity = QuestLogContinuity::FRESH;
    let (mut state, _) = QuestLogState::snapshot(
        &mut continuity,
        QuestLogObservation::Unavailable,
        false,
        false,
    )
    .expect("snapshot");
    let facts = Facts::with(&[(RATS_START, 1), (RATS_STAGE, 2)]);
    let listed = state
        .query(
            &mut continuity,
            &QuestLogQuery::List,
            changed(facts.clone(), 1),
        )
        .expect("accepted")
        .expect("delta");
    assert_eq!(listed.to, 2);
    assert_eq!(
        shown(&listed).view,
        Some(QuestLogView::List(vec![QuestListEntry {
            quest_index: RATS_INDEX,
            completed: false
        }]))
    );
    let line = state
        .query(
            &mut continuity,
            &QuestLogQuery::Quest {
                quest_index: RATS_INDEX,
            },
            changed(facts.clone(), 1),
        )
        .expect("accepted")
        .expect("delta");
    assert_eq!(line.to, 3);
    assert_eq!(
        shown(&line).view,
        Some(QuestLogView::Line(rats_line("Hunt the rats.", true)))
    );
    // An unlisted or unknown quest, and a copy that is not loaded, are refused: nothing changes.
    for (query, observation) in [
        (
            QuestLogQuery::Quest {
                quest_index: TOMB_INDEX,
            },
            changed(facts.clone(), 1),
        ),
        (
            QuestLogQuery::Quest { quest_index: 9 },
            changed(facts.clone(), 1),
        ),
        (QuestLogQuery::List, QuestLogObservation::Unavailable),
        (QuestLogQuery::List, QuestLogObservation::Unchanged),
    ] {
        assert!(state.query(&mut continuity, &query, observation).is_none());
        assert_eq!(continuity.revision, 3);
    }
}

#[test]
fn track_replaces_the_set_and_refuses_unlisted_or_eleven_quests() {
    let mut continuity = QuestLogContinuity::FRESH;
    let (mut state, _) = QuestLogState::snapshot(
        &mut continuity,
        QuestLogObservation::Unavailable,
        false,
        false,
    )
    .expect("snapshot");
    let facts = Facts::with(&[(RATS_START, 1), (TOMB_START, 2)]);
    let track = |indexes: &[u32]| QuestLogQuery::Track {
        quest_indexes: indexes.to_vec(),
    };
    let both = state
        .query(
            &mut continuity,
            &track(&[TOMB_INDEX, RATS_INDEX]),
            changed(facts.clone(), 1),
        )
        .expect("accepted")
        .expect("delta");
    let tracked: Vec<u32> = shown(&both)
        .tracked
        .iter()
        .map(|line| line.quest_index)
        .collect();
    assert_eq!(tracked, [TOMB_INDEX, RATS_INDEX], "in the client's order");
    assert_eq!(continuity.tracked.as_slice(), [TOMB_INDEX, RATS_INDEX]);
    // The rats quest shows no mission yet (stage 0 is below 1); the tomb its first.
    assert_eq!(shown(&both).tracked[1].missions, []);
    // An unlisted quest refuses the whole set; so does an eleventh index.
    let unlisted = Facts::with(&[(TOMB_START, 2)]);
    assert!(
        state
            .query(
                &mut continuity,
                &track(&[TOMB_INDEX, RATS_INDEX]),
                changed(unlisted, 2)
            )
            .is_none()
    );
    let eleven: Vec<u32> = (0..11).collect();
    assert!(
        state
            .query(&mut continuity, &track(&eleven), changed(facts.clone(), 1))
            .is_none()
    );
    assert_eq!(continuity.tracked.as_slice(), [TOMB_INDEX, RATS_INDEX]);
    // An empty set tracks nothing.
    let none = state
        .query(&mut continuity, &track(&[]), changed(facts, 1))
        .expect("accepted")
        .expect("delta");
    assert!(shown(&none).tracked.is_empty());
    assert!(continuity.tracked.as_slice().is_empty());
}

#[test]
fn a_changed_copy_sends_a_delta_only_when_the_domain_changes() {
    let mut continuity = QuestLogContinuity::FRESH;
    continuity.tracked = TrackedQuests::new(&[RATS_INDEX]).expect("tracked");
    let at = |stage| Facts::with(&[(RATS_START, 1), (RATS_STAGE, stage)]);
    let (mut state, snapshot) =
        QuestLogState::snapshot(&mut continuity, changed(at(1), 1), false, false)
            .expect("snapshot");
    // Unchanged or unavailable: nothing.
    for observation in [
        QuestLogObservation::Unchanged,
        QuestLogObservation::Unavailable,
    ] {
        assert_eq!(state.refresh(&mut continuity, observation), Ok(None));
    }
    // A new version that shows the same: nothing, but the version is recorded.
    assert_eq!(state.refresh(&mut continuity, changed(at(1), 2)), Ok(None));
    assert_eq!(state.version(), Some(2));
    assert_eq!(continuity.revision, snapshot.to);
    // The mission completes: the tracker follows it.
    let delta = state
        .refresh(&mut continuity, changed(at(2), 3))
        .expect("refresh")
        .expect("delta");
    assert_eq!(delta.to, snapshot.to + 1);
    assert_eq!(shown(&delta).tracked, [rats_line("Hunt the rats.", true)]);
    // The quest leaves the list: the tracker no longer shows it.
    let gone = state
        .refresh(&mut continuity, changed(Facts::default(), 4))
        .expect("refresh")
        .expect("delta");
    assert_eq!(shown(&gone), QuestLog::default());
    assert_eq!(
        continuity.tracked.as_slice(),
        [RATS_INDEX],
        "the set is kept"
    );
}

#[path = "quest_log_connection_tests.rs"]
mod connection;

#[test]
fn tracker_list_only_does_not_change_the_visible_line_or_continuity() {
    let facts = Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)]);
    let mut continuity = QuestLogContinuity::FRESH;
    let (mut state, _) =
        QuestLogState::snapshot(&mut continuity, changed(facts.clone(), 1), false, false)
            .expect("snapshot");
    state
        .query(
            &mut continuity,
            &QuestLogQuery::Quest {
                quest_index: RATS_INDEX,
            },
            changed(facts.clone(), 1),
        )
        .expect("query")
        .expect("domain");
    let before = continuity;
    let sent = state.sent.clone();
    let view = state.view;
    let version = state.version();
    let bytes = QuestLogState::list_only(changed(facts.clone(), 2), false).expect("list");
    let log = decode_quest_log(&bytes).expect("valid");
    assert!(
        matches!(log.view, Some(QuestLogView::List(ref list)) if list.iter().any(|q| q.quest_index == RATS_INDEX))
    );
    assert!(log.tracked.is_empty());
    assert_eq!(continuity, before);
    assert_eq!(state.sent, sent);
    assert_eq!(state.view, view);
    assert_eq!(state.version(), version);
    assert!(
        state
            .refresh(&mut continuity, changed(facts, 2))
            .expect("refresh")
            .is_none()
    );
    assert!(QuestLogState::list_only(QuestLogObservation::Unavailable, false).is_none());
}

#[test]
fn personal_markers_require_negotiation_on_every_quest_log_projection() {
    for include_map_marks in [false, true] {
        let mut source = source(Facts::with(&[(RATS_START, 1)]), 1);
        source
            .map_marks
            .push(oteryn_protocol_oteryn::quest_log::QuestMapMark {
                x: 31948,
                y: 31924,
                floor: 7,
                text: "Treasure".into(),
            });
        let mut continuity = QuestLogContinuity::FRESH;
        let observation = || QuestLogObservation::Changed(source.clone());
        let (mut state, snapshot) =
            QuestLogState::snapshot(&mut continuity, observation(), include_map_marks, false)
                .expect("snapshot");
        let expected = if include_map_marks {
            source.map_marks.clone()
        } else {
            Vec::new()
        };
        assert_eq!(shown(&snapshot).map_marks, expected);
        let queried = state
            .query(&mut continuity, &QuestLogQuery::List, observation())
            .expect("query")
            .expect("domain");
        assert_eq!(shown(&queried).map_marks, expected);
        let list = QuestLogState::list_only(observation(), include_map_marks).expect("list-only");
        assert_eq!(decode_quest_log(&list).expect("log").map_marks, expected);
        source.version += 1;
        source.map_marks[0].text = "Updated treasure".into();
        let refreshed = state
            .refresh(
                &mut continuity,
                QuestLogObservation::Changed(source.clone()),
            )
            .expect("refresh");
        if include_map_marks {
            assert_eq!(
                shown(&refreshed.expect("marker delta")).map_marks,
                source.map_marks
            );
        } else {
            assert!(refreshed.is_none());
        }
    }
}

#[test]
fn server_info_quest_handler_wire_client_state_and_journal_titles()
-> Result<(), Box<dyn std::error::Error>> {
    let observed = source(Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)]), 1);
    let payload =
        crate::gameplay_transport::server_info::quests(&observed).ok_or("quest titles")?;
    let mut info = oteryn_client_ui::server_info::Panel {
        selected: true,
        ..Default::default()
    };
    let _ = oteryn_client_ui::server_info::request(
        &mut info,
        oteryn_client_ui::server_info::Query::Quests,
    )
    .ok_or("request")?;
    let reply = oteryn_client_ui::server_info::apply_result(
        &mut info,
        &oteryn_client_ui::server_info::Query::Quests,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload,
        },
    )
    .ok_or("client decode")?;
    let mut panel = oteryn_client_ui::quest_log::QuestPanel::default();
    panel.state.selected = true;
    let bytes =
        QuestLogState::list_only(QuestLogObservation::Changed(observed), false).ok_or("list")?;
    panel.state.log = decode_quest_log(&bytes).map_err(|e| format!("{e:?}"))?;
    let QuestLogView::List(rows) = panel.state.log.view.as_ref().ok_or("view")? else {
        return Err("list".into());
    };
    panel.state.list = rows.clone();
    oteryn_client_ui::server_info::protocol::observe(reply, &mut panel, &mut Default::default());
    assert_eq!(panel.title(RATS_INDEX), "Rat Investigation");
    assert!(oteryn_client_ui::quest_log::panel_text(&panel).contains("Rat Investigation"));
    panel.set_list_options(
        "Investigation",
        oteryn_client_ui::quest_log::QuestSort::NumberAscending,
    );
    assert_eq!(oteryn_client_ui::quest_log::quest_rows(&panel).len(), 1);
    // Mission names and descriptions already use the original real projection/codec.
    let line = line(
        source(Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)]), 2)
            .content
            .0
            .line(
                &Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)]),
                RATS_INDEX,
            )
            .ok_or("line")?,
    );
    assert_eq!(line.missions[0].name, "Rats");
    assert_eq!(line.missions[0].text, "Hunt the rats.");
    Ok(())
}

#[test]
fn q7_rashid_journal_dispatches_earned_missions() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_quests::quest::{
        loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    };

    const QUEST: &str = "oteryn:quest.the_travelling_trader_quest";
    const STAGE: &str = "oteryn:quest-progress/chosen/travelling-trader/stage";
    const TROPHY: &str = "oteryn:quest-progress/quest/u8_1/the_travelling_trader/mission01";
    let revision = "q7-journal";
    let lowered =
        load_embedded_quest_state(revision).map_err(|error| format!("quest state: {error:?}"))?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|quest| quest.key == QUEST)
            .ok_or("Rashid quest in admitted catalogue")?,
    )?;
    let content = QuestLogLines::new(log).ok_or("production journals fit the wire bound")?;
    let query =
        |tracks: &[(&str, i64)], completed| -> Result<QuestLine, Box<dyn std::error::Error>> {
            let mut facts = Facts::with(tracks);
            facts
                .states
                .insert(QUEST.into(), (revision.into(), completed));
            let source = QuestLogObservation::Changed(QuestLogSource {
                map_marks: vec![],
                content: content.clone(),
                copy: Arc::new(facts),
                version: 1,
            });
            let mut state = QuestLogState::default();
            let mut continuity = QuestLogContinuity::FRESH;
            let domain = state
                .query(
                    &mut continuity,
                    &QuestLogQuery::Quest { quest_index: index },
                    source,
                )
                .ok_or("Rashid's earned journal must be visible")?
                .map_err(|_| "quest journal should encode")?;
            match decode_quest_log(&domain.payload)
                .map_err(|error| format!("quest log wire: {error:?}"))?
                .view
            {
                Some(QuestLogView::Line(line)) => Ok(line),
                _ => Err("quest line expected".into()),
            }
        };

    let delivery = query(&[(STAGE, 2)], false)?;
    assert_eq!(delivery.missions.len(), 2);
    assert!(delivery.missions[0].done);
    assert!(!delivery.missions[1].done);
    assert!(delivery.missions[1].text.contains("Snake Eye"));
    let cheese = query(&[(STAGE, 6)], false)?;
    assert_eq!(cheese.missions.len(), 3);
    assert!(
        cheese.missions[2].text.contains("Scarab Cheese")
            || cheese.missions[2].text.contains("Scarab cheese")
    );
    let prior = query(&[(TROPHY, 1)], false)?;
    assert_eq!(prior.missions.len(), 1);
    assert!(!prior.missions[0].done);
    assert!(prior.missions[0].text.contains("Deer Trophy"));
    let completed = query(&[(STAGE, 13)], true)?;
    assert!(completed.completed);
    assert_eq!(completed.missions.len(), 7);
    assert!(completed.missions.iter().all(|mission| mission.done));
    Ok(())
}

#[test]
fn tracker_restores_quest_keys_and_rejects_stale_mission_revisions() {
    let journal = source(Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)]), 1);
    let mut continuity = QuestLogContinuity::FRESH;
    let saved = journal.saved_quest(RATS_INDEX).expect("listed quest");
    assert_eq!(saved.quest_key, RATS);
    continuity.restore(&journal, false, vec![saved]);
    assert_eq!(
        continuity.tracked,
        TrackedQuests::new(&[RATS_INDEX]).expect("tracked quest")
    );
    let pair = TrackedMission {
        quest_index: RATS_INDEX,
        mission_index: 0,
    };
    let saved = journal.saved_mission(pair).expect("listed mission");
    continuity.restore(&journal, true, vec![saved]);
    assert_eq!(
        continuity.missions,
        TrackedMissions::new(&[pair]).expect("tracked mission")
    );
    let mut stale = journal.saved_mission(pair).expect("listed mission");
    stale
        .mission
        .as_mut()
        .expect("saved revision")
        .0
        .push_str("-retired");
    continuity.restore(&journal, true, vec![stale]);
    assert_eq!(continuity.missions, TrackedMissions::NONE);
}

#[test]
fn first_unfinished_mission_reads_one_listed_quest_without_changing_the_journal() {
    use oteryn_protocol_oteryn::quest_log::decode_quest_mission_track;

    let facts = Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)]);
    let mut continuity = QuestLogContinuity::FRESH;
    let (state, _) =
        QuestLogState::snapshot(&mut continuity, changed(facts.clone(), 1), false, true)
            .expect("snapshot");
    let sent = state.sent.clone();
    let view = state.view;
    let version = state.version();
    let bytes = state
        .first_unfinished_mission(changed(facts.clone(), 1), RATS_INDEX)
        .expect("listed quest");
    assert_eq!(
        decode_quest_mission_track(&bytes).expect("pairs"),
        [TrackedMission {
            quest_index: RATS_INDEX,
            mission_index: 0,
        }]
    );
    assert_eq!(state.sent, sent);
    assert_eq!(state.view, view);
    assert_eq!(state.version(), version);
    // An unlisted quest, or a finished one, has no candidate.
    assert!(
        state
            .first_unfinished_mission(changed(facts, 1), TOMB_INDEX)
            .is_none()
    );
    let finished = Facts::with(&[(RATS_START, 1), (RATS_STAGE, 2)]);
    let bytes = state
        .first_unfinished_mission(changed(finished.clone(), 2), RATS_INDEX)
        .expect("listed quest");
    assert!(
        decode_quest_mission_track(&bytes)
            .expect("pairs")
            .is_empty()
    );
    // Without the mission-tracking capability the lookup is unregistered.
    let (legacy, _) =
        QuestLogState::snapshot(&mut continuity, changed(finished.clone(), 3), false, false)
            .expect("snapshot");
    assert!(
        legacy
            .first_unfinished_mission(changed(finished, 3), RATS_INDEX)
            .is_none()
    );
}
