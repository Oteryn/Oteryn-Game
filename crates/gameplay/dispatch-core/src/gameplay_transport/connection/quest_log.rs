//! Core part of `gameplay_transport::connection::quest_log`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::quest_tracker::QuestTrackerEntry;
use oteryn_gameplay_quests::quest::log::ProjectedLine;
use oteryn_gameplay_quests::quest::log::QuestLogContent;
use oteryn_gameplay_quests::quest::log::QuestLogFacts;
use oteryn_protocol_oteryn::quest_log::MAX_QUEST_LINE_BYTES;
use oteryn_protocol_oteryn::quest_log::MAX_QUEST_LOG_QUERIES_PER_SECOND;
use oteryn_protocol_oteryn::quest_log::MAX_TRACKED_MISSIONS;
use oteryn_protocol_oteryn::quest_log::MAX_TRACKED_QUESTS;
use oteryn_protocol_oteryn::quest_log::QuestLine;
use oteryn_protocol_oteryn::quest_log::QuestMission;
use oteryn_protocol_oteryn::quest_log::TrackedMission;
use oteryn_protocol_oteryn::quest_log::worst_case_line_bytes;
use std::sync::Arc;
use tokio::time::Duration;
use tokio::time::Instant;

/// `QUESTGATE0-RL-09`: queries per [`QUEST_LOG_QUERY_WINDOW`].
pub const QUEST_LOG_QUERY_WINDOW: Duration = Duration::from_secs(1);

/// The sliding window of `QUESTGATE0-RL-09`: the instants of the last queries. `Copy` so it
/// travels with the session continuity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryWindow(pub [Option<Instant>; MAX_QUEST_LOG_QUERIES_PER_SECOND]);

impl QueryWindow {
    pub const EMPTY: Self = Self([None; MAX_QUEST_LOG_QUERIES_PER_SECOND]);

    /// Whether one more query fits the window ending at `now`; if so it is recorded.
    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < QUEST_LOG_QUERY_WINDOW)
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

/// The tracked quest indexes in the order the client tracked them: at most `QUESTGATE0-RL-06`,
/// distinct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedQuests {
    pub indexes: [u32; MAX_TRACKED_QUESTS],
    pub len: usize,
}

impl TrackedQuests {
    pub const NONE: Self = Self {
        indexes: [0; MAX_TRACKED_QUESTS],
        len: 0,
    };

    /// `None` over the bound; the query codec already refuses it and repeated indexes.
    pub fn new(indexes: &[u32]) -> Option<Self> {
        let mut tracked = Self::NONE;
        tracked
            .indexes
            .get_mut(..indexes.len())?
            .copy_from_slice(indexes);
        tracked.len = indexes.len();
        Some(tracked)
    }

    pub fn as_slice(&self) -> &[u32] {
        &self.indexes[..self.len]
    }
}

/// The mission selection survives connection replacement like the legacy tracker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackedMissions {
    pub pairs: [TrackedMission; MAX_TRACKED_MISSIONS],
    pub len: usize,
}

impl TrackedMissions {
    pub const NONE: Self = Self {
        pairs: [TrackedMission {
            quest_index: 0,
            mission_index: 0,
        }; MAX_TRACKED_MISSIONS],
        len: 0,
    };

    pub fn new(pairs: &[TrackedMission]) -> Option<Self> {
        let mut tracked = Self::NONE;
        tracked.pairs.get_mut(..pairs.len())?.copy_from_slice(pairs);
        tracked.len = pairs.len();
        Some(tracked)
    }

    pub fn project(self, source: &QuestLogSource) -> Vec<QuestLine> {
        self.pairs[..self.len]
            .iter()
            .filter_map(|pair| {
                let mut line = line(source.content.0.line(&*source.copy, pair.quest_index)?);
                line.missions
                    .retain(|mission| mission.mission_index == pair.mission_index);
                (!line.missions.is_empty()).then_some(line)
            })
            .collect()
    }
}

/// What one GameSession keeps of its quest log across connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuestLogContinuity {
    /// The highest domain 16 revision the session may have seen.
    pub revision: u64,
    pub tracked: TrackedQuests,
    pub missions: TrackedMissions,
    pub queries: QueryWindow,
}

impl QuestLogContinuity {
    pub const FRESH: Self = Self {
        revision: 0,
        tracked: TrackedQuests::NONE,
        missions: TrackedMissions::NONE,
        queries: QueryWindow::EMPTY,
    };

    pub fn restore(
        &mut self,
        source: &QuestLogSource,
        mission_tracking: bool,
        saved: Vec<QuestTrackerEntry>,
    ) {
        let catalogue = source.content.0.active().quests();
        let resolved = saved.into_iter().filter_map(|entry| {
            let index = catalogue
                .binary_search_by(|quest| quest.key.cmp(&entry.quest_key))
                .ok()?;
            let quest_index = u32::try_from(index).ok()?;
            Some((quest_index, entry.mission))
        });
        if mission_tracking {
            let pairs: Vec<_> = resolved
                .filter_map(|(quest_index, mission)| {
                    let (revision, mission_index) = mission?;
                    (source.mission_revision(quest_index)? == revision).then_some(TrackedMission {
                        quest_index,
                        mission_index,
                    })
                })
                .collect();
            self.missions = TrackedMissions::new(&pairs).unwrap_or(TrackedMissions::NONE);
        } else {
            let indexes: Vec<_> = resolved
                .filter_map(|(index, mission)| mission.is_none().then_some(index))
                .collect();
            self.tracked = TrackedQuests::new(&indexes).unwrap_or(TrackedQuests::NONE);
        }
    }
}

/// Quest log content in which every quest of every revision has a worst-case line within
/// `QUESTGATE0-RL-08-BYTES`.
#[derive(Debug, Clone)]
pub struct QuestLogLines(pub Arc<QuestLogContent>);

impl QuestLogSource {
    fn mission_revision(&self, quest_index: u32) -> Option<&str> {
        let active = self.content.0.active();
        let key = &active.quests().get(usize::try_from(quest_index).ok()?)?.key;
        Some(
            self.copy
                .quest_state(key)
                .filter(|state| !state.completed)
                .map_or(active.content_revision(), |state| {
                    state.pinned_content_revision
                }),
        )
    }

    pub fn saved_quest(&self, quest_index: u32) -> Option<QuestTrackerEntry> {
        let quest = self
            .content
            .0
            .active()
            .quests()
            .get(usize::try_from(quest_index).ok()?)?;
        Some(QuestTrackerEntry {
            quest_key: quest.key.clone(),
            mission: None,
        })
    }

    pub fn saved_mission(&self, pair: TrackedMission) -> Option<QuestTrackerEntry> {
        let mut entry = self.saved_quest(pair.quest_index)?;
        entry.mission = Some((
            self.mission_revision(pair.quest_index)?.to_owned(),
            pair.mission_index,
        ));
        Some(entry)
    }

    pub fn titles(&self) -> Vec<(u32, String)> {
        self.content.0.titles(&*self.copy)
    }
}

pub fn seasonal_track(key: &str) -> String {
    format!("oteryn:quest-progress/world-change-season/{key}")
}

impl QuestLogLines {
    pub fn receipt_progressed(
        &self,
        before: Option<&crate::durability::quest_state::QuestStateCopy>,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
    ) -> bool {
        // The session copy can already include this commit when a lost acknowledgement
        // is reconciled. The receipt still proves the original journal transition.
        let direct = self
            .0
            .catalogues()
            .find(|catalogue| catalogue.content_revision() == receipt.pinned_content_revision)
            .and_then(|catalogue| {
                catalogue
                    .quests()
                    .iter()
                    .find(|quest| quest.key == receipt.quest_key)
            })
            .is_some_and(|quest| {
                receipt.changes.iter().any(|change| {
                    change.before != change.after
                        && (quest.start.as_ref().is_some_and(|(track, start)| {
                            *track == change.track
                                && change.before < *start
                                && change.after >= *start
                        }) || quest.missions.iter().any(|mission| {
                            mission.track == change.track
                                && (mission.start_value..=mission.end_value).contains(&change.after)
                        }))
                })
            });
        direct
            || before.is_some_and(|before| {
                let mut after = before.clone();
                after.apply(receipt) && self.0.progressed(before, &after)
            })
    }

    /// `None` (the content does not load) when any quest's worst-case line is over the bound.
    pub fn new(content: QuestLogContent) -> Option<Self> {
        let fits = content.catalogues().all(|catalogue| {
            catalogue.quests().iter().all(|quest| {
                worst_case_line_bytes(quest.worst_case_missions()) <= MAX_QUEST_LINE_BYTES
            })
        });
        fits.then(|| Self(Arc::new(content)))
    }
}

/// The session copy as the Channel owner holds it, with the content it is projected against.
#[derive(Clone)]
pub struct QuestLogSource {
    pub map_marks: Vec<oteryn_protocol_oteryn::quest_log::QuestMapMark>,
    pub content: QuestLogLines,
    pub copy: Arc<dyn QuestLogFacts + Send + Sync>,
    /// Changes whenever the copy changes (each applied receipt and each reload).
    pub version: u64,
}

impl std::fmt::Debug for QuestLogSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QuestLogSource")
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// The owner's answer to a copy read.
#[derive(Debug, Clone)]
pub enum QuestLogObservation {
    /// The copy is not loaded (the load failed, a bound was exceeded, or no quest content is
    /// loaded): queries fail closed and the domain shows nothing new.
    Unavailable,
    /// The copy has the version the caller named.
    Unchanged,
    Changed(QuestLogSource),
}

pub fn line(projected: ProjectedLine) -> QuestLine {
    QuestLine {
        quest_index: projected.index,
        completed: projected.completed,
        missions: projected
            .missions
            .into_iter()
            .map(|mission| QuestMission {
                mission_index: mission.index,
                name: mission.name,
                text: mission.text,
                done: mission.done,
            })
            .collect(),
    }
}

/// One domain 16 payload to send: a snapshot at `to`, or a delta from `to - 1` to `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogDomain {
    pub to: u64,
    pub payload: Vec<u8>,
}
