use super::*;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestPanel {
    pub state: QuestState,
    pub titles: std::collections::BTreeMap<u32, String>,
    pub open: bool,
    pub tracker_selection: Option<u32>,
    pub tracker_open: bool,
    pub mission: Option<u32>,
    pub pinned: Vec<u32>,
    pub hidden: std::collections::BTreeSet<u32>,
    pub show_hidden: bool,
    pub list_search: String,
    pub list_sort: QuestSort,
    pub pending_query: Option<QuestLogQuery>,
    pub pending_mission_tracking: bool,
    pub mission_tracking_cap: Option<usize>,
    pub mission_tracking_cap_observed: Option<std::time::Instant>,
    pub mission_removal_cap: Option<usize>,
    pub mission_removals: std::collections::BTreeSet<TrackedMission>,
    pub tracker: QuestTracker,
}

impl QuestPanel {
    pub fn tracker_line(&self) -> Option<&QuestLine> {
        self.tracker_selection.and_then(|id| {
            self.state.log.tracked.iter().find(|line| {
                line.quest_index == id
                    && (!self.state.mission_tracking
                        || line
                            .missions
                            .iter()
                            .any(|m| Some(m.mission_index) == self.mission))
            })
        })
    }

    pub fn tracking_pending(&self) -> bool {
        self.pending_query.is_some() || self.pending_mission_tracking
    }

    pub fn tracking_usage(&self) -> String {
        let count = self.state.log.tracked.len();
        if !self.state.mission_tracking {
            format!("{count} / {MAX_TRACKED_QUESTS}")
        } else if let Some(cap) = self.mission_tracking_cap {
            format!("{count} / {cap}")
        } else {
            format!(
                "{count} · {MAX_FREE_TRACKED_MISSIONS} Free / {MAX_PREMIUM_TRACKED_MISSIONS} Premium"
            )
        }
    }

    pub fn journal_line(&self) -> Option<&QuestLine> {
        self.tracker_line().or(match &self.state.log.view {
            Some(QuestLogView::Line(line)) => Some(line),
            _ => None,
        })
    }

    pub fn selected_mission(&self) -> Option<TrackedMission> {
        let line = self.journal_line()?;
        let mission_index = self.mission?;
        line.missions
            .iter()
            .any(|mission| mission.mission_index == mission_index)
            .then_some(TrackedMission {
                quest_index: line.quest_index,
                mission_index,
            })
    }

    pub fn confirmed_missions(&self) -> impl Iterator<Item = TrackedMission> + '_ {
        self.state.log.tracked.iter().flat_map(|line| {
            line.missions.iter().map(|mission| TrackedMission {
                quest_index: line.quest_index,
                mission_index: mission.mission_index,
            })
        })
    }

    pub fn title(&self, index: u32) -> String {
        self.titles
            .get(&index)
            .cloned()
            .unwrap_or_else(|| lfmt!("Quest {}", index))
    }

    pub fn set_list_options(&mut self, search: &str, sort: QuestSort) {
        if self.state.selected && search.len() <= 512 && !search.contains('\0') {
            self.list_search = search.to_owned();
            self.list_sort = sort;
        }
    }
}
