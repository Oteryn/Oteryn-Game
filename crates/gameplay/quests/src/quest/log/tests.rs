#![allow(clippy::expect_used)]

use std::collections::BTreeMap;

use super::super::QuestTrack;
use super::*;

const QUEST: &str = "oteryn:quest/test.rats";
const OTHER: &str = "oteryn:quest/test.addon";
const START: &str = "oteryn:quest-progress/test.rats.start";
const STAGE: &str = "oteryn:quest-progress/test.rats.stage";
const KILLS: &str = "oteryn:quest-progress/test.rats.kills";
const ADDON: &str = "oteryn:quest-progress/test.addon.stage";

#[derive(Default)]
struct Session {
    tracks: BTreeMap<String, i64>,
    states: BTreeMap<String, (String, bool)>,
}

impl Session {
    fn with(tracks: &[(&str, i64)]) -> Self {
        Self {
            tracks: tracks
                .iter()
                .map(|(track, value)| ((*track).to_owned(), *value))
                .collect(),
            states: BTreeMap::new(),
        }
    }

    fn state(mut self, quest: &str, revision: &str, completed: bool) -> Self {
        self.states
            .insert(quest.to_owned(), (revision.to_owned(), completed));
        self
    }
}

impl QuestLogFacts for Session {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.tracks.get(track).copied()
    }

    fn quest_state(&self, quest: &str) -> Option<QuestLogState<'_>> {
        self.states
            .get(quest)
            .map(|(revision, completed)| QuestLogState {
                pinned_content_revision: revision,
                completed: *completed,
            })
    }
}

fn track(key: &str, quest: &str, initial: i64) -> QuestTrack {
    QuestTrack {
        key: key.into(),
        quest: quest.into(),
        initial,
        min: -1,
        max: 1_000,
    }
}

fn state(revision: &str) -> QuestStateCatalogue {
    QuestStateCatalogue::new(
        revision,
        vec![
            track(START, QUEST, 0),
            track(STAGE, QUEST, 0),
            track(KILLS, QUEST, 0),
            track(ADDON, OTHER, 0),
        ],
        vec![],
    )
    .expect("state catalogue")
}

fn text(text: &str) -> JournalText {
    JournalText::Text(text.into())
}

fn mission(
    name: &str,
    track: &str,
    start: i64,
    end: i64,
    journal: QuestJournal,
) -> QuestLogMission {
    QuestLogMission {
        name: name.into(),
        track: track.into(),
        start_value: start,
        end_value: end,
        journal,
    }
}

/// The rats quest: listed once `START >= 1`; two missions on `STAGE` and one counter mission.
fn rats(stage_text: &str) -> QuestLogQuest {
    QuestLogQuest {
        title: "Rat Investigation".into(),
        key: QUEST.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((START.into(), 1)),
        hide_when_completed: false,
        missions: vec![
            mission(
                "Find the rats",
                STAGE,
                1,
                2,
                QuestJournal::PerStage(BTreeMap::from([
                    (1, text(stage_text)),
                    (2, text("The rats are found.")),
                ])),
            ),
            mission(
                "Report back",
                STAGE,
                2,
                3,
                QuestJournal::Fixed(text("Report to the guard.")),
            ),
            mission(
                "Hunt rats",
                KILLS,
                0,
                5,
                QuestJournal::Fixed(JournalText::Template(vec![
                    JournalPiece::Text("You hunted ".into()),
                    JournalPiece::Track(KILLS.into()),
                    JournalPiece::Text("/5 rats.".into()),
                ])),
            ),
        ],
    }
}

/// An addon quest: hidden once completed.
fn addon() -> QuestLogQuest {
    QuestLogQuest {
        title: "Rat Investigation".into(),
        key: OTHER.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((ADDON.into(), 1)),
        hide_when_completed: true,
        missions: vec![mission("Addon", ADDON, 1, 2, QuestJournal::None)],
    }
}

fn content() -> QuestLogContent {
    let active = QuestLogCatalogue::new(&state("content-2"), vec![rats("Find them."), addon()])
        .expect("active");
    let pinned = QuestLogCatalogue::new(&state("content-1"), vec![rats("Old text."), addon()])
        .expect("pinned");
    QuestLogContent::new(active, vec![pinned])
}

/// The canonical indexes: ascending Oteryn keys, so the addon quest is 0 and rats 1.
const ADDON_INDEX: u32 = 0;
const RATS_INDEX: u32 = 1;

#[test]
fn quests_are_indexed_by_ascending_key() {
    let content = content();
    let keys: Vec<&str> = content
        .active()
        .quests()
        .iter()
        .map(|quest| quest.key.as_str())
        .collect();
    assert_eq!(keys, [OTHER, QUEST]);
    // The active revision first, then the loadable pinned ones.
    let revisions: Vec<&str> = content
        .catalogues()
        .map(QuestLogCatalogue::content_revision)
        .collect();
    assert_eq!(revisions, ["content-2", "content-1"]);
}

#[test]
fn a_quest_is_listed_once_its_start_track_reaches_its_value() {
    let content = content();
    assert!(
        content.list(&Session::default()).is_empty(),
        "initial 0 < 1"
    );
    assert_eq!(
        content.list(&Session::with(&[(START, 1)])),
        [ListedQuest {
            index: RATS_INDEX,
            completed: false
        }]
    );
    assert_eq!(
        content
            .list(&Session::with(&[(START, 7), (ADDON, 1)]))
            .len(),
        2
    );
    assert!(!content.is_listed(&Session::with(&[(START, 0)]), RATS_INDEX));
    assert!(content.line(&Session::default(), RATS_INDEX).is_none());
    assert!(
        content.line(&Session::with(&[(START, 1)]), 2).is_none(),
        "unknown"
    );
    assert!(
        content
            .line(&Session::with(&[(START, 1)]), u32::MAX)
            .is_none()
    );
}

#[test]
fn reward_only_script_only_unshown_and_startless_quests_are_never_listed() {
    let started = Session::with(&[(START, 5)]);
    let changes: [fn(&mut QuestLogQuest); 4] = [
        |quest: &mut QuestLogQuest| quest.kind = QuestLogKind::RewardOnly,
        |quest: &mut QuestLogQuest| quest.kind = QuestLogKind::ScriptOnly,
        |quest: &mut QuestLogQuest| quest.shown_in_quest_log = false,
        |quest: &mut QuestLogQuest| quest.start = None,
    ];
    for change in changes {
        let mut quest = rats("Find them.");
        change(&mut quest);
        let content = QuestLogContent::new(
            QuestLogCatalogue::new(&state("content-2"), vec![quest]).expect("catalogue"),
            vec![],
        );
        assert!(content.list(&started).is_empty());
        assert!(content.line(&started, 0).is_none());
    }
}

#[test]
fn completion_is_flagged_and_hide_when_completed_leaves_the_list() {
    let content = content();
    let copy = Session::with(&[(START, 1), (ADDON, 2)])
        .state(QUEST, "content-1", true)
        .state(OTHER, "content-1", true);
    assert_eq!(
        content.list(&copy),
        [ListedQuest {
            index: RATS_INDEX,
            completed: true
        }],
        "the completed addon quest leaves the list"
    );
    assert!(content.line(&copy, ADDON_INDEX).is_none());
    // Before completion it is listed.
    let in_progress = Session::with(&[(ADDON, 1)]).state(OTHER, "content-2", false);
    assert_eq!(
        content.list(&in_progress),
        [ListedQuest {
            index: ADDON_INDEX,
            completed: false
        }]
    );
}

#[test]
fn missions_show_within_their_range_done_at_the_end_with_their_journal_entry() {
    let content = content();
    let line = |stage: i64, kills: i64| {
        content
            .line(
                &Session::with(&[(START, 1), (STAGE, stage), (KILLS, kills)]),
                RATS_INDEX,
            )
            .expect("listed")
    };
    let at_one = line(1, 3);
    assert_eq!(
        at_one.missions,
        [
            VisibleMission {
                index: 0,
                name: "Find the rats".into(),
                text: "Find them.".into(),
                done: false
            },
            VisibleMission {
                index: 2,
                name: "Hunt rats".into(),
                text: "You hunted 3/5 rats.".into(),
                done: false
            },
        ]
    );
    // At 2 the first mission is done and the next one starts.
    let at_two = line(2, 5);
    let shown: Vec<(u32, &str, bool)> = at_two
        .missions
        .iter()
        .map(|mission| (mission.index, mission.text.as_str(), mission.done))
        .collect();
    assert_eq!(
        shown,
        [
            (0, "The rats are found.", true),
            (1, "Report to the guard.", false),
            (2, "You hunted 5/5 rats.", true),
        ]
    );
    // Below its start or above its end a mission is not shown.
    assert_eq!(line(0, 6).missions, []);
    let at_three: Vec<u32> = line(3, 6).missions.iter().map(|m| m.index).collect();
    assert_eq!(at_three, [1]);
    assert!(line(3, 6).missions[0].done);
}

#[test]
fn a_stage_without_an_entry_and_a_journal_of_none_show_no_text() {
    let mut quest = rats("Find them.");
    quest.missions[0].journal = QuestJournal::PerStage(BTreeMap::from([(2, text("Found."))]));
    quest.missions[1].journal = QuestJournal::None;
    let content = QuestLogContent::new(
        QuestLogCatalogue::new(&state("content-2"), vec![quest]).expect("catalogue"),
        vec![],
    );
    let line = content
        .line(&Session::with(&[(START, 1), (STAGE, 1), (KILLS, 9)]), 0)
        .expect("listed");
    assert_eq!(line.missions.len(), 1);
    assert_eq!(line.missions[0].text, "");
    let line = content
        .line(&Session::with(&[(START, 1), (STAGE, 2), (KILLS, 9)]), 0)
        .expect("listed");
    assert_eq!(line.missions[1].text, "");
}

#[test]
fn an_in_progress_quest_resolves_against_its_pinned_revision() {
    let content = content();
    let values = [(START, 1), (STAGE, 1)];
    let text = |copy: &Session| {
        content.line(copy, RATS_INDEX).expect("listed").missions[0]
            .text
            .clone()
    };
    // No state row: the active revision.
    assert_eq!(text(&Session::with(&values)), "Find them.");
    // In progress, pinned to content-1: its journal, never the newer one.
    assert_eq!(
        text(&Session::with(&values).state(QUEST, "content-1", false)),
        "Old text."
    );
    // Completed: the active revision again.
    assert_eq!(
        text(&Session::with(&values).state(QUEST, "content-1", true)),
        "Find them."
    );
    // A pinned revision that is not loadable hides the quest.
    let unloadable = Session::with(&values).state(QUEST, "content-0", false);
    assert!(content.line(&unloadable, RATS_INDEX).is_none());
    assert!(content.list(&unloadable).is_empty());
    // A pinned revision without the quest hides it too.
    let without = QuestLogContent::new(
        QuestLogCatalogue::new(&state("content-2"), vec![rats("Find them.")]).expect("active"),
        vec![QuestLogCatalogue::new(&state("content-1"), vec![addon()]).expect("pinned")],
    );
    let pinned = Session::with(&values).state(QUEST, "content-1", false);
    assert!(without.line(&pinned, 0).is_none());
}

#[test]
fn the_pinned_revision_decides_missions_ranges_and_start() {
    let mut old = rats("Old text.");
    old.start = Some((START.into(), 5));
    old.missions[0].end_value = 9;
    let content = QuestLogContent::new(
        QuestLogCatalogue::new(&state("content-2"), vec![rats("Find them.")]).expect("active"),
        vec![QuestLogCatalogue::new(&state("content-1"), vec![old]).expect("pinned")],
    );
    let copy =
        |start| Session::with(&[(START, start), (STAGE, 2)]).state(QUEST, "content-1", false);
    assert!(content.line(&copy(4), 0).is_none(), "the pinned start is 5");
    let line = content.line(&copy(5), 0).expect("listed");
    assert!(!line.missions[0].done, "the pinned end value is 9");
}

#[test]
fn a_track_without_a_row_reads_its_declared_initial_value() {
    let state = QuestStateCatalogue::new(
        "content-2",
        vec![
            track(START, QUEST, 1),
            track(STAGE, QUEST, 1),
            track(KILLS, QUEST, 0),
        ],
        vec![],
    )
    .expect("state");
    let content = QuestLogContent::new(
        QuestLogCatalogue::new(&state, vec![rats("Find them.")]).expect("catalogue"),
        vec![],
    );
    let line = content
        .line(&Session::default(), 0)
        .expect("listed at initial 1");
    assert_eq!(line.missions[0].text, "Find them.");
    assert_eq!(line.missions[1].text, "You hunted 0/5 rats.");
}

#[test]
fn a_catalogue_naming_undeclared_or_foreign_tracks_does_not_load() {
    use QuestLogCatalogueError as E;
    let build = |quest: QuestLogQuest| QuestLogCatalogue::new(&state("content-2"), vec![quest]);
    let mut unknown = rats("x");
    unknown.key = "oteryn:quest/test.none".into();
    assert!(matches!(build(unknown), Err(E::UnknownQuest(_))));
    let mut foreign = rats("x");
    foreign.missions[0].track = ADDON.into();
    assert!(matches!(build(foreign), Err(E::UnknownTrack(_))));
    let mut foreign_start = rats("x");
    foreign_start.start = Some((ADDON.into(), 1));
    assert!(matches!(build(foreign_start), Err(E::UnknownTrack(_))));
    let mut undeclared = rats("x");
    undeclared.missions[2].journal =
        QuestJournal::Fixed(JournalText::Template(vec![JournalPiece::Track(
            "oteryn:quest-progress/test.none".into(),
        )]));
    assert!(matches!(build(undeclared), Err(E::UnknownTrack(_))));
    assert!(matches!(
        QuestLogCatalogue::new(&state("content-2"), vec![rats("x"), rats("y")]),
        Err(E::DuplicateQuest(_))
    ));
}

#[test]
fn a_catalogue_over_the_bounds_does_not_load() {
    use QuestLogCatalogueError as E;
    let build = |quest: QuestLogQuest| QuestLogCatalogue::new(&state("content-2"), vec![quest]);
    let with_missions = |count: usize| {
        let mut quest = rats("x");
        quest.missions = (0..count)
            .map(|n| mission(&format!("Mission {n}"), STAGE, 0, 1, QuestJournal::None))
            .collect();
        quest
    };
    assert!(build(with_missions(QUESTGATE0_RL_08)).is_ok());
    assert_eq!(
        build(with_missions(QUESTGATE0_RL_08 + 1)),
        Err(E::CapacityExceeded)
    );
    let named = |name: String| {
        let mut quest = rats("x");
        quest.missions[0].name = name;
        build(quest)
    };
    assert!(named("n".repeat(QUESTGATE0_RL_08_NAME)).is_ok());
    for name in [String::new(), "n".repeat(QUESTGATE0_RL_08_NAME + 1)] {
        assert!(matches!(named(name), Err(E::InvalidMission(_))));
    }
    let mut inverted = rats("x");
    inverted.missions[0].start_value = 3;
    assert!(matches!(build(inverted), Err(E::InvalidMission(_))));
    // The text bound counts a template counter as its longest decimal.
    let journal = |pieces: Vec<JournalPiece>| {
        let mut quest = rats("x");
        quest.missions[2].journal =
            QuestJournal::PerStage(BTreeMap::from([(1, JournalText::Template(pieces))]));
        build(quest)
    };
    let filler = |len: usize| JournalPiece::Text("t".repeat(len));
    let counter = || JournalPiece::Track(KILLS.into());
    assert!(
        journal(vec![
            filler(QUESTGATE0_RL_08_TEXT - COUNTER_BYTES),
            counter()
        ])
        .is_ok()
    );
    assert!(matches!(
        journal(vec![
            filler(QUESTGATE0_RL_08_TEXT - COUNTER_BYTES + 1),
            counter()
        ]),
        Err(E::InvalidMission(_))
    ));
    assert!(matches!(
        build({
            let mut quest = rats("x");
            quest.missions[1].journal =
                QuestJournal::Fixed(text(&"t".repeat(QUESTGATE0_RL_08_TEXT + 1)));
            quest
        }),
        Err(E::InvalidMission(_))
    ));
    assert_eq!(
        worst_case_text_bytes(&JournalText::Template(vec![filler(3), counter()])),
        3 + COUNTER_BYTES
    );
}

#[test]
fn at_most_1024_quests_are_listable() {
    let listable = |count: usize| {
        let mut tracks = Vec::new();
        let mut quests = Vec::new();
        for n in 0..count {
            let key = format!("oteryn:quest/test.q{n:05}");
            let start = format!("oteryn:quest-progress/test.q{n:05}");
            tracks.push(track(&start, &key, 0));
            quests.push(QuestLogQuest {
                title: "Rat Investigation".into(),
                key,
                kind: QuestLogKind::Storyline,
                shown_in_quest_log: true,
                start: Some((start, 1)),
                hide_when_completed: false,
                missions: Vec::new(),
            });
        }
        // An unlisted quest does not count.
        let mut hidden = quests[0].clone();
        hidden.key = "oteryn:quest/test.hidden".into();
        hidden.start = None;
        tracks.push(track("oteryn:quest-progress/test.hidden", &hidden.key, 0));
        quests.push(hidden);
        let state = QuestStateCatalogue::new("content-2", tracks, vec![]).expect("state");
        QuestLogCatalogue::new(&state, quests)
    };
    assert!(listable(QUESTGATE0_RL_07).is_ok());
    assert_eq!(
        listable(QUESTGATE0_RL_07 + 1),
        Err(QuestLogCatalogueError::CapacityExceeded)
    );
}

#[test]
fn the_worst_case_line_reads_the_longest_entry_of_each_mission() {
    let quest = rats("Find them now.");
    let sizes: Vec<(usize, usize)> = quest.worst_case_missions().collect();
    assert_eq!(
        sizes,
        [
            ("Find the rats".len(), "The rats are found.".len()),
            ("Report back".len(), "Report to the guard.".len()),
            (
                "Hunt rats".len(),
                "You hunted ".len() + COUNTER_BYTES + "/5 rats.".len()
            ),
        ]
    );
}

#[test]
fn threatened_dreams_journal_counts_frazzlemaws_before_silencers() -> Result<(), String> {
    use crate::quest::threatened_dreams::NIGHTMARE_KILL_COUNTS;

    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let loaded = loader::load_embedded_quest_log(&lowered)?;
    let start = "oteryn:quest-progress/quest/u11_40/threatened_dreams/quest_line";
    let phase = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission02_1";
    let facts = Session::with(&[
        (start, 1),
        (phase, 1),
        (NIGHTMARE_KILL_COUNTS[0], 150),
        (NIGHTMARE_KILL_COUNTS[1], 50),
    ]);
    let quest = loaded
        .content
        .titles(&facts)
        .into_iter()
        .find_map(|(index, title)| (title == "Threatened Dreams Quest").then_some(index))
        .ok_or("Threatened Dreams absent from the journal")?;
    let line = loaded
        .content
        .line(&facts, quest)
        .ok_or("Threatened Dreams line unavailable")?;
    let mission = line
        .missions
        .into_iter()
        .find(|mission| mission.name == "Nightmare Intruders")
        .ok_or("Nightmare Intruders absent from the journal")?;
    assert!(
        mission
            .text
            .ends_with("You killed 50 weakened frazzlemaws and 150 efeebled silencers.")
    );
    let previous = Session::with(&[
        (start, 1),
        (phase, 1),
        (NIGHTMARE_KILL_COUNTS[0], 149),
        (NIGHTMARE_KILL_COUNTS[1], 50),
    ]);
    assert!(loaded.content.progressed(&previous, &facts));
    Ok(())
}

#[test]
fn asura_palace_journal_tracks_entry_defenders_and_treasure() -> Result<(), String> {
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&lowered)?.content;
    let start = ("oteryn:quest-progress/authored/asura_palace_quest/s1", 1);
    let find_title = |facts: &Session| {
        journal
            .titles(facts)
            .into_iter()
            .find_map(|(index, title)| (title == "Asura Palace Quest").then_some(index))
    };
    assert!(find_title(&Session::with(&[])).is_none());

    let hydra = ("oteryn:quest-progress/engenc/asura/hydra/count", 2);
    let ruby = ("oteryn:quest-progress/engenc/asura/orchid/ruby", 1);
    let fighting = Session::with(&[start, hydra]);
    let quest = find_title(&fighting).ok_or("Asura Palace absent after native entry")?;
    let line = journal.line(&fighting, quest).ok_or("palace quest line")?;
    assert!(line.missions.iter().any(|mission| {
        mission.name == "Hydra chamber" && mission.text == "Hydras defeated: 2/3." && !mission.done
    }));
    assert!(
        line.missions
            .iter()
            .any(|mission| { mission.name == "Palace treasure" && !mission.done })
    );
    let claimed = Session::with(&[start, hydra, ruby]);
    assert!(journal.progressed(&fighting, &claimed));
    let line = journal.line(&claimed, quest).ok_or("palace quest line")?;
    assert!(line.missions.iter().any(|mission| {
        mission.name == "Palace treasure"
            && mission.text == "Palace ruby chests opened: 1/1."
            && mission.done
    }));
    Ok(())
}

#[test]
fn bewitched_journal_shows_the_cauldron_defence_and_reward() -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.authored.bewitched";
    const SURVEY: &str = "oteryn:quest-progress/authored/bewitched/s1";
    const DEFENSE: &str = "oteryn:quest-progress/authored/bewitched/defense";
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let previous = crate::quest::published_quest_pins::hash(
        b"91e2de0e2916705a84f22deaf7d1cd97c44a1dc9b46df674883fe19954532c61",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(lowered.catalogue(), QUEST, &previous).is_some(),
        "existing cauldron contributions keep their saved quest definition",
    );
    let journal = loader::load_embedded_quest_log(&lowered)?.content;
    let find_title = |facts: &Session| {
        journal
            .titles(facts)
            .into_iter()
            .find_map(|(index, title)| (title == "Bewitched").then_some(index))
    };
    assert!(find_title(&Session::with(&[])).is_none());

    let defending = Session::with(&[(SURVEY, 1), (DEFENSE, 1)]);
    let quest = find_title(&defending).ok_or("Bewitched absent after reaching the cauldron")?;
    let line = journal
        .line(&defending, quest)
        .ok_or("Bewitched quest line")?;
    assert!(line.missions.iter().any(|mission| {
        mission.name == "Finish the contribution"
            && mission.text == "Repel the Bane Bringer in the cellar."
            && !mission.done
    }));
    let rewarded = Session::with(&[(SURVEY, 1), (DEFENSE, 3)]);
    assert!(journal.progressed(&defending, &rewarded));
    let line = journal
        .line(&rewarded, quest)
        .ok_or("finished Bewitched quest line")?;
    assert!(line.missions.iter().any(|mission| {
        mission.name == "Finish the contribution"
            && mission.text == "You defended the cauldron and earned the reward."
            && mission.done
    }));
    Ok(())
}

/// Entry files repeat ranges, goals, places and ranks that a rule or a content row owns.
#[test]
fn journal_entries_keep_the_ranges_and_values_of_their_owners() -> Result<(), String> {
    use crate::quest::{bewitched, kill_objectives, podzilla, world_callbacks};
    use std::collections::BTreeSet;

    const ASURA: &str = "oteryn:quest.authored.asura_palace_quest";
    const CARTOGRAPHY: &str = "oteryn:quest.authored.cartography_101_quest";
    const SURVEYED: &str = "oteryn:quest-progress/cartography-101/surveyed";
    const ICEBERG: &str = "oteryn:quest.authored.chakoya_iceberg_mini_world_change";

    fn shown(text: &JournalText) -> String {
        match text {
            JournalText::Text(text) => text.clone(),
            JournalText::Template(pieces) => pieces
                .iter()
                .map(|piece| match piece {
                    JournalPiece::Text(text) => text.clone(),
                    JournalPiece::Track(track) | JournalPiece::TrackerCounter(track) => {
                        format!("<{track}>")
                    }
                    JournalPiece::Percentage { track, total } => format!("<{track}%{total}>"),
                })
                .collect(),
        }
    }

    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let declared = |track: &str| {
        lowered
            .catalogue()
            .track(track)
            .ok_or_else(|| format!("unknown track {track}"))
    };
    let election =
        oteryn_gameplay_world_change::owner::civic::rathleton().ok_or("civic election")?;

    // Quest, track, first and last value of the mission, and the words its owner fixes per value.
    let mut rows = Vec::new();
    for counter in [
        "s2/count",
        "s3/count",
        "s4/count",
        "hydra/count",
        "orchid/count",
        "orchid/ruby",
    ] {
        let track = format!("oteryn:quest-progress/engenc/asura/{counter}");
        let goal = declared(&track)?.max;
        let words = vec![(goal, format!(": <{track}>/{goal}."))];
        rows.push((ASURA, track, 0, goal, words));
    }
    let assignment = "oteryn:quest-progress/cartography-101/assignment";
    let survey = format!("<{SURVEYED}%{}>", declared(SURVEYED)?.max);
    rows.push((
        CARTOGRAPHY,
        assignment.to_owned(),
        1,
        declared(assignment)?.max,
        vec![(1, survey)],
    ));
    for landmark in world_callbacks::embedded_callbacks()?
        .iter()
        .filter(|callback| callback.quest == CARTOGRAPHY)
    {
        let (_, name) = landmark.key.rsplit_once('/').ok_or("landmark name")?;
        let at = landmark.selector.position.ok_or("landmark position")?;
        rows.push((
            CARTOGRAPHY,
            format!("oteryn:quest-progress/cartography-101/{name}"),
            0,
            1,
            vec![(0, format!("({}, {}, floor {}).", at.x, at.y, -at.floor))],
        ));
    }
    rows.push((
        kill_objectives::QUEST,
        kill_objectives::PHASE.to_owned(),
        0,
        declared(kill_objectives::PHASE)?.max,
        Vec::new(),
    ));
    for (track, goal) in kill_objectives::OBJECTIVES
        .iter()
        .filter_map(|objective| objective.counter)
    {
        rows.push((kill_objectives::QUEST, track.into(), 1, goal, Vec::new()));
    }
    for step in ["s1", "s2", "s3", "s4"] {
        let track =
            format!("oteryn:quest-progress/authored/chakoya_iceberg_mini_world_change/{step}");
        let (first, last) = (declared(&track)?.initial, declared(&track)?.max);
        rows.push((ICEBERG, track, first, last, Vec::new()));
    }
    let defence = "oteryn:quest-progress/authored/bewitched/defense";
    let last = declared(defence)?.max;
    rows.push((bewitched::QUEST, defence.into(), 0, last, Vec::new()));
    for track in [bewitched::SPIDER_FANGS, bewitched::DRY_WOOD] {
        let goal = declared(track)?.max;
        rows.push((bewitched::QUEST, track.into(), goal, goal, Vec::new()));
    }
    let last = declared(podzilla::TRACK)?.max;
    rows.push((podzilla::QUEST, podzilla::TRACK.into(), 1, last, Vec::new()));
    let mut ranks = Vec::new();
    let mut current = "Unranked";
    for (stage, rank) in (0..).zip(&election.ranks) {
        ranks.push((
            stage,
            format!(
                "{current}. Votes cast: <{}>. Cast {} votes in total and ask Marvin for \
                 promotion to {}.",
                election.spent_track, rank.threshold, rank.title
            ),
        ));
        current = &rank.title;
    }
    let last = i64::try_from(ranks.len()).map_err(|error| error.to_string())?;
    ranks.push((last, format!("You have earned the rank of {current}.")));
    rows.push((
        election.quest.as_str(),
        election.rank_track.clone(),
        0,
        last,
        ranks,
    ));

    let log = loader::load_embedded_quest_log(&lowered)?.content;
    let journals = log.active().quests();
    let quests: BTreeSet<_> = rows.iter().map(|row| row.0).collect();
    let missions: usize = journals
        .iter()
        .filter(|journal| quests.contains(journal.key.as_str()))
        .map(|journal| journal.missions.len())
        .sum();
    assert_eq!((quests.len(), missions), (7, rows.len()));
    for (quest, track, first, last, owned) in rows {
        let mission = journals
            .iter()
            .find(|journal| journal.key == quest)
            .and_then(|journal| journal.missions.iter().find(|row| row.track == track))
            .ok_or_else(|| format!("{quest}: no mission on {track}"))?;
        assert_eq!(
            (mission.start_value, mission.end_value),
            (first, last),
            "{track}"
        );
        for value in first..=last {
            assert!(mission.journal.entry(value).is_some(), "{track} {value}");
        }
        for (value, words) in owned {
            let text = mission.journal.entry(value).map(shown).unwrap_or_default();
            assert!(text.contains(&words), "{track} {value}: {text}");
        }
    }
    Ok(())
}

#[test]
fn annual_vintage_journal_advances_through_the_vat_and_gruffy() -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.authored.annual_autumn_vintage";
    const ACCEPTED: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/s1";
    const BATCH: &str = "oteryn:quest-progress/authored/annual_autumn_vintage/batch";
    let source = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&source)?.content;
    let started = Session::with(&[(ACCEPTED, 1), (BATCH, 0)]);
    let quest = journal
        .titles(&started)
        .into_iter()
        .find_map(|(index, title)| (title == "Annual Autumn Vintage").then_some(index))
        .ok_or("Emilie's accepted assignment must open the Annual Autumn Vintage journal")?;
    for (batch, text, done) in [
        (
            0,
            "Gather ten winterberry bunches and show Emilie at least three to enter the cellar.",
            false,
        ),
        (7, "Winterberry bunches in the mould: 7/10.", false),
        (10, "Tread the berries in the cellar vat.", false),
        (11, "Bring the finished vintage to Gruffy.", false),
        (12, "Gruffy awarded your health and mana potions.", true),
    ] {
        let facts = Session::with(&[(ACCEPTED, 1), (BATCH, batch)]);
        let quest_line = journal.line(&facts, quest).ok_or("vintage quest line")?;
        assert!(quest_line.missions.iter().any(|mission| {
            mission.name == "The winterberry vintage"
                && mission.text == text
                && mission.done == done
        }));
    }
    let original = crate::quest::published_quest_pins::hash(
        b"1a9ca6c544b24963d11d56f936af1d755b7a095bf07abe7301e462711d5a89bb",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(source.catalogue(), QUEST, &original).is_some(),
        "accepted cellar assignments keep their published definition",
    );
    Ok(())
}
#[test]
fn pirate_journal_tracks_boarding_the_torch_and_earning_the_reward() -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.authored.a_pirate_s_death_to_me";
    const START: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/s1";
    const VOYAGE: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/voyage";
    const CAPTURES: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/captures";
    const PIRATES: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/deck-pirates";
    const RATS: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/rats";
    let source = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&source)?.content;
    let started = Session::with(&[(START, 1), (VOYAGE, 0)]);
    let quest = journal
        .titles(&started)
        .into_iter()
        .find_map(|(index, title)| (title == "A Pirate's Death to Me").then_some(index))
        .ok_or("Smaralda's Torch mark must open the voyage journal")?;
    let aboard = Session::with(&[
        (START, 1),
        (VOYAGE, 5),
        (CAPTURES, 5),
        (PIRATES, 2),
        (RATS, 1),
    ]);
    let line = journal.line(&aboard, quest).ok_or("voyage progress")?;
    for (name, text, done) in [
        ("Spectral Scum captured", "5/5.", true),
        ("Lower deck pirates defeated", "2/3.", false),
        ("Ghost Rats dismissed", "1/3.", false),
    ] {
        assert!(
            line.missions
                .iter()
                .any(|m| m.name == name && m.text == text && m.done == done)
        );
    }
    let finished = Session::with(&[
        (START, 1),
        (VOYAGE, 6),
        (CAPTURES, 5),
        (PIRATES, 3),
        (RATS, 3),
    ]);
    let line = journal
        .line(&finished, quest)
        .ok_or("finished voyage journal")?;
    assert!(line.missions.iter().any(|mission| {
        mission.name == "The Torch voyage"
            && mission.text == "Smaralda rewarded you for clearing the lower deck."
            && mission.done
    }));
    let original = crate::quest::published_quest_pins::hash(
        b"b6c4cb0d76991d6d3521a1327d32ae3390f7eeb028aeb6095857fdd9604a53f3",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(source.catalogue(), QUEST, &original).is_some()
    );
    Ok(())
}

#[test]
fn cook_journal_shows_ratha_recovery_and_the_draccoon_reward() -> Result<(), String> {
    const STORY: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/story";
    const ESSENCES: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/essences";
    const BULLWRECK: &str = "oteryn:quest-progress/authored/20_years_a_cook_quest/bulltaur-survey";
    let source = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&source)?.content;
    let quest = |facts: &Session| {
        journal
            .titles(facts)
            .into_iter()
            .find_map(|(index, title)| (title == "20 Years a Cook Quest").then_some(index))
    };
    assert!(quest(&Session::with(&[])).is_none());
    let extraction = Session::with(&[(STORY, 4), (ESSENCES, 2)]);
    let index = quest(&extraction).ok_or("Cheaty's assignment must open the Draccoon journal")?;
    let line = journal.line(&extraction, index).ok_or("Ratha recovery")?;
    assert!(line.missions.iter().any(|mission| {
        mission.name == "Spirit essences recovered"
            && mission.text == "2/3 spirit essences stored."
            && !mission.done
    }));
    let before_controller = Session::with(&[(STORY, 6), (ESSENCES, 3)]);
    assert!(
        journal
            .line(&before_controller, index)
            .ok_or("Bullwreck instructions")?
            .missions
            .iter()
            .all(|mission| mission.name != "Bullwreck")
    );
    let after_controller = Session::with(&[(STORY, 6), (ESSENCES, 3), (BULLWRECK, 1)]);
    assert!(journal.progressed(&before_controller, &after_controller));
    assert!(
        journal
            .line(&after_controller, index)
            .ok_or("completed Bullwreck objective")?
            .missions
            .iter()
            .any(|mission| mission.name == "Bullwreck"
                && mission.done
                && mission.text.contains("bonelord necropolis"))
    );
    let finished = Session::with(&[(STORY, 7), (ESSENCES, 3)]);
    assert!(journal.progressed(&extraction, &finished));
    let line = journal.line(&finished, index).ok_or("Draccoon report")?;
    assert!(line.missions.iter().any(|mission| {
        mission.name == "The Draccoon’s assignment"
            && mission.text.contains("Nimmersatt")
            && mission.done
    }));
    Ok(())
}

#[test]
fn wayland_journal_shows_each_radiant_attire_price_and_the_finished_commission()
-> Result<(), String> {
    const TRACK: &str = "oteryn:quest-progress/questpc7/illuminated/programme";
    const TITLE: &str = "Illuminated Warrior Outfits Quest";
    let source = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&source)?.content;
    assert!(
        !journal
            .titles(&Session::with(&[]))
            .iter()
            .any(|(_, title)| title == TITLE)
    );
    let index = journal
        .titles(&Session::with(&[(TRACK, 0)]))
        .into_iter()
        .find_map(|(index, title)| (title == TITLE).then_some(index))
        .ok_or("Wayland’s accepted commission must appear in the journal")?;
    for (stage, text, done) in [
        (0, "2,500 scraps", false),
        (1, "1,250 scraps for the insignia", false),
        (2, "1,250 scraps for the halo", false),
        (3, "completed the commission", true),
    ] {
        let line = journal
            .line(&Session::with(&[(TRACK, stage)]), index)
            .ok_or("Illuminated Warrior journal line")?;
        assert!(
            line.missions.iter().any(|mission| {
                mission.name == "Wayland’s commission"
                    && mission.text.contains(text)
                    && mission.done == done
            }),
            "stage {stage} must show {text}"
        );
    }
    Ok(())
}

#[test]
fn outfit_journals_follow_their_parent_quest_and_both_addons() -> Result<(), String> {
    const FRONTIER: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/questline";
    const CREST: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/warmaster_addon_1";
    const TRIBAL: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/warmaster_addon_2";
    const EMPEROR: &str = "oteryn:quest-progress/quest/u8_6/wrath_of_the_emperor/mission12";
    const CAPE: &str = "oteryn:quest-progress/wayfarer_outfit";
    const HAT: &str = "oteryn:quest-progress/wayfarer_outfit_1";
    const OPEN: (&str, bool) = ("Open the wardrobe to claim the Warmaster outfit.", false);
    const EARNED: (&str, bool) = ("You earned the Warmaster outfit.", true);
    const NOBORI: (&str, bool) = ("You gave Cael the serpent crest.", true);
    const KABUTO: (&str, bool) = ("You gave Cael the tribal crest.", true);
    const HATTED: (&str, bool) = ("You gave the Crone the sedge hat.", true);
    type Case = (Vec<(&'static str, i64)>, bool, Vec<(&'static str, bool)>);

    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let log = loader::load_embedded_quest_log(&state)?.content;
    // The shown texts and done marks of the listed journal, and whether it reads as completed.
    let warmaster: [Case; 6] = [
        (vec![(FRONTIER, 26)], false, vec![OPEN]),
        (vec![(FRONTIER, 27)], false, vec![EARNED]),
        (vec![(FRONTIER, 29)], false, vec![EARNED]),
        (vec![(FRONTIER, 25), (CREST, 1)], false, vec![NOBORI]),
        (
            vec![(FRONTIER, 26), (CREST, 1), (TRIBAL, 1)],
            false,
            vec![OPEN, NOBORI, KABUTO],
        ),
        (
            vec![(FRONTIER, 28), (CREST, 1), (TRIBAL, 1)],
            true,
            vec![EARNED, NOBORI, KABUTO],
        ),
    ];
    let wayfarer: [Case; 2] = [
        (vec![(HAT, 1)], false, vec![HATTED]),
        (
            vec![(EMPEROR, 1), (CAPE, 1), (HAT, 1)],
            true,
            vec![
                ("You earned the Wayfarer outfit.", true),
                ("You gave the Crone the old cape.", true),
                HATTED,
            ],
        ),
    ];
    for (key, unlisted, cases) in [
        (
            "oteryn:quest.warmaster_outfits_quest",
            (FRONTIER, 25),
            &warmaster[..],
        ),
        (
            "oteryn:quest.wayfarer_outfits_quest",
            (EMPEROR, 0),
            &wayfarer[..],
        ),
    ] {
        let index = log.active().index_of(key).ok_or(key)?;
        let index = u32::try_from(index).map_err(|error| error.to_string())?;
        assert!(!log.is_listed(&Session::with(&[unlisted]), index), "{key}");
        for (tracks, completed, shown) in cases {
            let line = log
                .line(&Session::with(tracks), index)
                .ok_or_else(|| format!("{key}: {tracks:?}"))?;
            let missions: Vec<_> = line
                .missions
                .iter()
                .map(|mission| (mission.text.as_str(), mission.done))
                .collect();
            assert_eq!((line.completed, &missions), (*completed, shown), "{key}");
        }
    }
    Ok(())
}

/// Durability projects each account grant onto the track at the same index.
#[test]
fn crystal_warlord_journal_follows_the_three_account_grants() -> Result<(), String> {
    const KEY: &str = "oteryn:quest.crystal_warlord_outfits_quest";
    let tracks = crate::quest::crystal_warlord::TRACKS;
    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let log = loader::load_embedded_quest_log(&state)?.content;
    let index = log.active().index_of(KEY).ok_or(KEY)?;
    let shown: Vec<_> = log.active().quests()[index]
        .missions
        .iter()
        .map(|mission| (mission.track.as_str(), mission.end_value))
        .collect();
    assert_eq!(shown, tracks.map(|track| (track, 1)));
    let index = u32::try_from(index).map_err(|error| error.to_string())?;
    let [base, cape, shield] = tracks;
    for (granted, expected) in [
        (vec![], None),
        (vec![(cape, 1)], None),
        (vec![(base, 1)], Some((false, 1))),
        (vec![(base, 1), (cape, 1), (shield, 0)], Some((false, 2))),
        (vec![(base, 1), (cape, 1), (shield, 1)], Some((true, 3))),
    ] {
        // A Character's own receipt neither completes nor hides the account's journal.
        for facts in [
            Session::with(&granted),
            Session::with(&granted).state(KEY, "content-1", true),
            Session::with(&granted).state(KEY, "unloaded", false),
        ] {
            let line = log.line(&facts, index);
            let line = line.map(|line| (line.completed, line.missions.len()));
            assert_eq!(line, expected, "{granted:?}");
        }
    }
    Ok(())
}

/// The journal shows every mission without asking the state, so its writers must be shipped.
#[test]
fn make_believe_journal_missions_have_shipped_writers() -> Result<(), String> {
    use crate::quest::make_believe::{CULT_CORPSE_USE, QUEST};
    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    for transition in [
        CULT_CORPSE_USE,
        "oteryn:quest-reward/make-believe/marrow-helping",
        "oteryn:quest-transition/native-kills/make-believe-maior",
        "oteryn:quest-callback/authored-make-believe/step-into-light-portal",
        "oteryn:quest-reward/make-believe/wayland-fate-forge",
    ] {
        let writer = state.catalogue().transition(transition);
        assert!(writer.is_some_and(|it| it.quest == QUEST), "{transition}");
    }
    Ok(())
}

#[test]
fn nightmare_isles_journal_counts_the_island_kill_goal() -> Result<(), String> {
    let goal = crate::quest::native_kill_goals::load()?
        .iter()
        .find(|goal| goal.quest == "oteryn:quest.nightmare_isles_mini_world_change")
        .ok_or("island kill goal")?;
    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let log = loader::load_embedded_quest_log(&state)?.content;
    let mission = log
        .active()
        .quests()
        .iter()
        .find(|journal| journal.key == goal.quest)
        .and_then(|journal| {
            journal
                .missions
                .iter()
                .find(|row| row.track == goal.counter)
        })
        .ok_or("island kill mission")?;
    assert_eq!(
        (mission.start_value, mission.end_value),
        (0, i64::from(goal.count))
    );
    Ok(())
}

#[test]
fn make_believe_journal_follows_the_salgadora_defence_through_pocaros_report() -> Result<(), String>
{
    const STORY: &str = "oteryn:quest-progress/make-believe/story";
    const DEFENCE: &str = "oteryn:quest-progress/make-believe/thalassara";
    let source = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let predecessor = crate::quest::published_quest_pins::hash(
        b"3efa6a339c59b388b64f62f51d5c1ba850a8fb952cd3408478ed4cdb27e34b2b",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(
            source.catalogue(),
            "oteryn:quest.authored.make_believe_quest",
            &predecessor
        )
        .is_some(),
        "the published Venore programme can continue with Pocaro"
    );
    let journal = loader::load_embedded_quest_log(&source)?.content;
    let arrived = Session::with(&[(STORY, 3)]);
    let index = journal
        .titles(&arrived)
        .into_iter()
        .find_map(|(index, title)| (title == "Make Believe").then_some(index))
        .ok_or("Make Believe journal")?;
    assert!(
        journal
            .line(&arrived, index)
            .ok_or("arrival journal")?
            .missions
            .iter()
            .all(|mission| mission.name != "Defend Salgadora")
    );
    for (stage, text, done) in [
        (1, "Moonspawn Juggernaut", false),
        (2, "Tell Mayor Pocaro", false),
        (3, "Recifar", true),
    ] {
        let line = journal
            .line(&Session::with(&[(STORY, 3), (DEFENCE, stage)]), index)
            .ok_or("defence journal")?;
        assert!(
            line.missions.iter().any(|mission| {
                mission.name == "Defend Salgadora"
                    && mission.text.contains(text)
                    && mission.done == done
            }),
            "defence stage {stage} must show {text}"
        );
    }
    Ok(())
}

#[test]
fn make_believe_journal_shows_the_live_venore_crate_disguise() -> Result<(), String> {
    const STORY: &str = "oteryn:quest-progress/make-believe/story";
    const WAREHOUSE: &str = "oteryn:quest-progress/make-believe/storehouse";
    const CAUGHT: &str = "oteryn:quest-progress/make-believe/storehouse-caught";
    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let predecessor = crate::quest::published_quest_pins::hash(
        b"0136ec43f5ce512d13466ccd897d39973cefa0358d2ebb0a6fa15dabeb4cbea3",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(
            state.catalogue(),
            "oteryn:quest.authored.make_believe_quest",
            &predecessor
        )
        .is_some(),
        "Salgadora saves keep their earned progress after the warehouse opens"
    );
    let journal = loader::load_embedded_quest_log(&state)?.content;
    let ready = Session::with(&[(STORY, 2)]);
    let quest = journal
        .titles(&ready)
        .into_iter()
        .find_map(|(index, title)| (title == "Make Believe").then_some(index))
        .ok_or("Make Believe journal")?;
    assert!(
        journal
            .line(&ready, quest)
            .ok_or("storehouse briefing")?
            .missions
            .iter()
            .any(|mission| mission.name == "Passage to Thalassara"
                && mission.text == "Enter the Venore storehouse and use the cargo crate."
                && !mission.done)
    );
    let disguised = Session::with(&[(STORY, 2), (WAREHOUSE, 1)]);
    assert!(
        journal
            .line(&disguised, quest)
            .ok_or("cargo crate journal")?
            .missions
            .iter()
            .any(|mission| mission.name == "Venore Storehouse"
                && mission.text == "You are disguised as a cargo crate. Keep out of sight."
                && !mission.done)
    );
    let arrived = Session::with(&[(STORY, 3), (WAREHOUSE, 2)]);
    assert!(
        journal
            .line(&arrived, quest)
            .ok_or("Salgadora journal")?
            .missions
            .iter()
            .any(|mission| mission.name == "Venore Storehouse"
                && mission.text == "You boarded the supply ship and reached Salgadora."
                && mission.done)
    );
    let caught = Session::with(&[(STORY, 2), (CAUGHT, 1)]);
    assert!(
        journal
            .line(&caught, quest)
            .ok_or("warehouse retry")?
            .missions
            .iter()
            .any(|mission| mission.name == "Return to the Storehouse"
                && mission.text.contains("pay 500 gold")
                && !mission.done)
    );
    Ok(())
}

#[test]
fn marapur_research_journal_follows_saraki_and_udu() -> Result<(), String> {
    const STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";
    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&state)?.content;
    let started = Session::with(&[(STORY, 1)]);
    let index = journal
        .titles(&started)
        .into_iter()
        .find_map(|(index, title)| (title == "Shards of a Broken Moon").then_some(index))
        .ok_or("Shards journal")?;
    assert!(journal.line(&Session::with(&[(STORY, 0)]), index).is_none());
    for (stage, expected, done) in [
        (1, "Measure the tides", false),
        (2, "Tell Udu", false),
        (3, "Emerald Gardens", true),
    ] {
        let progress = Session::with(&[(STORY, stage)]);
        let line = journal.line(&progress, index).ok_or("Marapur research")?;
        assert!(line.missions.iter().any(|mission| {
            mission.name == "Research in Marapur"
                && mission.text.contains(expected)
                && mission.done == done
        }));
    }
    for (stage, expected, done) in [
        (3, "Find the crater", false),
        (4, "Tell Sharai", false),
        (5, "silver runes", false),
        (6, "Explore the sunken citadel", false),
        (7, "You found the moon shard", true),
    ] {
        let progress = Session::with(&[(STORY, stage)]);
        let line = journal.line(&progress, index).ok_or("Sunken Citadel")?;
        assert!(line.missions.iter().any(|mission| {
            mission.name == "The Sunken Citadel"
                && mission.text.contains(expected)
                && mission.done == done
        }));
    }
    Ok(())
}

#[test]
fn citadel_journal_tracks_javalas_key_and_entry_to_the_lower_halls() -> Result<(), String> {
    const STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";
    let state = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&state)?.content;
    let index = journal
        .titles(&Session::with(&[(STORY, 7)]))
        .into_iter()
        .find_map(|(index, title)| (title == "Shards of a Broken Moon").then_some(index))
        .ok_or("Shards journal")?;
    for (stage, expected, done) in [
        (7, "Try the stone door", false),
        (
            8,
            "Use the red door to the left and follow the voice north to Javala.",
            false,
        ),
        (9, "Use Javala's key", false),
        (10, "You used Javala's key", true),
    ] {
        let progress = Session::with(&[(STORY, stage)]);
        let line = journal.line(&progress, index).ok_or("Citadel laboratory")?;
        assert!(
            line.missions.iter().any(|mission| {
                mission.name == "A Dangerous Alliance"
                    && mission.text.contains(expected)
                    && mission.done == done
            }),
            "stage {stage} did not present the key's outcome"
        );
    }
    Ok(())
}

// A Grizzly Adams hunt counter changes the tracker line without a quest log
// advance notice; only the task's start and report stages advance the journal.
#[test]
fn crocodile_kill_updates_tracker_without_advancing_journal()
-> Result<(), Box<dyn std::error::Error>> {
    use super::super::grizzly_adams::{self as grizzly, GrizzlyAction, GrizzlyActor};

    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let journal = loader::load_embedded_quest_log(&lowered)?.content;
    let index = journal
        .active()
        .index_of(grizzly::QUEST)
        .ok_or("Grizzly journal")?;
    let task = grizzly::task_by_name("Crocodiles").ok_or("Crocodiles task")?;
    let task_id = u32::from(task.id);
    let before = Session::with(&[
        (&grizzly::storage_track(grizzly::JOIN_STORAGE), 1),
        (&grizzly::storage_track(grizzly::QUEST_LOG_STORAGE), 0),
        (
            &grizzly::storage_track(grizzly::QUEST_STORAGE_BASE + task_id),
            1,
        ),
        (
            &grizzly::storage_track(grizzly::KILLS_STORAGE_BASE + task_id),
            0,
        ),
        (
            &grizzly::storage_track(grizzly::KILL_COUNTER_BASE + task_id),
            0,
        ),
    ]);
    let kill = grizzly::plan_action(
        &before.tracks,
        GrizzlyActor {
            level: 6,
            premium: true,
            level_after_reward: None,
        },
        &GrizzlyAction::KillCreature {
            task_id: task.id,
            creature: task
                .creatures
                .first()
                .ok_or("Crocodiles creature")?
                .name
                .clone(),
            observed_revision: 1,
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let mut after = Session::with(&[]);
    after.tracks.clone_from(&before.tracks);
    for change in kill.changes {
        after.tracks.insert(change.track, change.after);
    }
    assert!(!journal.progressed(&before, &after));
    let line = journal
        .line(&after, u32::try_from(index)?)
        .ok_or("visible Grizzly journal")?;
    assert!(line.missions.iter().any(|mission| {
        mission
            .text
            .contains(&format!("Hunted {}: 1/{}.", task.name, task.required))
    }));
    Ok(())
}
