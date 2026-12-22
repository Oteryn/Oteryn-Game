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
    /// First unfinished mission of the oldest discovered quest, from a server lookup.
    candidate: Option<TrackedMission>,
    legacy_lookup: Option<u32>,
    /// Lowest mission cap the server reported since the last resync. It is lifted
    /// when a changed selection above it is confirmed.
    mission_cap: Option<usize>,
    mission_cap_observed_at: Option<Instant>,
    /// Selection held when the cap refusal arrived.
    cap_held: Vec<TrackedMission>,
    /// Last confirmed selection.
    confirmed: Vec<TrackedMission>,
    auto_tracked: BTreeSet<TrackedMission>,
    next_poll: Option<Instant>,
    next_change: Option<Instant>,
    attempted: Option<(u64, Vec<TrackedMission>)>,
    generation: u64,
    awaiting: Option<(Vec<TrackedMission>, Vec<TrackedMission>)>,
    needs_fresh_list: bool,
}
impl QuestTracker {
    pub fn set_auto_add(&mut self, enabled: bool) {
        self.auto_add = enabled;
        if !enabled {
            self.added.clear();
            self.candidate = None;
            self.legacy_lookup = None;
        }
    }

    pub fn defer_list_poll(&mut self, now: Instant) {
        self.next_poll = Some(now + Duration::from_secs(5));
    }

    fn poll_list(&mut self, needed: bool, now: Instant) -> Option<QuestLogQuery> {
        if needed && self.next_poll.is_none_or(|at| now >= at) {
            self.defer_list_poll(now);
            return Some(QuestLogQuery::ListOnly);
        }
        None
    }

    pub fn observed_list(&self) -> bool {
        self.seen.is_some()
    }
    /// Refresh command membership after resync, retaining the discovery baseline.
    pub fn reconcile(&mut self) {
        self.command_failed();
        self.attempted = None;
        self.next_poll = None;
        self.needs_fresh_list = true;
        self.candidate = None;
        self.legacy_lookup = None;
        self.mission_cap = None;
        self.mission_cap_observed_at = None;
    }

    /// Consume every authoritative observation, even when several arrive between UI frames.
    pub fn confirm(&mut self, tracked: &[QuestLine]) {
        self.confirm_selection(legacy_selection(tracked));
    }

    /// Confirms quest or mission membership, matching the selected capability.
    pub fn confirm_state(&mut self, state: &QuestState) {
        self.confirm_selection(selection(state));
    }

    fn confirm_selection(&mut self, confirmed: Vec<TrackedMission>) {
        // A changed selection above the cached cap proves a higher cap (a Premium
        // upgrade). A downgraded account still holding its earlier selection above
        // the cap keeps the cached cap.
        if self
            .mission_cap
            .is_some_and(|cap| confirmed.len() > cap && confirmed != self.cap_held)
        {
            self.mission_cap = None;
        }
        self.confirmed.clone_from(&confirmed);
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

    /// The replacement was dropped unanswered: the same selection may be sent again.
    pub fn command_dropped(&mut self) {
        self.command_failed();
        self.attempted = None;
    }

    /// The server refused a mission replacement for another reason. A candidate it
    /// carried is stale (for example no longer visible), so that quest is left for
    /// manual tracking instead of being retried.
    pub fn missions_rejected(&mut self) {
        let additions = self.awaiting.take().map(|(_, additions)| additions);
        if let Some(candidate) = self
            .candidate
            .take_if(|pair| additions.as_ref().is_some_and(|added| added.contains(pair)))
        {
            self.added.remove(&candidate.quest_index);
        }
    }

    pub fn mission_cap(&self) -> Option<usize> {
        self.mission_cap
    }

    pub fn observe_mission_allowance(&mut self, cap: usize, observed_at: Instant) {
        if self.mission_cap_observed_at.is_none_or(|at| {
            at < observed_at
                || (at == observed_at && self.mission_cap.is_some_and(|previous| cap < previous))
        }) {
            self.mission_cap = Some(cap);
            self.mission_cap_observed_at = Some(observed_at);
            self.cap_held.clone_from(&self.confirmed);
        }
    }

    /// The server refused a mission replacement at its cap; never ask above it again
    /// until a larger selection is confirmed or the tracker resyncs.
    pub fn mission_cap_reached(&mut self, cap: usize) {
        self.command_failed();
        self.cap_held.clone_from(&self.confirmed);
        self.mission_cap = Some(cap);
        self.mission_cap_observed_at = Some(Instant::now());
    }

    /// A lookup reply names the first unfinished mission, or none for a finished quest.
    pub fn observe_candidate(&mut self, quest_index: u32, candidate: Option<TrackedMission>) {
        if !self.auto_add || self.added.first() != Some(&quest_index) {
            return;
        }
        self.candidate = candidate.filter(|pair| pair.quest_index == quest_index);
        if self.candidate.is_none() {
            self.added.remove(&quest_index);
        }
    }

    pub fn defer_to_legacy_lookup(&mut self, quest_index: u32) {
        if self.auto_add && self.added.first() == Some(&quest_index) {
            self.legacy_lookup = Some(quest_index);
        }
    }

    pub fn observe_quest_detail(&mut self, line: &QuestLine) {
        if self.legacy_lookup == Some(line.quest_index)
            || self
                .candidate
                .is_some_and(|candidate| candidate.quest_index == line.quest_index)
        {
            let candidate = line
                .missions
                .iter()
                .find(|mission| !mission.done)
                .map(|mission| TrackedMission {
                    quest_index: line.quest_index,
                    mission_index: mission.mission_index,
                });
            self.observe_candidate(line.quest_index, candidate);
            self.legacy_lookup = None;
        }
    }

    /// A server without the lookup refuses it; that quest is left for manual tracking.
    pub fn lookup_rejected(&mut self, quest_index: u32) {
        if self
            .candidate
            .is_none_or(|pair| pair.quest_index != quest_index)
        {
            self.added.remove(&quest_index);
        }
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
        self.candidate = self
            .candidate
            .filter(|pair| self.added.first() == Some(&pair.quest_index));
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

fn mission_selection(tracked: &[QuestLine], remove_done: bool) -> Vec<TrackedMission> {
    tracked
        .iter()
        .flat_map(|line| {
            line.missions
                .iter()
                .filter(move |mission| !(remove_done && mission.done))
                .map(|mission| TrackedMission {
                    quest_index: line.quest_index,
                    mission_index: mission.mission_index,
                })
        })
        .collect()
}

fn selection(state: &QuestState) -> Vec<TrackedMission> {
    if state.mission_tracking {
        mission_selection(&state.log.tracked, false)
    } else {
        legacy_selection(&state.log.tracked)
    }
}

/// Legacy quest tracking requests; a mission replacement is withdrawn.
pub fn tracker_query(panel: &mut QuestPanel, now: Instant) -> Option<QuestLogQuery> {
    match tracker_request(panel, now)? {
        TrackerRequest::Query(query) => Some(query),
        TrackerRequest::Missions(_) => {
            panel.tracker.command_failed();
            None
        }
    }
}

/// Requests tracker changes and refreshes the journal list when the server isn't pushing it.
/// Automation builds a replacement from the confirmed selection; with mission tracking it
/// adds the first unfinished mission of a discovered quest, found by a server lookup.
pub fn tracker_request(panel: &mut QuestPanel, now: Instant) -> Option<TrackerRequest> {
    if !panel.state.selected {
        return None;
    }
    // The server pushes its current view. The tracker opens the journal with ListOnly,
    // which updates the list without establishing a view or replacing an open quest line.
    let refresh_journal = panel.open
        && match panel.state.log.view {
            Some(QuestLogView::List(_)) => false,
            Some(QuestLogView::Line(_)) => true,
            None => panel.tracker_open || panel.tracker.observed_list(),
        };
    let t = &mut panel.tracker;
    let refresh_list = refresh_journal || t.auto_add || t.auto_remove;
    if !t.auto_add {
        t.set_auto_add(false);
    }
    if t.needs_fresh_list {
        return t.poll_list(refresh_list, now).map(TrackerRequest::Query);
    }
    let mission_tracking = panel.state.mission_tracking;
    let confirmed = selection(&panel.state);
    t.confirm_selection(confirmed.clone());
    // Auto-remove only drops what automation added and the server reports as done.
    let mut desired: Vec<_> = if !t.auto_remove {
        confirmed.clone()
    } else if mission_tracking {
        let open = mission_selection(&panel.state.log.tracked, true);
        confirmed
            .iter()
            .copied()
            .filter(|pair| !t.auto_tracked.contains(pair) || open.contains(pair))
            .collect()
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
    let limit = if mission_tracking {
        t.mission_cap.unwrap_or(MAX_PREMIUM_TRACKED_MISSIONS)
    } else {
        MAX_TRACKED_QUESTS
    };
    if t.awaiting.is_none() && t.next_change.is_none_or(|at| now >= at) {
        if mission_tracking {
            if let Some(id) = t.added.first().copied().filter(|_| desired.len() < limit) {
                let Some(candidate) = t.candidate.filter(|pair| pair.quest_index == id) else {
                    t.next_change = Some(now + Duration::from_secs(1));
                    let query = if t.legacy_lookup == Some(id) {
                        QuestLogQuery::Quest { quest_index: id }
                    } else {
                        QuestLogQuery::FirstUnfinishedMission { quest_index: id }
                    };
                    return Some(TrackerRequest::Query(query));
                };
                if !desired.contains(&candidate) {
                    desired.push(candidate);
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
        if desired.len() <= limit && desired != confirmed && t.attempted.as_ref() != Some(&attempt)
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
    t.poll_list(refresh_list, now).map(TrackerRequest::Query)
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
