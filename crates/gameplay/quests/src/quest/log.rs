//! The quest log catalogue and its projection over the session copy (QUEST-GATE-0 §7;
//! QUEST-LOG-WIRE-1).
//!
//! [`QuestLogCatalogue`] holds, for one content revision, what the log shows of each quest: its
//! kind, whether it is shown in the log, its `start` track and value, `hide_when_completed`, and its
//! missions (one track each, `[start_value, end_value]`, a name and a journal). It is checked
//! against that revision's [`QuestStateCatalogue`]: every quest is declared, every track it names
//! is declared, and each mission's track belongs to its quest. [`loader`] composes the merged
//! QUEST-CONTENT-2 journal sources against those admitted tracks.
//!
//! [`QuestLogContent`] is the active catalogue with the earlier revisions still loadable. The
//! projection is computed from the session copy ([`QuestLogFacts`]) and never stored:
//! - a storyline quest shown in the log is listed once its `start` track reaches its value;
//!   `reward_only` and `script_only` quests are never listed;
//! - a quest is completed when its state has its completed receipt; one flagged
//!   `hide_when_completed` then leaves the list;
//! - a mission is shown while its track lies in `[start_value, end_value]`, and done at
//!   `end_value`, or from its `done_from`, with the journal entry for the current value;
//! - a journal that shows a part of a parent quest is completed when every mission is done, and
//!   also listed when any mission is;
//! - an in-progress quest (a state with no completed receipt) resolves against its pinned
//!   revision; a quest with no state, and a completed one, against the active revision. A pinned
//!   revision that is not loadable hides the quest (fail closed).
//!
//! Quests are canonical indexes per content generation: the position in the active catalogue's
//! ascending Oteryn keys. Missions are indexed by their position in their quest's revision.
//!
//! The projection uses `std` only; the pure content loader also uses serde and SHA-256.

#[cfg(test)]
mod civic;
mod journal_source;
pub mod loader;
mod source_texts;
mod stage_projection;
mod travelling_trader;

use std::collections::BTreeMap;

use super::{QuestStateCatalogue, valid_quest_key};

/// `QUESTGATE0-RL-07`: quests the log can list.
pub const QUESTGATE0_RL_07: usize = 1024;
/// `QUESTGATE0-RL-08`: missions per quest.
pub const QUESTGATE0_RL_08: usize = 128;
/// `QUESTGATE0-RL-08-NAME`: UTF-8 bytes of a mission name.
pub const QUESTGATE0_RL_08_NAME: usize = 128;
/// `QUESTGATE0-RL-08-TEXT`: UTF-8 bytes of a journal text, each counter counted at its longest.
pub const QUESTGATE0_RL_08_TEXT: usize = 1024;
/// The longest decimal `i64`, the bytes a template counter takes at most.
pub const COUNTER_BYTES: usize = 20;

/// The quest kinds of the authoring format; only storyline quests have missions in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestLogKind {
    Storyline,
    RewardOnly,
    ScriptOnly,
}

/// One piece of a journal template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalPiece {
    Text(String),
    /// A counter: the track's value in decimal.
    Track(String),
    /// A counter shown in the tracker whose changes do not trigger an advance notice.
    TrackerCounter(String),
    /// Completed units as a whole percentage, bounded by the authored total.
    Percentage {
        track: String,
        total: i64,
    },
}

/// One journal entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalText {
    Text(String),
    Template(Vec<JournalPiece>),
}

/// A mission's journal (format §3.2): none, one text for every value, or one per stage value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestJournal {
    None,
    Fixed(JournalText),
    PerStage(BTreeMap<i64, JournalText>),
}

impl QuestJournal {
    fn entry(&self, value: i64) -> Option<&JournalText> {
        match self {
            Self::None => None,
            Self::Fixed(text) => Some(text),
            Self::PerStage(stages) => stages.get(&value),
        }
    }
}

/// One mission: its track and the range in which it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogMission {
    pub name: String,
    pub track: String,
    pub start_value: i64,
    pub end_value: i64,
    pub journal: QuestJournal,
}

/// What the log shows of one quest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogQuest {
    pub key: String,
    pub title: String,
    pub kind: QuestLogKind,
    pub shown_in_quest_log: bool,
    /// The track and the value it must reach for the quest to be listed.
    pub start: Option<(String, i64)>,
    /// Outfit and addon quests leave the list once completed.
    pub hide_when_completed: bool,
    pub missions: Vec<QuestLogMission>,
}

impl QuestLogQuest {
    /// A storyline quest shown in the log with a start: the only quests ever listed.
    fn listable(&self) -> bool {
        self.kind == QuestLogKind::Storyline && self.shown_in_quest_log && self.start.is_some()
    }

    /// Each mission's name bytes and its longest journal text, the worst case of its line
    /// (`QUESTGATE0-RL-08-BYTES`, checked where the line is encoded).
    pub fn worst_case_missions(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.missions.iter().map(|mission| {
            let text = match &mission.journal {
                QuestJournal::None => 0,
                QuestJournal::Fixed(text) => worst_case_text_bytes(text),
                QuestJournal::PerStage(stages) => stages
                    .values()
                    .map(worst_case_text_bytes)
                    .max()
                    .unwrap_or(0),
            };
            (mission.name.len(), text)
        })
    }
}

/// A catalogue that breaks a §7 rule or a bound; the whole catalogue does not load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestLogCatalogueError {
    /// A quest the state catalogue of the same revision does not declare.
    UnknownQuest(String),
    DuplicateQuest(String),
    /// A track the state catalogue does not declare, or a mission or start track of another
    /// quest.
    UnknownTrack(String),
    /// An empty or over-long name, an inverted range, or a journal text over its bound.
    InvalidMission(String),
    /// More than `QUESTGATE0-RL-08` missions, or more than `QUESTGATE0-RL-07` listable quests.
    CapacityExceeded,
}

/// What a journal states about its quest beyond the missions it shows. Entry files set it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct JournalRules {
    /// The journal shows a part of this quest, on its tracks. It is completed when every mission
    /// is done, and also listed when any mission is.
    parent: Option<String>,
    /// The journal shows only tracks that durability projects from an account grant. No Character
    /// state completes it: it is completed when every mission's track is at its last value.
    projected: bool,
    /// By mission name: the value from which a mission is done while its range goes on.
    done_from: BTreeMap<String, i64>,
}

/// The log of one content revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogCatalogue {
    content_revision: String,
    /// In ascending key order: the position is the canonical quest index.
    quests: Vec<QuestLogQuest>,
    /// The declared initial value of every track a quest of the log reads.
    initial: BTreeMap<String, i64>,
    /// By quest key.
    rules: BTreeMap<String, JournalRules>,
}

impl QuestLogCatalogue {
    /// Check every quest and track against `state`, the same revision's state catalogue.
    pub fn new(
        state: &QuestStateCatalogue,
        quests: Vec<QuestLogQuest>,
    ) -> Result<Self, QuestLogCatalogueError> {
        Self::with_rules(state, quests, BTreeMap::new())
    }

    fn with_rules(
        state: &QuestStateCatalogue,
        quests: Vec<QuestLogQuest>,
        rules: BTreeMap<String, JournalRules>,
    ) -> Result<Self, QuestLogCatalogueError> {
        use QuestLogCatalogueError as E;
        let mut by_key = BTreeMap::new();
        let mut initial = BTreeMap::new();
        for quest in quests {
            let rule = rules.get(&quest.key);
            let parent = rule.and_then(|rule| rule.parent.as_deref());
            let projected = rule.is_some_and(|rule| rule.projected);
            // A part of a declared quest needs no definition of its own.
            if !valid_quest_key(&quest.key)
                || state
                    .definition_hash(&quest.key)
                    .or_else(|| state.definition_hash(parent?))
                    .is_none()
            {
                return Err(E::UnknownQuest(quest.key));
            }
            if quest.title.is_empty()
                || quest.title.len() > QUESTGATE0_RL_08_NAME
                || quest.title.contains('\0')
                || quest.missions.len() > QUESTGATE0_RL_08
            {
                return Err(E::CapacityExceeded);
            }
            let mut own = |track: &str| match state.track(track) {
                Some(declared)
                    if declared.quest == quest.key
                        || parent.is_some_and(|parent| declared.quest == parent) =>
                {
                    initial.insert(track.to_owned(), declared.initial);
                    Ok(())
                }
                // Voucher progress is a read-only projection of account grants.
                // It has no durable QuestState writer or definition-pin change.
                None if projected && super::crystal_warlord::TRACKS.contains(&track) => {
                    initial.insert(track.to_owned(), 0);
                    Ok(())
                }
                _ => Err(E::UnknownTrack(track.to_owned())),
            };
            if let Some((track, _)) = &quest.start {
                own(track)?;
            }
            for mission in &quest.missions {
                own(&mission.track)?;
            }
            for mission in &quest.missions {
                if mission.name.is_empty()
                    || mission.name.len() > QUESTGATE0_RL_08_NAME
                    || mission.start_value > mission.end_value
                {
                    return Err(E::InvalidMission(mission.name.clone()));
                }
                let texts: Vec<&JournalText> = match &mission.journal {
                    QuestJournal::None => Vec::new(),
                    QuestJournal::Fixed(text) => vec![text],
                    QuestJournal::PerStage(stages) => stages.values().collect(),
                };
                for text in texts {
                    if worst_case_text_bytes(text) > QUESTGATE0_RL_08_TEXT {
                        return Err(E::InvalidMission(mission.name.clone()));
                    }
                    if let JournalText::Template(pieces) = text {
                        for piece in pieces {
                            let track = match piece {
                                JournalPiece::Text(_) => continue,
                                JournalPiece::Track(track)
                                | JournalPiece::TrackerCounter(track) => track,
                                JournalPiece::Percentage { track, total } => {
                                    if *total <= 0 {
                                        return Err(E::InvalidMission(mission.name.clone()));
                                    }
                                    track
                                }
                            };
                            let declared = state
                                .track(track)
                                .ok_or_else(|| E::UnknownTrack(track.clone()))?;
                            initial.insert(track.clone(), declared.initial);
                        }
                    }
                }
            }
            if by_key.contains_key(&quest.key) {
                return Err(E::DuplicateQuest(quest.key));
            }
            by_key.insert(quest.key.clone(), quest);
        }
        if by_key.values().filter(|quest| quest.listable()).count() > QUESTGATE0_RL_07
            || by_key.len() > u32::MAX as usize
        {
            return Err(E::CapacityExceeded);
        }
        Ok(Self {
            content_revision: state.content_revision().to_owned(),
            quests: by_key.into_values().collect(),
            initial,
            rules,
        })
    }

    #[must_use]
    pub fn content_revision(&self) -> &str {
        &self.content_revision
    }

    /// Every quest in canonical index order.
    #[must_use]
    pub fn quests(&self) -> &[QuestLogQuest] {
        &self.quests
    }

    fn index_of(&self, key: &str) -> Option<usize> {
        self.quests
            .binary_search_by(|quest| quest.key.as_str().cmp(key))
            .ok()
    }

    fn done_value(&self, quest: &str, mission: &QuestLogMission) -> i64 {
        self.rules
            .get(quest)
            .and_then(|rules| rules.done_from.get(&mission.name))
            .copied()
            .unwrap_or(mission.end_value)
    }

    /// The copy's value of `track`, or the declared initial value when it has no row. `None`
    /// for a track this revision does not declare: it never reads as an initial value.
    fn value(&self, facts: &(impl QuestLogFacts + ?Sized), track: &str) -> Option<i64> {
        let initial = *self.initial.get(track)?;
        let value = facts
            .track_value(track)
            .or_else(|| {
                super::venore_predecessor::is_job_stage(track)
                    .then(|| facts.track_value(super::venore_predecessor::STAGE))
                    .flatten()
                    .and_then(super::venore_predecessor::inherited_job_stage)
            })
            .unwrap_or(initial);
        let value = stage_projection::journal_value(track, value, facts);
        let value = magic_sword_journal_value(track, value, facts);
        Some(travelling_trader::journal_value(track, value, facts))
    }
}

// The numbered door has its own durable owner. Crossing the corridor after
// opening it advances the quest stage and marks the journal's passage complete.
fn magic_sword_journal_value(
    track: &str,
    value: i64,
    facts: &(impl QuestLogFacts + ?Sized),
) -> i64 {
    let Ok(data) = PROJECTIONS.as_ref() else {
        return value;
    };
    if data.sword_thresholds.iter().any(|(key, threshold)| {
        key == track
            && facts
                .track_value(&data.sword_stage)
                .is_some_and(|stage| stage >= *threshold)
    }) {
        data.sword_credit
    } else {
        value
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Projections {
    quest_prefix: String,
    progress_prefix: String,
    bloody_tusks_source: String,
    bloody_tusks_prefix: String,
    grizzly_start: i64,
    addon_quest: String,
    addon_mission: String,
    addon_progress: String,
    stage_projections: BTreeMap<String, stage_projection::Projection>,
    sword_stage: String,
    sword_credit: i64,
    sword_thresholds: Vec<(String, i64)>,
    trader_stage: String,
    trader_prefix: String,
    trader_first: i64,
    trader_last: i64,
    trader_missions: Vec<travelling_trader::Mission>,
}

static PROJECTIONS: std::sync::LazyLock<Result<Projections, String>> =
    std::sync::LazyLock::new(|| {
        let data: Projections = serde_json::from_str(include_str!(
            "../../../../../content/quests/journal-projections.json"
        ))
        .map_err(|error| error.to_string())?;
        let mut tracks = std::collections::BTreeSet::new();
        let mut missions = std::collections::BTreeSet::new();
        if data
            .sword_thresholds
            .iter()
            .any(|(key, _)| !tracks.insert(key))
            || data.trader_first > data.trader_last
            || data
                .trader_missions
                .iter()
                .any(|row| row.minimum > row.maximum || !missions.insert(&row.mission))
        {
            return Err("duplicate journal projection or inverted range".into());
        }
        Ok(data)
    });

/// The longest a journal text renders to: its text pieces and each counter at its longest.
#[must_use]
pub fn worst_case_text_bytes(text: &JournalText) -> usize {
    match text {
        JournalText::Text(text) => text.len(),
        JournalText::Template(pieces) => pieces
            .iter()
            .map(|piece| match piece {
                JournalPiece::Text(text) => text.len(),
                JournalPiece::Track(_) | JournalPiece::TrackerCounter(_) => COUNTER_BYTES,
                JournalPiece::Percentage { .. } => 4,
            })
            .sum(),
    }
}

/// The active catalogue and the earlier revisions in-progress quests may be pinned to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogContent {
    active: QuestLogCatalogue,
    pinned: BTreeMap<String, QuestLogCatalogue>,
}

impl QuestLogContent {
    /// `pinned` are the loadable earlier revisions; one with the active revision is ignored.
    #[must_use]
    pub fn new(active: QuestLogCatalogue, pinned: Vec<QuestLogCatalogue>) -> Self {
        let pinned = pinned
            .into_iter()
            .filter(|catalogue| catalogue.content_revision != active.content_revision)
            .map(|catalogue| (catalogue.content_revision.clone(), catalogue))
            .collect();
        Self { active, pinned }
    }

    #[must_use]
    pub fn active(&self) -> &QuestLogCatalogue {
        &self.active
    }

    /// Every catalogue: the active one first.
    pub fn catalogues(&self) -> impl Iterator<Item = &QuestLogCatalogue> {
        std::iter::once(&self.active).chain(self.pinned.values())
    }

    /// Install a journal whose track is projected by an external World owner.
    pub fn install_projected_quest(
        &mut self,
        quest: QuestLogQuest,
        track: super::QuestTrack,
    ) -> Result<(), QuestLogCatalogueError> {
        let state =
            QuestStateCatalogue::new(self.active.content_revision.clone(), vec![track], vec![])
                .map_err(|_| QuestLogCatalogueError::UnknownQuest(quest.key.clone()))?;
        let checked = QuestLogCatalogue::new(&state, vec![quest.clone()])?;
        let found = self
            .active
            .quests
            .binary_search_by(|row| row.key.cmp(&quest.key));
        if let Ok(index) = found {
            self.active.quests[index] = quest;
        } else {
            if self
                .active
                .quests
                .iter()
                .filter(|row| row.listable())
                .count()
                >= QUESTGATE0_RL_07
            {
                return Err(QuestLogCatalogueError::CapacityExceeded);
            }
            self.active
                .quests
                .insert(found.unwrap_or_else(|index| index), quest);
        }
        self.active.initial.extend(checked.initial);
        Ok(())
    }

    fn revision(&self, content_revision: &str) -> Option<&QuestLogCatalogue> {
        if content_revision == self.active.content_revision {
            Some(&self.active)
        } else {
            self.pinned.get(content_revision)
        }
    }
}

/// One quest's state in the session copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuestLogState<'a> {
    pub pinned_content_revision: &'a str,
    pub completed: bool,
}

/// What the projection reads: the session copy.
pub trait QuestLogFacts {
    /// The copy's stored value of `track`; `None` when it has no row.
    fn track_value(&self, track: &str) -> Option<i64>;
    /// Raymond paid for a hunt after all three hideout visits.
    fn pirate_repeat_reported(&self) -> bool {
        false
    }
    /// The Character's state for `quest`; `None` when it has none.
    fn quest_state(&self, quest: &str) -> Option<QuestLogState<'_>>;
}

/// One listed quest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListedQuest {
    pub index: u32,
    pub completed: bool,
}

/// One visible mission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleMission {
    pub index: u32,
    pub name: String,
    pub text: String,
    pub done: bool,
}

/// One listed quest's visible missions in ascending mission index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedLine {
    pub index: u32,
    pub completed: bool,
    pub missions: Vec<VisibleMission>,
}

impl QuestLogContent {
    /// The revision and record quest `index` resolves against, with its completion, when it is
    /// listed (§7); `None` otherwise.
    fn listed(
        &self,
        facts: &(impl QuestLogFacts + ?Sized),
        index: u32,
    ) -> Option<(&QuestLogCatalogue, &QuestLogQuest, bool)> {
        let active = self.active.quests.get(usize::try_from(index).ok()?)?;
        let projected = self
            .active
            .rules
            .get(&active.key)
            .is_some_and(|rules| rules.projected);
        let (catalogue, completed) = match facts.quest_state(&active.key) {
            // The account owns the outfit and both addons. Individual Character
            // exchange receipts do not complete this journal.
            _ if projected => (
                &self.active,
                !active.missions.is_empty()
                    && active.missions.iter().all(|mission| {
                        facts.track_value(&mission.track) == Some(mission.end_value)
                    }),
            ),
            None => (&self.active, false),
            Some(state) if state.completed => (&self.active, true),
            Some(state) => (self.revision(state.pinned_content_revision)?, false),
        };
        let quest = &catalogue.quests[catalogue.index_of(&active.key)?];
        let part = catalogue
            .rules
            .get(&quest.key)
            .is_some_and(|rules| rules.parent.is_some());
        let reached = |mission: &QuestLogMission| {
            catalogue
                .value(facts, &mission.track)
                .is_some_and(|saved| saved >= catalogue.done_value(&quest.key, mission))
        };
        let completed = completed
            || (part && !quest.missions.is_empty() && quest.missions.iter().all(reached))
            || (quest.key == super::arena_completion::JOURNAL_QUEST
                && super::arena_completion::JOURNAL_TRACKS
                    .iter()
                    .all(|track| catalogue.value(facts, track) == Some(2)));
        if !quest.listable() || (completed && quest.hide_when_completed) {
            return None;
        }
        let (track, at_least) = quest.start.as_ref()?;
        let started = if quest.key == super::venore_predecessor::QUEST {
            // Norman's three jobs can be accepted independently.
            quest.missions.iter().any(|mission| {
                catalogue
                    .value(facts, &mission.track)
                    .is_some_and(|value| value >= mission.start_value)
            })
        } else {
            catalogue.value(facts, track)? >= *at_least
                || (part && quest.missions.iter().any(reached))
        };
        started.then_some((catalogue, quest, completed))
    }

    /// Detect a committed update to a journal start, completion, mission track or rendered value.
    pub fn progressed(
        &self,
        before: &(impl QuestLogFacts + ?Sized),
        after: &(impl QuestLogFacts + ?Sized),
    ) -> bool {
        self.active.quests.iter().any(|active| {
            let after_state = after.quest_state(&active.key);
            let catalogue = match after_state {
                Some(state) if !state.completed => self.revision(state.pinned_content_revision),
                _ => Some(&self.active),
            };
            let Some(catalogue) = catalogue else {
                return false;
            };
            let Some(index) = catalogue.index_of(&active.key) else {
                return false;
            };
            let quest = &catalogue.quests[index];
            let Some((track, start)) = quest.start.as_ref().filter(|_| quest.listable()) else {
                return false;
            };
            let old = catalogue.value(before, track);
            let new = catalogue.value(after, track);
            let started = new.is_some_and(|value| value >= *start);
            let completed = after_state.is_some_and(|state| state.completed);
            let in_progress = started && !completed;
            (old != new && new == Some(*start))
                || (before
                    .quest_state(&active.key)
                    .is_some_and(|state| state.completed)
                    != completed
                    && started)
                || quest.missions.iter().any(|mission| {
                    let Some(value) = catalogue.value(after, &mission.track).filter(|&value| {
                        (mission.start_value..=mission.end_value).contains(&value)
                    }) else {
                        return false;
                    };
                    catalogue.value(before, &mission.track) != Some(value)
                        || (in_progress
                            && match mission.journal.entry(value) {
                                Some(JournalText::Template(pieces)) => {
                                    pieces.iter().any(|piece| match piece {
                                        JournalPiece::Track(track)
                                        | JournalPiece::Percentage { track, .. } => {
                                            catalogue.value(before, track)
                                                != catalogue.value(after, track)
                                        }
                                        JournalPiece::Text(_) | JournalPiece::TrackerCounter(_) => {
                                            false
                                        }
                                    })
                                }
                                _ => false,
                            })
                })
        })
    }

    /// The quest list: every listed quest in ascending index.
    #[must_use]
    pub fn list(&self, facts: &(impl QuestLogFacts + ?Sized)) -> Vec<ListedQuest> {
        (0..self.active.quests.len())
            .filter_map(|index| {
                let index = u32::try_from(index).ok()?;
                let (_, _, completed) = self.listed(facts, index)?;
                Some(ListedQuest { index, completed })
            })
            .collect()
    }

    /// Titles resolve against the same active or pinned revision as the visible mission line.
    pub fn titles(&self, facts: &(impl QuestLogFacts + ?Sized)) -> Vec<(u32, String)> {
        self.list(facts)
            .into_iter()
            .filter_map(|entry| {
                let (_, quest, _) = self.listed(facts, entry.index)?;
                Some((entry.index, quest.title.clone()))
            })
            .collect()
    }

    /// Quest `index`'s line when it is listed; `None` for an unknown or unlisted index.
    #[must_use]
    pub fn line(&self, facts: &(impl QuestLogFacts + ?Sized), index: u32) -> Option<ProjectedLine> {
        let (catalogue, quest, completed) = self.listed(facts, index)?;
        let mut missions = Vec::new();
        for (position, mission) in quest.missions.iter().enumerate() {
            let value = catalogue.value(facts, &mission.track)?;
            let value =
                super::grizzly_adams::regional_tasks::journal_value(&mission.track, value, facts);
            if !(mission.start_value..=mission.end_value).contains(&value) {
                continue;
            }
            let text = match mission.journal.entry(value) {
                None => String::new(),
                Some(JournalText::Text(text)) => text.clone(),
                Some(JournalText::Template(pieces)) => {
                    let mut text = String::new();
                    for piece in pieces {
                        match piece {
                            JournalPiece::Text(part) => text.push_str(part),
                            JournalPiece::Track(track) | JournalPiece::TrackerCounter(track) => {
                                text.push_str(&catalogue.value(facts, track)?.to_string());
                            }
                            JournalPiece::Percentage { track, total } => {
                                let value =
                                    i128::from(catalogue.value(facts, track)?.clamp(0, *total));
                                let percent = value * 100 / i128::from(*total);
                                text.push_str(&format!("{percent}%"));
                            }
                        }
                    }
                    text
                }
            };
            missions.push(VisibleMission {
                index: u32::try_from(position).ok()?,
                name: mission.name.clone(),
                text,
                done: value >= catalogue.done_value(&quest.key, mission),
            });
        }
        Some(ProjectedLine {
            index,
            completed,
            missions,
        })
    }

    /// Whether quest `index` is listed.
    #[must_use]
    pub fn is_listed(&self, facts: &(impl QuestLogFacts + ?Sized), index: u32) -> bool {
        self.listed(facts, index).is_some()
    }
}

#[cfg(test)]
mod tests;
