use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::quest_log::{
    MAX_FREE_TRACKED_MISSIONS, QuestLogQuery, QuestRefusal, QuestSort, TrackedMission, mission_tracking_replacement, request,
    tracked_missions, tracking_query,
};
use oteryn_input_actions::NormalizedInputEvent;

impl PlayLink {
    pub fn quest_list_options(&self, search: &str, sort: QuestSort) {
        lock(&self.mailbox).quest.set_list_options(search, sort);
    }

    pub fn quest_toggle_hidden_filter(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.quest.show_hidden = !mailbox.quest.show_hidden;
    }

    pub fn quest_toggle_mark(&self, displayed: Option<u32>, pin: bool) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.quest;
        let Some(line) = panel.journal_line() else {
            return false;
        };
        let id = line.quest_index;
        if displayed != Some(id)
            || !panel.state.selected
            || !panel.state.list.iter().any(|q| q.quest_index == id)
            || (panel.show_hidden != panel.hidden.contains(&id))
        {
            return false;
        }
        if pin {
            if let Some(pos) = panel.pinned.iter().position(|p| *p == id) {
                panel.pinned.remove(pos);
            } else {
                panel.pinned.insert(0, id);
            }
        } else if !panel.hidden.remove(&id) {
            panel.hidden.insert(id);
        }
        true
    }

    /// Feature controls enter the same chronological session command channel as movement.
    pub fn quest_request(&self, query: &QuestLogQuery) {
        let mut mailbox = lock(&self.mailbox);
        if self.enqueue_quest_request(&mut mailbox, query)
            && matches!(query, QuestLogQuery::Quest { .. } | QuestLogQuery::List)
        {
            mailbox.quest.tracker_selection = None;
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn quest_toggle_tracker_automation(&self, remove_completed: bool) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.quest;
        if !panel.tracker_open || !panel.tracker_automation_available() {
            return;
        }
        if remove_completed {
            panel.tracker.auto_remove = !panel.tracker.auto_remove;
        } else {
            panel.tracker.set_auto_add(!panel.tracker.auto_add);
        }
    }

    pub fn quest_toggle_tracking(
        &self,
        displayed_quest: Option<u32>,
        displayed_mission: Option<u32>,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.quest_pending {
            return false;
        }
        let panel = &mut mailbox.quest;
        let Some(quest_index) = displayed_quest else {
            return false;
        };
        if !panel.open
            || panel.journal_line().map(|line| line.quest_index) != Some(quest_index)
        {
            return false;
        }
        if panel.state.mission_tracking {
            let Some(pair) = panel.selected_mission().filter(|pair| {
                Some(pair.mission_index) == displayed_mission
            }) else {
                return false;
            };
            if panel.mission_removals.remove(&pair) {
                if panel.mission_removals.is_empty() {
                    panel.mission_removal_cap = None;
                }
                return true;
            }
            let Some(pairs) = mission_tracking_replacement(panel) else {
                return false;
            };
            if pairs.len() < panel.state.log.tracked.len() {
                return self.remove_tracked_missions(&mut mailbox, pairs);
            }
            return panel.mission_removals.is_empty()
                && self.enqueue_mission_tracking(&mut mailbox, &pairs);
        }
        tracking_query(&mailbox.quest)
            .is_some_and(|query| self.enqueue_quest_request(&mut mailbox, &query))
    }

    fn remove_tracked_missions(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        mut remaining: Vec<TrackedMission>,
    ) -> bool {
        if mailbox.quest_pending {
            return false;
        }
        let cap = super::view::mission_allowance(mailbox).or(mailbox.quest.mission_removal_cap);
        let panel = &mut mailbox.quest;
        // Keep the complete intent until the staged replacement is accepted.
        remaining.retain(|pair| !panel.mission_removals.contains(pair));
        let over_cap = cap.filter(|cap| remaining.len() > *cap);
        if over_cap.is_some() || !panel.mission_removals.is_empty() {
            panel.mission_removals = panel
                .confirmed_missions()
                .filter(|pair| !remaining.contains(pair))
                .collect();
            mailbox.quest_staged_retry_at = None;
            mailbox.quest_staged_blocked = false;
        }
        if let Some(cap) = over_cap {
            panel.mission_removal_cap = Some(cap);
            panel.state.refusal = None;
            return true;
        }
        let queued = self.enqueue_mission_tracking(mailbox, &remaining);
        mailbox.quest_staged_blocked = !queued && !mailbox.quest.mission_removals.is_empty();
        queued
    }

    #[cfg(bevy_shell)]
    pub(crate) fn quest_tracker_tick(&self, now: std::time::Instant) {
        use oteryn_client_ui::quest_log::{TrackerRequest, tracker_request};
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.quest;
        if mailbox.quest_pending || !panel.state.selected {
            return;
        }
        if let Some(restore) = &mailbox.quest_restore_view {
            if now >= restore.at {
                let verify_listing = restore.verify_listing;
                let query = if verify_listing {
                    QuestLogQuery::ListOnly
                } else {
                    restore.query.clone()
                };
                let queued = self.enqueue_quest_request(&mut mailbox, &query);
                mailbox.quest_automated_query = queued && verify_listing;
            }
            return;
        }
        let panel = &mailbox.quest;
        if panel.mission_removals.is_empty() && !(panel.tracker.auto_add || panel.tracker.auto_remove) {
            return;
        }
        let confirmed_cap = super::view::mission_allowance(&mailbox);
        if !panel.mission_removals.is_empty() {
            if panel.open
                && panel.state.mission_tracking
                && !mailbox.quest_staged_blocked
                && mailbox.quest_staged_retry_at.is_none_or(|at| now >= at)
            {
                let remaining: Vec<_> = panel
                    .confirmed_missions()
                    .filter(|pair| !panel.mission_removals.contains(pair))
                    .collect();
                if confirmed_cap
                    .or(panel.mission_removal_cap)
                    .is_some_and(|cap| remaining.len() <= cap)
                {
                    mailbox.quest_staged_retry_at = None;
                    mailbox.quest_staged_blocked =
                        !self.enqueue_mission_tracking(&mut mailbox, &remaining);
                }
            }
            return;
        }
        let cap = if panel.state.mission_tracking && !panel.state.mission_tracking_cap_refusal {
            Some(confirmed_cap.unwrap_or(MAX_FREE_TRACKED_MISSIONS))
        } else {
            confirmed_cap
        };
        if let Some(request) = tracker_request(&mut mailbox.quest, now, cap) {
            let queued = match request {
                TrackerRequest::Query(query) => {
                    let queued = self.enqueue_quest_request(&mut mailbox, &query);
                    mailbox.quest_automated_query = queued;
                    queued
                }
                TrackerRequest::Missions(pairs) => {
                    self.enqueue_mission_tracking(&mut mailbox, &pairs)
                }
            };
            if !queued {
                mailbox.quest.tracker.command_failed();
            }
        }
    }

    fn enqueue_mission_tracking(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        pairs: &[TrackedMission],
    ) -> bool {
        if mailbox.quest_pending {
            return false;
        }
        if !mailbox.quest.state.mission_tracking_cap_refusal
            && pairs.len() > mailbox.quest.state.log.tracked.len()
        {
            // A legacy server accepts up to the wire bound. Use the observed
            // allowance, or the Free limit while account status is unknown.
            let cap = super::view::mission_allowance(mailbox).unwrap_or(MAX_FREE_TRACKED_MISSIONS);
            if pairs.len() > cap {
                mailbox.quest.state.refusal = Some(QuestRefusal::TrackingCapReached {
                    cap: cap as u32,
                });
                return false;
            }
        }
        let request =
            oteryn_client_ui::quest_mission_tracking::request(&mailbox.quest.state, pairs)
                .and_then(|command| {
                    self.commands
                        .send(PlayCommand::Feature(command))
                        .map_err(|_| QuestRefusal::Rejected)
                });
        match request {
            Ok(()) => {
                mailbox.quest.state.refusal = None;
                mailbox.quest.pending_mission_tracking = true;
                mailbox.quest_pending = true;
                true
            }
            Err(refusal) => {
                mailbox.quest.state.refusal = Some(refusal);
                false
            }
        }
    }

    pub fn quest_clean_tracker(&self, completed_only: bool) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.quest;
        if !panel.open || !panel.state.selected {
            return false;
        }
        let tracked = &panel.state.log.tracked;
        if panel.state.mission_tracking {
            let pairs: Vec<_> = if completed_only {
                tracked_missions(tracked, true).collect()
            } else {
                Vec::new()
            };
            return pairs.len() != tracked.len()
                && self.remove_tracked_missions(&mut mailbox, pairs);
        }
        let quest_indexes: Vec<_> = tracked
            .iter()
            .filter(|line| completed_only && !line.completed)
            .map(|line| line.quest_index)
            .collect();
        if quest_indexes.len() == tracked.len() {
            return false;
        }
        self.enqueue_quest_request(&mut mailbox, &QuestLogQuery::Track { quest_indexes })
    }

    fn enqueue_quest_request(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        query: &QuestLogQuery,
    ) -> bool {
        if mailbox.quest_pending {
            return false;
        }
        if let Ok(payload) = request(&mut mailbox.quest, query) {
            mailbox.quest_pending = self.commands.send(PlayCommand::QuestLog(payload)).is_ok();
            if !mailbox.quest_pending {
                mailbox.quest.pending_query = None;
                mailbox.quest.state.refusal.get_or_insert(QuestRefusal::Rejected);
            }
            return mailbox.quest_pending;
        }
        false
    }

    /// Opens the feature panel on Ctrl+J; returns whether the feature consumed the event.
    pub fn quest_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::quest_log::tracker_key(events) {
            self.open_quest_tracker();
            return true;
        }
        if !oteryn_client_ui::quest_log::open_key(events) {
            return false;
        }
        if !self.quest_panel().open {
            self.quest_request(&QuestLogQuery::List);
        }
        self.quest_set_open(true);
        true
    }
}
