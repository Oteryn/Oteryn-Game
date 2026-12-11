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
    auto_tracked: BTreeSet<u32>,
    next_poll: Option<Instant>,
    next_change: Option<Instant>,
    attempted: Option<(u64, Vec<u32>)>,
    generation: u64,
    awaiting: Option<(Vec<u32>, Vec<u32>)>,
    needs_fresh_list: bool,
}
impl QuestTracker {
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
    }

    /// Consume every authoritative observation, even when several arrive between UI frames.
    pub fn confirm(&mut self, tracked: &[QuestLine]) {
        let confirmed: Vec<_> = tracked.iter().map(|q| q.quest_index).collect();
        self.added.retain(|id| !confirmed.contains(id));
        self.auto_tracked.retain(|id| confirmed.contains(id));
        if let Some((_, additions)) = self.awaiting.take_if(|(expected, _)| {
            *expected == confirmed
                || self.seen.as_ref().is_some_and(|seen| {
                    expected
                        .iter()
                        .filter(|id| seen.contains(id))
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
impl QuestPanel {
    pub fn tracker_automation_available(&self) -> bool {
        // List-only observations have quest IDs but no mission IDs.
        self.state.selected && !self.state.mission_tracking
    }
}

/// Requests tracker changes and refreshes the journal list when the server isn't pushing it.
pub fn tracker_query(panel: &mut QuestPanel, now: Instant) -> Option<QuestLogQuery> {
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
    if !panel.tracker_automation_available() {
        return panel.tracker.poll_list(refresh_journal, now);
    }
    let t = &mut panel.tracker;
    let refresh_list = refresh_journal || t.auto_add || t.auto_remove;
    if !t.auto_add {
        t.added.clear();
    }
    if t.needs_fresh_list {
        return t.poll_list(refresh_list, now);
    }
    t.confirm(&panel.state.log.tracked);
    let confirmed: Vec<_> = panel
        .state
        .log
        .tracked
        .iter()
        .map(|q| q.quest_index)
        .collect();
    let mut desired: Vec<_> = panel
        .state
        .log
        .tracked
        .iter()
        .filter(|q| !(t.auto_remove && q.completed && t.auto_tracked.contains(&q.quest_index)))
        .map(|q| q.quest_index)
        .collect();
    for id in &t.added {
        if desired.len() == MAX_TRACKED_QUESTS {
            break;
        }
        if !desired.contains(id) {
            desired.push(*id);
        }
    }
    let attempt = (t.generation, desired.clone());
    if t.awaiting.is_none()
        && desired != confirmed
        && t.attempted.as_ref() != Some(&attempt)
        && t.next_change.is_none_or(|at| now >= at)
    {
        let additions = desired
            .iter()
            .copied()
            .filter(|id| !confirmed.contains(id))
            .collect();
        t.awaiting = Some((desired.clone(), additions));
        t.attempted = Some(attempt);
        t.next_change = Some(now + Duration::from_secs(1));
        return Some(QuestLogQuery::Track {
            quest_indexes: desired,
        });
    }
    t.poll_list(refresh_list, now)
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
