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
    pub tracker: QuestTracker,
}

impl QuestPanel {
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
        if let Some(line) = self.tracker_selection.and_then(|id| {
            self.state.log.tracked.iter().find(|line| {
                line.quest_index == id
                    && (!self.state.mission_tracking
                        || line
                            .missions
                            .iter()
                            .any(|m| Some(m.mission_index) == self.mission))
            })
        }) {
            return Some(line);
        }
        match &self.state.log.view {
            Some(QuestLogView::Line(line)) => Some(line),
            _ => None,
        }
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
