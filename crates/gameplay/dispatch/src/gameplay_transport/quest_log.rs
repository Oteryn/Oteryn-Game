//! Domain 16 `QUEST_LOG` and command type 22 `QUEST_LOG_QUERY` behind capability 16
//! `QUEST_LOG_V1` (QUEST-LOG-WIRE-1; QUEST-GATE-0 §7).
//!
//! - **Projection.** The domain is computed from the session's quest copy by `quest::log` and
//!   never stored: the last requested list or quest line, and the tracked quests with their
//!   visible missions. Only content whose every quest's worst-case line fits
//!   `QUESTGATE0-RL-08-BYTES` is used ([`QuestLogLines`]), so a projection always encodes.
//! - **State.** Per GameSession, in the session continuity ([`QuestLogContinuity`]): the domain
//!   revision, the tracked set and the `QUESTGATE0-RL-09` query window, so a reconnect, resume or
//!   transfer resets none of them. Per connection ([`QuestLogState`]): the requested view, which
//!   closes at every reconnect and transfer, and the last payload sent.
//! - **Query.** Over the rate, malformed, with the copy not loaded, or naming a quest that is not
//!   listed, a query is `REJECTED` with an empty payload and changes nothing. Otherwise it is
//!   `ACCEPTED` with an empty payload and the whole domain follows as a delta. ListOnly instead
//!   returns a bounded list-only result without changing the view, tracked set or revision.
//! - **Refresh.** Every [`QUEST_LOG_REFRESH`] the connection asks the owner for a copy changed
//!   since the one it projected; a committed receipt that changes what the domain shows sends a
//!   delta.
//!
//! Nothing here writes. Boot composes the journal content and the admitted-session copy source.

use std::sync::Arc;

use oteryn_gameplay_quests::quest::log::{ProjectedLine, QuestLogContent, QuestLogFacts};
use oteryn_protocol_oteryn::quest_log::{
    MAX_QUEST_LINE_BYTES, QuestLine, QuestListEntry, QuestLog, QuestLogQuery, QuestLogView,
    QuestMission, TrackedMission, encode_quest_log, encode_quest_log_missions,
    worst_case_line_bytes,
};
use tokio::time::Duration;
#[cfg(test)]
use tokio::time::Instant;

use oteryn_gameplay_dispatch_core::quest_continuity::TrackedMissions;
pub use oteryn_gameplay_dispatch_core::quest_continuity::{
    QUEST_LOG_QUERY_WINDOW, QueryWindow, QuestLogContinuity, TrackedQuests,
};
#[cfg(test)]
use oteryn_protocol_oteryn::quest_log::MAX_TRACKED_QUESTS;

/// How often a connection looks for a changed copy.
pub const QUEST_LOG_REFRESH: Duration = Duration::from_secs(1);

fn project_missions(missions: &TrackedMissions, source: &QuestLogSource) -> Vec<QuestLine> {
    missions
        .as_slice()
        .iter()
        .filter_map(|pair| {
            let mut line = line(source.content.0.line(&*source.copy, pair.quest_index)?);
            line.missions
                .retain(|mission| mission.mission_index == pair.mission_index);
            (!line.missions.is_empty()).then_some(line)
        })
        .collect()
}
/// Quest log content in which every quest of every revision has a worst-case line within
/// `QUESTGATE0-RL-08-BYTES`.
#[derive(Debug, Clone)]
pub struct QuestLogLines(Arc<QuestLogContent>);

impl QuestLogSource {
    pub(in crate::gameplay_transport) fn titles(&self) -> Vec<(u32, String)> {
        self.content.0.titles(&*self.copy)
    }
}

impl QuestLogLines {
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

/// The view a client requested on this connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestedView {
    List,
    Quest(u32),
}

/// One domain 16 payload to send: a snapshot at `to`, or a delta from `to - 1` to `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestLogDomain {
    pub to: u64,
    pub payload: Vec<u8>,
}

/// The domain could not be built: the revision would wrap or a projection did not encode. The
/// connection fails closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuestLogFault;

/// One connection's quest log.
#[derive(Debug, Default)]
pub struct QuestLogState {
    view: Option<RequestedView>,
    /// The committed copy last observed on the refresh cadence.
    observed: Option<QuestLogSource>,
    /// The payload last sent.
    sent: Vec<u8>,
    include_map_marks: bool,
    mission_tracking: bool,
}

fn line(projected: ProjectedLine) -> QuestLine {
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

/// The domain for `view` and `tracked` over `source`; without a source, nothing is shown.
fn project(
    source: Option<&QuestLogSource>,
    view: Option<RequestedView>,
    tracked: &[u32],
    include_map_marks: bool,
) -> QuestLog {
    let Some(source) = source else {
        return QuestLog::default();
    };
    let (content, copy) = (&*source.content.0, &*source.copy);
    QuestLog {
        map_marks: if include_map_marks {
            source.map_marks.clone()
        } else {
            Vec::new()
        },
        view: match view {
            None => None,
            Some(RequestedView::List) => Some(QuestLogView::List(
                content
                    .list(copy)
                    .into_iter()
                    .map(|quest| QuestListEntry {
                        quest_index: quest.index,
                        completed: quest.completed,
                    })
                    .collect(),
            )),
            Some(RequestedView::Quest(index)) => content
                .line(copy, index)
                .map(|projected| QuestLogView::Line(line(projected))),
        },
        tracked: tracked
            .iter()
            .filter_map(|index| content.line(copy, *index).map(line))
            .collect(),
    }
}

fn advance(revision: &mut u64) -> Result<u64, QuestLogFault> {
    *revision = revision.checked_add(1).ok_or(QuestLogFault)?;
    Ok(*revision)
}

impl QuestLogState {
    /// Independent tracker polling must not steal the visible quest line.
    pub fn list_only(observation: QuestLogObservation, include_map_marks: bool) -> Option<Vec<u8>> {
        let QuestLogObservation::Changed(source) = observation else {
            return None;
        };
        encode_quest_log(&project(
            Some(&source),
            Some(RequestedView::List),
            &[],
            include_map_marks,
        ))
        .ok()
    }

    /// The domain 16 snapshot of a new connection: no view, the carried tracked quests, above
    /// every revision the session has seen.
    pub fn snapshot(
        continuity: &mut QuestLogContinuity,
        observation: QuestLogObservation,
        include_map_marks: bool,
        mission_tracking: bool,
    ) -> Result<(Self, QuestLogDomain), QuestLogFault> {
        let source = match observation {
            QuestLogObservation::Changed(source) => Some(source),
            QuestLogObservation::Unavailable | QuestLogObservation::Unchanged => None,
        };
        let mut state = Self {
            observed: source.clone(),
            include_map_marks,
            mission_tracking,
            ..Self::default()
        };
        let payload = state.encode(source.as_ref(), None, continuity)?;
        let to = advance(&mut continuity.revision)?;
        state.sent.clone_from(&payload);
        Ok((state, QuestLogDomain { to, payload }))
    }

    fn encode(
        &self,
        source: Option<&QuestLogSource>,
        view: Option<RequestedView>,
        continuity: &QuestLogContinuity,
    ) -> Result<Vec<u8>, QuestLogFault> {
        let tracked = if self.mission_tracking {
            &[][..]
        } else {
            continuity.tracked.as_slice()
        };
        let mut log = project(source, view, tracked, self.include_map_marks);
        if self.mission_tracking {
            if let Some(source) = source {
                log.tracked = project_missions(&continuity.missions, source);
            }
            encode_quest_log_missions(&log).map_err(|_| QuestLogFault)
        } else {
            encode_quest_log(&log).map_err(|_| QuestLogFault)
        }
    }

    pub fn track_missions(
        &mut self,
        continuity: &mut QuestLogContinuity,
        pairs: &[TrackedMission],
        limit: usize,
        observation: QuestLogObservation,
    ) -> Option<Result<QuestLogDomain, QuestLogFault>> {
        let QuestLogObservation::Changed(source) = observation else {
            return None;
        };
        if !self.mission_tracking || pairs.len() > limit {
            return None;
        }
        let missions = TrackedMissions::new(pairs)?;
        if project_missions(&missions, &source).len() != pairs.len() {
            return None;
        }
        let payload = self
            .encode(
                Some(&source),
                self.view,
                &QuestLogContinuity {
                    missions,
                    ..*continuity
                },
            )
            .ok()?;
        continuity.missions = missions;
        Some(self.delta(continuity, payload))
    }

    /// The copy version last observed by the notice and delta refresh.
    pub fn version(&self) -> Option<u64> {
        self.observed.as_ref().map(|source| source.version)
    }

    pub(super) fn progressed(&self, observation: &QuestLogObservation) -> bool {
        match (&self.observed, observation) {
            (Some(before), QuestLogObservation::Changed(after)) => {
                after.content.0.progressed(&*before.copy, &*after.copy)
            }
            _ => false,
        }
    }

    /// Command type 22 after its rate check: `None` (`REJECTED`, nothing changes) when the copy
    /// is not loaded, a named quest is not listed, or the domain does not encode; otherwise the
    /// whole-domain delta.
    pub fn query(
        &mut self,
        continuity: &mut QuestLogContinuity,
        query: &QuestLogQuery,
        observation: QuestLogObservation,
    ) -> Option<Result<QuestLogDomain, QuestLogFault>> {
        let QuestLogObservation::Changed(source) = observation else {
            return None;
        };
        let content = &*source.content.0;
        let (view, tracked) = match query {
            QuestLogQuery::List => (Some(RequestedView::List), continuity.tracked),
            QuestLogQuery::ListOnly => return None,
            QuestLogQuery::Quest { quest_index } => {
                if !content.is_listed(&*source.copy, *quest_index) {
                    return None;
                }
                (Some(RequestedView::Quest(*quest_index)), continuity.tracked)
            }
            QuestLogQuery::Track { quest_indexes } => {
                if self.mission_tracking
                    || !quest_indexes
                        .iter()
                        .all(|index| content.is_listed(&*source.copy, *index))
                {
                    return None;
                }
                (self.view, TrackedQuests::new(quest_indexes)?)
            }
        };
        let payload = self
            .encode(
                Some(&source),
                view,
                &QuestLogContinuity {
                    tracked,
                    ..*continuity
                },
            )
            .ok()?;
        self.view = view;
        continuity.tracked = tracked;
        Some(self.delta(continuity, payload))
    }

    /// The refresh cadence: a delta when the changed copy changes what the domain shows.
    pub fn refresh(
        &mut self,
        continuity: &mut QuestLogContinuity,
        observation: QuestLogObservation,
    ) -> Result<Option<QuestLogDomain>, QuestLogFault> {
        let QuestLogObservation::Changed(source) = observation else {
            return Ok(None);
        };
        let payload = self.encode(Some(&source), self.view, continuity)?;
        self.observed = Some(source);
        if payload == self.sent {
            return Ok(None);
        }
        self.delta(continuity, payload).map(Some)
    }

    fn delta(
        &mut self,
        continuity: &mut QuestLogContinuity,
        payload: Vec<u8>,
    ) -> Result<QuestLogDomain, QuestLogFault> {
        let to = advance(&mut continuity.revision)?;
        self.sent.clone_from(&payload);
        Ok(QuestLogDomain { to, payload })
    }
}

#[cfg(test)]
#[path = "quest_log_counter_notice_tests.rs"]
mod counter_notice_tests;

#[cfg(test)]
#[path = "quest_log_tests.rs"]
mod tests;
