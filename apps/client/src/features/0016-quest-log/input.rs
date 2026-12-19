use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::quest_log::{
    QuestLogQuery, QuestLogWireError, QuestRefusal, QuestSort, TrackedMission,
    encode_quest_mission_track, request, tracking_query,
};
use oteryn_input_actions::NormalizedInputEvent;
use std::time::{Duration, Instant};

const QUERY_WINDOW: Duration = Duration::from_secs(1);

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
    pub fn quest_request(&self, query: &QuestLogQuery) -> bool {
        Self::enqueue_quest_request(&self.commands, &mut lock(&self.mailbox), query, Instant::now())
    }

    #[cfg(bevy_shell)]
    pub(crate) fn quest_toggle_tracker_automation(&self, remove_completed: bool) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.quest;
        if !panel.tracker_open || !panel.tracker_automation_available() {
            return;
        }
        let enabled = if remove_completed {
            &mut panel.tracker.auto_remove
        } else {
            &mut panel.tracker.auto_add
        };
        *enabled = !*enabled;
    }

    #[cfg(bevy_shell)]
    pub(crate) fn quest_tracker_tick(&self, now: Instant) {
        let mut mailbox = lock(&self.mailbox);
        // A reply bounds server admission even when the preceding request
        // waited in the play queue. Leave a full window after that reply.
        if mailbox.quest_pending
            || mailbox.quest.pending_missions.is_some()
            || mailbox.quest_last_reply.is_some_and(|last| now.duration_since(last) < QUERY_WINDOW)
        {
            return;
        }
        let Some(request) = oteryn_client_ui::quest_log::tracker_request(&mut mailbox.quest, now) else {
            return;
        };
        let busy = mailbox.quest.request_busy;
        let refusal = mailbox.quest.state.refusal;
        let (sent, keep_refusal) = match request {
            oteryn_client_ui::quest_log::TrackerRequest::Query(query) => (
                Self::enqueue_quest_request(&self.commands, &mut mailbox, &query, now),
                matches!(
                    query,
                    QuestLogQuery::ListOnly | QuestLogQuery::FirstUnfinishedMission { .. }
                ),
            ),
            oteryn_client_ui::quest_log::TrackerRequest::Missions(pairs) => (self.enqueue_mission_tracking(&mut mailbox, pairs), false),
        };
        if sent {
            mailbox.quest_automatic_pending = true;
            mailbox.quest.request_busy = busy;
            if keep_refusal {
                mailbox.quest.state.refusal = refusal;
            }
        } else {
            mailbox.quest.tracker.command_failed();
        }
    }

    pub fn quest_toggle_tracking(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.quest;
        if !panel.state.mission_tracking {
            let Some(query) = tracking_query(panel) else {
                return false;
            };
            return Self::enqueue_quest_request(&self.commands, &mut mailbox, &query, Instant::now());
        }
        let Some(pair) = panel.selected_mission() else {
            return false;
        };
        let mut pairs: Vec<_> = panel.confirmed_missions().collect();
        if let Some(index) = pairs.iter().position(|tracked| *tracked == pair) {
            pairs.remove(index);
        } else {
            pairs.push(pair);
        }
        self.enqueue_mission_tracking(&mut mailbox, pairs)
    }

    pub fn quest_clean_tracker(&self, completed_only: bool) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.quest;
        if !panel.open || !panel.state.selected {
            return false;
        }
        let tracked = &panel.state.log.tracked;
        if panel.state.mission_tracking {
            let pairs: Vec<_> = tracked
                .iter()
                .flat_map(|line| {
                    line.missions
                        .iter()
                        .filter(|mission| completed_only && !mission.done)
                        .map(|mission| TrackedMission {
                            quest_index: line.quest_index,
                            mission_index: mission.mission_index,
                        })
                })
                .collect();
            return pairs.len() != tracked.len()
                && self.enqueue_mission_tracking(&mut mailbox, pairs);
        }
        let quest_indexes: Vec<_> = tracked
            .iter()
            .filter(|line| completed_only && !line.completed)
            .map(|line| line.quest_index)
            .collect();
        if quest_indexes.len() == tracked.len() {
            return false;
        }
        Self::enqueue_quest_request(&self.commands, &mut mailbox, &QuestLogQuery::Track { quest_indexes }, Instant::now())
    }

    fn enqueue_mission_tracking(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        pairs: Vec<TrackedMission>,
    ) -> bool {
        let now = Instant::now();
        if !request_available(mailbox, now) || !mailbox.quest.state.selected {
            return false;
        }
        let panel = &mut mailbox.quest;
        match encode_quest_mission_track(&pairs) {
            Ok(payload) => {
                mailbox.quest_pending = self.commands.send(PlayCommand::QuestLog(payload)).is_ok();
                if mailbox.quest_pending {
                    panel.pending_missions = Some(pairs);
                    panel.state.refusal = None;
                } else {
                    panel.state.refusal = Some(QuestRefusal::ReconciliationRequired);
                }
            }
            Err(QuestLogWireError::LimitExceeded) => {
                panel.state.refusal = Some(QuestRefusal::LimitExceeded);
            }
            Err(QuestLogWireError::Malformed) => {
                panel.state.refusal = Some(QuestRefusal::Malformed);
            }
        }
        mailbox.quest_pending
    }

    pub(super) fn enqueue_quest_request(
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        mailbox: &mut crate::play::mailbox::Mailbox,
        query: &QuestLogQuery,
        now: Instant,
    ) -> bool {
        if !request_available(mailbox, now) {
            return false;
        }
        if let Ok(payload) = request(&mut mailbox.quest, query) {
            if matches!(query, QuestLogQuery::Quest { .. } | QuestLogQuery::List) {
                mailbox.quest.tracker_selection = None;
            }
            mailbox.quest_pending = commands.send(PlayCommand::QuestLog(payload)).is_ok();
            if !mailbox.quest_pending {
                mailbox.quest.pending_query = None;
                mailbox.quest.state.refusal =
                    Some(oteryn_client_ui::quest_log::QuestRefusal::Rejected);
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
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.quest.open {
            self.queue_quest_open(&mut mailbox, false);
        }
        true
    }

    #[cfg(bevy_shell)]
    pub(crate) fn open_quest_log(&self, list_only: bool) {
        self.queue_quest_open(&mut lock(&self.mailbox), list_only);
    }

    fn queue_quest_open(&self, mailbox: &mut crate::play::mailbox::Mailbox, list_only: bool) {
        use crate::play::activity_scope::PanelRead;
        mailbox.open_panel_read(PanelRead::Quest, &self.commands, if list_only {
            |mailbox, commands| {
                Self::enqueue_quest_request(commands, mailbox, &QuestLogQuery::ListOnly, Instant::now());
            }
        } else {
            |mailbox, commands| {
                Self::enqueue_quest_request(commands, mailbox, &QuestLogQuery::List, Instant::now());
            }
        });
        mailbox.quest.tracker.defer_list_poll(Instant::now());
    }
}

fn request_available(mailbox: &mut crate::play::mailbox::Mailbox, now: Instant) -> bool {
    // Compare the foreground enqueue time with the acknowledged poll window.
    // Either foreground encoding can spend the one remaining slot.
    let automatic_budget_used = mailbox.quest_last_automatic_reply.is_some_and(|automatic| {
        now.duration_since(automatic) < QUERY_WINDOW
            && mailbox.quest_last_reply.is_some_and(|last| last > automatic)
    });
    let busy = mailbox.quest_pending || mailbox.quest.pending_missions.is_some() || automatic_budget_used;
    mailbox.quest.request_busy = busy;
    !busy
}

#[cfg(all(test, bevy_shell))]
#[path = "input/timing_tests.rs"]
mod timing_tests;
