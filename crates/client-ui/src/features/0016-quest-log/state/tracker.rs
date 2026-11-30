use super::*;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TrackerFilter {
    #[default]
    All,
    Active,
    Completed,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestTracker {
    pub auto_add: bool,
    pub auto_remove: bool,
    pub filter: TrackerFilter,
    pub hide_completed_missions: bool,
    pub search: String,
    seen: Option<BTreeSet<u32>>,
    added: BTreeSet<u32>,
    auto_tracked: BTreeSet<TrackedMission>,
    next_poll: Option<Instant>,
    next_change: Option<Instant>,
    attempted: Option<(u64, Vec<TrackedMission>)>,
    generation: u64,
    awaiting: Option<(Vec<TrackedMission>, Vec<TrackedMission>)>,
    needs_fresh_list: bool,
}
impl QuestTracker {
    pub fn observed_list(&self) -> bool {
        self.seen.is_some()
    }
    /// Refresh command membership after resync, retaining the discovery baseline.
    pub fn reconcile(&mut self) {
        self.command_failed();
        self.attempted = None;
        self.next_poll = None;
        self.needs_fresh_list = true;
    }

    /// Consume every authoritative observation, even when several arrive between UI frames.
    pub fn confirm(&mut self, tracked: &[QuestLine]) {
        self.confirm_selection(legacy_selection(tracked));
    }

    pub fn confirm_state(&mut self, state: &QuestState) {
        self.confirm_selection(selection(state));
    }

    fn confirm_selection(&mut self, confirmed: Vec<TrackedMission>) {
        self.added
            .retain(|id| !confirmed.iter().any(|pair| pair.quest_index == *id));
        self.auto_tracked.retain(|pair| confirmed.contains(pair));
        if let Some((_, additions)) = self.awaiting.take_if(|(expected, _)| {
            *expected == confirmed
                || self.seen.as_ref().is_some_and(|seen| {
                    expected
                        .iter()
                        .filter(|pair| seen.contains(&pair.quest_index))
                        .copied()
                        .collect::<Vec<_>>()
                        == confirmed
                })
        }) {
            self.auto_tracked
                .extend(additions.into_iter().filter(|id| confirmed.contains(id)));
        }
    }
    pub fn command_failed(&mut self) {
        self.awaiting = None;
    }
    /// First observation is a baseline; enabling automation never adds every old quest.
    pub fn observe(&mut self, list: &[QuestListEntry]) {
        let current: BTreeSet<_> = list.iter().map(|q| q.quest_index).collect();
        if self.auto_add
            && let Some(seen) = &self.seen
        {
            self.added.extend(
                list.iter()
                    .filter(|q| !q.completed && !seen.contains(&q.quest_index))
                    .map(|q| q.quest_index),
            );
        }
        self.added
            .retain(|id| list.iter().any(|q| q.quest_index == *id && !q.completed));
        self.seen = Some(current);
        self.needs_fresh_list = false;
        self.generation = self.generation.saturating_add(1);
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum TrackerRequest {
    Query(QuestLogQuery),
    Missions(Vec<TrackedMission>),
}

impl QuestPanel {
    pub fn tracker_automation_available(&self) -> bool {
        self.state.selected
    }
}

fn legacy_selection(tracked: &[QuestLine]) -> Vec<TrackedMission> {
    tracked
        .iter()
        .map(|line| TrackedMission {
            quest_index: line.quest_index,
            mission_index: 0,
        })
        .collect()
}

fn selection(state: &QuestState) -> Vec<TrackedMission> {
    if state.mission_tracking {
        tracked_missions(&state.log.tracked, false).collect()
    } else {
        legacy_selection(&state.log.tracked)
    }
}

pub fn tracker_query(panel: &mut QuestPanel, now: Instant) -> Option<QuestLogQuery> {
    if panel.state.mission_tracking {
        return None;
    }
    match tracker_request(panel, now, None)? {
        TrackerRequest::Query(query) => Some(query),
        TrackerRequest::Missions(_) => None,
    }
}

/// Automation builds a replacement from confirmed selections and visible missions.
pub fn tracker_request(
    panel: &mut QuestPanel,
    now: Instant,
    cap: Option<usize>,
) -> Option<TrackerRequest> {
    if !panel.state.selected {
        return None;
    }
    let t = &mut panel.tracker;
    if !t.auto_add {
        t.added.clear();
    }
    if !t.needs_fresh_list {
        let confirmed = selection(&panel.state);
        t.confirm_selection(confirmed.clone());
        let mut desired = if !t.auto_remove {
            confirmed.clone()
        } else if panel.state.mission_tracking {
            tracked_missions(&panel.state.log.tracked, true).collect()
        } else {
            confirmed
                .iter()
                .copied()
                .filter(|pair| {
                    !t.auto_tracked.contains(pair)
                        || !panel
                            .state
                            .log
                            .tracked
                            .iter()
                            .any(|line| line.quest_index == pair.quest_index && line.completed)
                })
                .collect()
        };
        let mission_tracking = panel.state.mission_tracking;
        let limit = if mission_tracking {
            cap.unwrap_or(MAX_PREMIUM_TRACKED_MISSIONS)
        } else {
            MAX_TRACKED_QUESTS
        };
        if t.awaiting.is_none() && t.next_change.is_none_or(|at| now >= at) {
            if mission_tracking {
                if let Some(id) = t.added.first().copied().filter(|_| desired.len() < limit) {
                    let Some(QuestLogView::Line(line)) = panel.state.log.view.as_ref().filter(
                        |view| matches!(view, QuestLogView::Line(line) if line.quest_index == id),
                    ) else {
                        t.next_change = Some(now + Duration::from_secs(1));
                        return Some(TrackerRequest::Query(QuestLogQuery::Quest {
                            quest_index: id,
                        }));
                    };
                    if let Some(mission) = line.missions.iter().find(|mission| !mission.done) {
                        desired.push(TrackedMission {
                            quest_index: id,
                            mission_index: mission.mission_index,
                        });
                    } else {
                        t.added.remove(&id);
                    }
                }
            } else {
                for id in &t.added {
                    if desired.len() >= limit {
                        break;
                    }
                    let pair = TrackedMission {
                        quest_index: *id,
                        mission_index: 0,
                    };
                    if !desired.contains(&pair) {
                        desired.push(pair);
                    }
                }
            }
            let attempt = (t.generation, desired.clone());
            if desired.len() <= limit
                && desired != confirmed
                && t.attempted.as_ref() != Some(&attempt)
            {
                let additions = desired
                    .iter()
                    .copied()
                    .filter(|pair| !confirmed.contains(pair))
                    .collect();
                t.awaiting = Some((desired.clone(), additions));
                t.attempted = Some(attempt);
                t.next_change = Some(now + Duration::from_secs(1));
                return Some(if mission_tracking {
                    TrackerRequest::Missions(desired)
                } else {
                    TrackerRequest::Query(QuestLogQuery::Track {
                        quest_indexes: desired.into_iter().map(|pair| pair.quest_index).collect(),
                    })
                });
            }
        }
    }
    if (t.auto_add || t.auto_remove) && t.next_poll.is_none_or(|at| now >= at) {
        t.next_poll = Some(now + Duration::from_secs(5));
        return Some(TrackerRequest::Query(QuestLogQuery::ListOnly));
    }
    None
}
pub fn tracker_lines(panel: &QuestPanel) -> Vec<&QuestLine> {
    let search = panel.tracker.search.trim().to_lowercase();
    panel
        .state
        .log
        .tracked
        .iter()
        .filter(|line| {
            let completed = if panel.state.mission_tracking {
                line.missions.iter().all(|mission| mission.done)
            } else {
                line.completed
            };
            match panel.tracker.filter {
                TrackerFilter::All => true,
                TrackerFilter::Active => !completed,
                TrackerFilter::Completed => completed,
            }
        })
        .filter(|line| {
            lfmt!("Quest {}", line.quest_index)
                .to_lowercase()
                .contains(&search)
                || line.missions.iter().any(|m| {
                    m.name.to_lowercase().contains(&search)
                        || m.text.to_lowercase().contains(&search)
                })
        })
        .collect()
}

/// Synchronize two tracker windows without treating another window's update as typing.
pub fn sync_tracker_search(
    panel: &mut QuestPanel,
    previous: &mut Option<String>,
    typed: String,
) -> Option<String> {
    if previous.as_deref().is_some_and(|last| last != typed) {
        panel.tracker.search.clone_from(&typed);
    }
    let repaint = (typed != panel.tracker.search).then(|| panel.tracker.search.clone());
    *previous = Some(panel.tracker.search.clone());
    repaint
}
