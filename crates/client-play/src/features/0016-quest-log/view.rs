use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::quest_log::QuestPanel;

impl PlayLink {
    #[must_use]
    pub fn quest_window_open(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.quest.open || mailbox.quest.tracker_open
    }

    /// Presentation visibility only; confirmed quest/tracker state is retained.
    pub fn quest_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        if open && !mailbox.quest.open {
            mailbox
                .quest
                .tracker
                .defer_list_poll(std::time::Instant::now());
        }
        mailbox.quest.open = open;
        if !open {
            mailbox.quest.tracker_selection = None;
            mailbox.quest.mission_removals.clear();
            mailbox.quest.wished_quest = None;
            mailbox.quest.wished_list = None;
        }
    }
    /// Mission selection is accepted only against the currently confirmed quest line.
    pub fn quest_select_mission(&self, quest_index: u32, mission_index: u32) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.quest;
        if !panel.state.selected
            || !panel.journal_line().is_some_and(|line| {
                line.quest_index == quest_index
                    && line
                        .missions
                        .iter()
                        .any(|m| m.mission_index == mission_index)
            })
        {
            return false;
        }
        panel.mission = Some(mission_index);
        true
    }

    #[cfg(bevy_shell)]
    pub fn update_quest_snapshot(&self, snapshot: &mut QuestPanel) -> bool {
        let mailbox = lock(&self.mailbox);
        if mailbox.quest == *snapshot {
            return false;
        }
        snapshot.clone_from(&mailbox.quest);
        true
    }

    #[cfg(bevy_shell)]
    pub fn quest_sort_selection(&self) -> usize {
        lock(&self.mailbox).quest.list_sort.selection()
    }

    /// A consistent projection for the native feature window and recorded-frame tests.
    #[must_use]
    pub fn quest_panel(&self) -> QuestPanel {
        let mut panel = lock(&self.mailbox).quest.clone();
        if let Some(line) = panel.tracker_line() {
            panel.state.log.view = Some(oteryn_client_ui::quest_log::QuestLogView::Line(
                line.clone(),
            ));
        }
        panel
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn refresh_quest_allowance(&self) {
        let refresh = {
            let mailbox = lock(&self.mailbox);
            let premium = &mailbox.premium_game;
            mailbox.quest.state.mission_tracking
                && (mailbox.quest.open || mailbox.quest.tracker_open)
                && !premium.pending
                && premium
                    .started
                    .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(30))
        };
        if refresh {
            self.premium_overview_refresh();
        }
    }

    pub fn quest_tracker_visible(&self) -> bool {
        lock(&self.mailbox).quest.tracker_open
    }
    /// The tracker as the character left it at the end of its last session.
    #[cfg(bevy_shell)]
    pub fn quest_restore_tracker(&self, open: bool, auto_add: bool, auto_remove: bool) {
        {
            let mut mailbox = lock(&self.mailbox);
            mailbox.quest.tracker.set_auto_add(auto_add);
            mailbox.quest.tracker.auto_remove = auto_remove;
        }
        // A tracker closed at logout stays closed and keeps its automatic settings.
        if open {
            self.open_quest_tracker();
        }
    }
    /// Whether the tracker is open and its two automatic settings.
    #[cfg(bevy_shell)]
    pub fn quest_tracker_settings(&self) -> (bool, bool, bool) {
        let mailbox = lock(&self.mailbox);
        let quest = &mailbox.quest;
        (
            quest.tracker_open,
            quest.tracker.auto_add,
            quest.tracker.auto_remove,
        )
    }
    pub fn quest_close_tracker(&self) {
        lock(&self.mailbox).quest.tracker_open = false;
    }
    pub fn quest_open_tracked_mission(&self, quest: u32, mission: u32) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.quest;
        if panel.tracker_open
            && panel.state.log.tracked.iter().any(|l| {
                l.quest_index == quest && l.missions.iter().any(|m| m.mission_index == mission)
            })
        {
            panel.tracker_selection = Some(quest);
            panel.mission = Some(mission);
            if !panel.open {
                panel.tracker.defer_list_poll(std::time::Instant::now());
            }
            panel.open = true;
        }
    }
    pub fn open_quest_tracker(&self) {
        lock(&self.mailbox).open_panel_read(
            crate::play::activity_scope::PanelRead::QuestTracker,
            &self.commands,
            |mailbox, commands| {
                Self::enqueue_quest_request(
                    commands,
                    mailbox,
                    &oteryn_client_ui::quest_log::QuestLogQuery::ListOnly,
                    std::time::Instant::now(),
                );
            },
        );
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_journal_quest_state(&self, state: oteryn_client_runtime::quest_log::QuestState) {
        self.quest_initialize(state);
    }

    pub fn bevy_journal_auto_track_fixture(
        &self,
        list: &[oteryn_client_runtime::quest_log::QuestListEntry],
        line: &oteryn_client_runtime::quest_log::QuestLine,
    ) -> bool {
        use oteryn_client_ui::quest_log::{QuestLogQuery, tracker_query};
        use std::time::{Duration, Instant};

        let panel = &mut lock(&self.0).quest;
        panel.tracker.auto_add = true;
        panel.tracker.observe(list);
        let sent = tracker_query(panel, Instant::now() - Duration::from_secs(1));
        panel.tracker.auto_add = false;
        panel.tracker.confirm(std::slice::from_ref(line));
        sent == Some(QuestLogQuery::Track {
            quest_indexes: vec![line.quest_index],
        })
    }
}
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_journal_quest_result(&self, result: &oteryn_session::GatedCommandResult) {
        self.quest_result(result);
    }

    /// Discovers `quest` under mission tracking and returns the automated lookup request.
    pub fn bevy_journal_mission_lookup_fixture(
        &self,
        known: &[oteryn_client_runtime::quest_log::QuestListEntry],
        quest: u32,
    ) -> Option<oteryn_client_ui::quest_log::TrackerRequest> {
        use oteryn_client_runtime::quest_log::QuestListEntry;
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.quest;
        panel.tracker.auto_add = true;
        panel.tracker.observe(known);
        let mut list = known.to_vec();
        list.push(QuestListEntry {
            quest_index: quest,
            completed: false,
        });
        panel.tracker.observe(&list);
        panel.state.list = list;
        let request =
            oteryn_client_ui::quest_log::tracker_request(panel, std::time::Instant::now());
        if let Some(oteryn_client_ui::quest_log::TrackerRequest::Query(query)) = &request {
            oteryn_client_ui::quest_log::request(panel, query).ok()?;
        }
        request
    }

    pub fn bevy_journal_tracker_request(
        &self,
        at: std::time::Instant,
    ) -> Option<oteryn_client_ui::quest_log::TrackerRequest> {
        oteryn_client_ui::quest_log::tracker_request(&mut lock(&self.0).quest, at)
    }
}
