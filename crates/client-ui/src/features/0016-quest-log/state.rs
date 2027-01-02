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
    pub request_busy: bool,
    pub pending_query: Option<QuestLogQuery>,
    pub pending_missions: Option<Vec<TrackedMission>>,
    pub mission_removals: std::collections::BTreeSet<TrackedMission>,
    /// What the player clicked while a request was still on its way: whether each mission is
    /// to be tracked, and the quest to open. It is sent once the server takes the next request.
    pub wishes: std::collections::BTreeMap<TrackedMission, bool>,
    pub wished_quest: Option<u32>,
    /// The list the journal opened with while the server took no further request.
    pub wished_list: Option<QuestLogQuery>,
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

    /// Turns the tracking of the mission around, counting the request on its way and an
    /// earlier wish as done.
    pub fn wish_turned(&mut self, pair: TrackedMission) {
        let tracked = self.wishes.get(&pair).copied().unwrap_or_else(|| {
            self.pending_missions.as_ref().map_or_else(
                || self.confirmed_missions().any(|tracked| tracked == pair),
                |pending| pending.contains(&pair),
            )
        });
        self.wishes.insert(pair, !tracked);
    }

    pub fn clear_wishes(&mut self) {
        self.wishes.clear();
        self.wished_quest = None;
        self.wished_list = None;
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
