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
        let mut mailbox = lock(&self.mailbox);
        if let QuestLogQuery::Quest { quest_index } = query {
            // The list that still waits must not close the quest chosen after it.
            if mailbox.quest.wished_list.is_some() {
                mailbox.quest.wished_list = Some(QuestLogQuery::ListOnly);
            }
            // A quest clicked while the server still answers opens right after that answer.
            if mailbox.quest.state.selected && !request_available(&mut mailbox, Instant::now()) {
                mailbox.quest.request_busy = false;
                mailbox.quest.wished_quest = Some(*quest_index);
                return true;
            }
            mailbox.quest.wished_quest = None;
        }
        Self::enqueue_quest_request(&self.commands, &mut mailbox, query, Instant::now())
    }

    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    pub fn quest_toggle_tracker_automation(&self, remove_completed: bool) {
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

    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    pub fn quest_tracker_tick(&self, now: Instant) {
        let mut mailbox = lock(&self.mailbox);
        // A reply bounds server admission even when the preceding request
        // waited in the play queue. Leave a full window after that reply.
        if mailbox.quest_pending
            || mailbox.quest.pending_missions.is_some()
            || mailbox
                .quest_last_reply
                .is_some_and(|last| now.duration_since(last) < QUERY_WINDOW)
        {
            return;
        }
        #[cfg(bevy_shell)]
        if let Some((at, premium)) = mailbox.premium_game.view.current_quest_tracker_premium() {
            use oteryn_client_ui::quest_log::{
                MAX_FREE_TRACKED_MISSIONS, MAX_PREMIUM_TRACKED_MISSIONS,
            };
            let cap = if premium {
                MAX_PREMIUM_TRACKED_MISSIONS
            } else {
                MAX_FREE_TRACKED_MISSIONS
            };
            mailbox.quest.tracker.observe_mission_allowance(cap, at);
        }
        if let Some(lookup) = &mailbox.quest_legacy_lookup
            && let Some(restore) = &lookup.restore
        {
            let query = if lookup.restore_refusals == 2 {
                QuestLogQuery::ListOnly
            } else {
                restore.clone()
            };
            self.enqueue_background_quest_query(&mut mailbox, &query, now);
            return;
        }
        if self.send_quest_wishes(&mut mailbox, now) {
            return;
        }
        let panel = &mailbox.quest;
        if !panel.mission_removals.is_empty() {
            let remaining = panel
                .confirmed_missions()
                .filter(|pair| !panel.mission_removals.contains(pair))
                .collect::<Vec<_>>();
            if (panel.open || panel.tracker_open)
                && panel
                    .tracker
                    .mission_cap()
                    .is_none_or(|cap| remaining.len() <= cap)
            {
                self.enqueue_mission_tracking(&mut mailbox, remaining, now);
            }
            return;
        }
        let Some(request) = oteryn_client_ui::quest_log::tracker_request(&mut mailbox.quest, now)
        else {
            return;
        };
        let busy = mailbox.quest.request_busy;
        let refusal = mailbox.quest.state.refusal;
        let (sent, keep_refusal) = match request {
            oteryn_client_ui::quest_log::TrackerRequest::Query(query) => {
                let sent = self.enqueue_background_quest_query(&mut mailbox, &query, now);
                if sent && let QuestLogQuery::Quest { quest_index } = query {
                    use oteryn_client_ui::quest_log::QuestLogView;
                    // Waiting for the detail delta suppresses restorations until the
                    // background query has actually moved the peer's view.
                    let restore = match &mailbox.quest.state.log.view {
                        Some(QuestLogView::Line(line)) => Some(QuestLogQuery::Quest {
                            quest_index: line.quest_index,
                        }),
                        Some(QuestLogView::List(_)) => Some(QuestLogQuery::List),
                        None => None,
                    };
                    mailbox.quest_legacy_lookup = Some(crate::play::mailbox::LegacyQuestLookup {
                        index: quest_index,
                        restore,
                        restore_refusals: 0,
                        reply_after: None,
                        detail_complete: false,
                    });
                }
                (sent, true)
            }
            oteryn_client_ui::quest_log::TrackerRequest::Missions(pairs) => {
                (self.enqueue_mission_tracking(&mut mailbox, pairs, now), false)
            }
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

    /// Sends what the player clicked during an earlier request; returns whether it sent.
    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    fn send_quest_wishes(&self, mailbox: &mut crate::play::mailbox::Mailbox, now: Instant) -> bool {
        if mailbox.quest.wishes.is_empty()
            && mailbox.quest.wished_quest.is_none()
            && mailbox.quest.wished_list.is_none()
        {
            return false;
        }
        if !request_available(mailbox, now) {
            mailbox.quest.request_busy = false;
            return false;
        }
        let wishes = std::mem::take(&mut mailbox.quest.wishes);
        let confirmed: Vec<_> = mailbox.quest.confirmed_missions().collect();
        let mut pairs: Vec<_> = confirmed
            .iter()
            .copied()
            .filter(|pair| wishes.get(pair) != Some(&false))
            .collect();
        let kept = pairs.len();
        pairs.extend(
            wishes
                .iter()
                .filter(|(pair, tracked)| **tracked && !confirmed.contains(pair))
                .map(|(pair, _)| *pair),
        );
        if pairs.len() > kept {
            return self.enqueue_mission_tracking(mailbox, pairs, now);
        }
        if kept < confirmed.len() {
            return self.remove_tracked_missions(mailbox, pairs, now);
        }
        if let Some(query) = mailbox.quest.wished_list.take() {
            return Self::enqueue_quest_request(&self.commands, mailbox, &query, now);
        }
        let Some(quest_index) = mailbox.quest.wished_quest.take() else {
            return false;
        };
        Self::enqueue_quest_request(
            &self.commands,
            mailbox,
            &QuestLogQuery::Quest { quest_index },
            now,
        )
    }

    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    fn enqueue_background_quest_query(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        query: &QuestLogQuery,
        now: Instant,
    ) -> bool {
        let selection = mailbox.quest.tracker_selection;
        let busy = mailbox.quest.request_busy;
        let refusal = mailbox.quest.state.refusal;
        let sent = Self::enqueue_quest_request(&self.commands, mailbox, query, now);
        if sent {
            mailbox.quest_automatic_pending = true;
            mailbox.quest.tracker_selection = selection;
            mailbox.quest.request_busy = busy;
            mailbox.quest.state.refusal = refusal;
        }
        sent
    }

    pub fn quest_toggle_tracking(&self) -> bool {
        self.toggle_tracking(None)
    }

    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    pub fn quest_toggle_displayed_tracking(
        &self,
        quest: Option<u32>,
        mission: Option<u32>,
    ) -> bool {
        let Some(quest) = quest else {
            return false;
        };
        self.toggle_tracking(Some((quest, mission)))
    }

    fn toggle_tracking(&self, displayed: Option<(u32, Option<u32>)>) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.quest;
        if let Some((quest, mission)) = displayed
            && (!panel.open
                || panel.journal_line().map(|line| line.quest_index) != Some(quest)
                || (panel.state.mission_tracking && panel.mission != mission))
        {
            return false;
        }
        if !panel.state.mission_tracking {
            let Some(query) = tracking_query(panel) else {
                return false;
            };
            return Self::enqueue_quest_request(
                &self.commands,
                &mut mailbox,
                &query,
                Instant::now(),
            );
        }
        let Some(pair) = panel.selected_mission() else {
            return false;
        };
        let mut pairs: Vec<_> = panel.confirmed_missions().collect();
        // An earlier click can still wait after the answer. This one joins it, so that two clicks
        // on one mission undo each other.
        if !request_available(&mut mailbox, Instant::now()) || !mailbox.quest.wishes.is_empty() {
            mailbox.quest.request_busy = false;
            mailbox.quest.wish_turned(pair);
            return true;
        }
        let panel = &mut mailbox.quest;
        if panel.mission_removals.remove(&pair) {
            return true;
        }
        if let Some(index) = pairs.iter().position(|tracked| *tracked == pair) {
            pairs.remove(index);
            return self.remove_tracked_missions(&mut mailbox, pairs, Instant::now());
        }
        if !panel.mission_removals.is_empty() {
            return false;
        }
        pairs.push(pair);
        self.enqueue_mission_tracking(&mut mailbox, pairs, Instant::now())
    }

    fn remove_tracked_missions(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        mut remaining: Vec<TrackedMission>,
        now: Instant,
    ) -> bool {
        if !request_available(mailbox, now) {
            return false;
        }
        let panel = &mut mailbox.quest;
        remaining.retain(|pair| !panel.mission_removals.contains(pair));
        let over_cap = panel
            .tracker
            .mission_cap()
            .is_some_and(|cap| remaining.len() > cap);
        if over_cap || !panel.mission_removals.is_empty() {
            panel.mission_removals = panel
                .confirmed_missions()
                .filter(|pair| !remaining.contains(pair))
                .collect();
        }
        if over_cap {
            panel.state.refusal = None;
            return true;
        }
        self.enqueue_mission_tracking(mailbox, remaining, now)
    }

    /// Takes one mission, or its whole quest without mission tracking, out of the tracker.
    #[cfg(bevy_shell)]
    pub fn quest_untrack(&self, quest_index: u32, mission_index: u32) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.quest;
        if !panel.state.selected {
            return false;
        }
        if !panel.state.mission_tracking {
            let quest_indexes: Vec<_> = panel
                .state
                .log
                .tracked
                .iter()
                .map(|line| line.quest_index)
                .filter(|index| *index != quest_index)
                .collect();
            return quest_indexes.len() != panel.state.log.tracked.len()
                && Self::enqueue_quest_request(
                    &self.commands,
                    &mut mailbox,
                    &QuestLogQuery::Track { quest_indexes },
                    Instant::now(),
                );
        }
        let gone = TrackedMission {
            quest_index,
            mission_index,
        };
        let pairs = panel
            .confirmed_missions()
            .filter(|pair| *pair != gone)
            .collect();
        self.untrack_missions(&mut mailbox, pairs)
    }

    /// Keeps only these missions, now or as soon as the request on its way is answered.
    fn untrack_missions(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        remaining: Vec<TrackedMission>,
    ) -> bool {
        let gone: Vec<_> = mailbox
            .quest
            .confirmed_missions()
            .filter(|pair| !remaining.contains(pair))
            .collect();
        if gone.is_empty() {
            return false;
        }
        if !request_available(mailbox, Instant::now()) {
            mailbox.quest.request_busy = false;
            mailbox
                .quest
                .wishes
                .extend(gone.into_iter().map(|pair| (pair, false)));
            return true;
        }
        self.remove_tracked_missions(mailbox, remaining, Instant::now())
    }

    pub fn quest_clean_tracker(&self, completed_only: bool) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.quest;
        if !(panel.open || panel.tracker_open) || !panel.state.selected {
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
            // Every mission goes, those the player has just chosen as well.
            let mut chosen = Vec::new();
            if !completed_only {
                let quest = &mut mailbox.quest;
                quest.wishes.retain(|_, tracked| !*tracked);
                chosen.extend(quest.pending_missions.iter().flatten().copied());
                quest
                    .wishes
                    .extend(chosen.iter().map(|pair| (*pair, false)));
            }
            return self.untrack_missions(&mut mailbox, pairs) || !chosen.is_empty();
        }
        let quest_indexes: Vec<_> = tracked
            .iter()
            .filter(|line| completed_only && !line.completed)
            .map(|line| line.quest_index)
            .collect();
        if quest_indexes.len() == tracked.len() {
            return false;
        }
        Self::enqueue_quest_request(
            &self.commands,
            &mut mailbox,
            &QuestLogQuery::Track { quest_indexes },
            Instant::now(),
        )
    }

    fn enqueue_mission_tracking(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        pairs: Vec<TrackedMission>,
        now: Instant,
    ) -> bool {
        if !request_available(mailbox, now) || !mailbox.quest.state.selected {
            return false;
        }
        let panel = &mut mailbox.quest;
        if let Some(cap) = panel.tracker.mission_cap()
            && pairs.len() > cap
            && pairs.len() > panel.confirmed_missions().count()
        {
            panel.state.refusal = Some(QuestRefusal::TrackingCapReached { cap: cap as u32 });
            return false;
        }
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
    pub fn open_quest_log(&self, list_only: bool) {
        self.queue_quest_open(&mut lock(&self.mailbox), list_only);
    }

    /// Reads the list of the opened journal, now or once the server takes the next request.
    fn read_quest_list(
        mailbox: &mut crate::play::mailbox::Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        query: QuestLogQuery,
    ) {
        if mailbox.quest.state.selected && !request_available(mailbox, Instant::now()) {
            mailbox.quest.request_busy = false;
            mailbox.quest.wished_list = Some(query);
            return;
        }
        Self::enqueue_quest_request(commands, mailbox, &query, Instant::now());
    }

    fn queue_quest_open(&self, mailbox: &mut crate::play::mailbox::Mailbox, list_only: bool) {
        use crate::play::activity_scope::PanelRead;
        mailbox.open_panel_read(
            PanelRead::Quest,
            &self.commands,
            if list_only {
                |mailbox, commands| {
                    Self::read_quest_list(mailbox, commands, QuestLogQuery::ListOnly)
                }
            } else {
                |mailbox, commands| Self::read_quest_list(mailbox, commands, QuestLogQuery::List)
            },
        );
        mailbox.quest.tracker.defer_list_poll(Instant::now());
    }
}

fn request_available(mailbox: &mut crate::play::mailbox::Mailbox, now: Instant) -> bool {
    // The server takes two requests a second, reads and tracking together. Each one was
    // admitted before its answer, so the second last answer tells when there is room again.
    let budget_used = mailbox
        .quest_reply_before
        .is_some_and(|before| now.duration_since(before) < QUERY_WINDOW);
    let busy = mailbox.quest_pending || mailbox.quest.pending_missions.is_some() || budget_used;
    mailbox.quest.request_busy = busy;
    !busy
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[path = "input/timing_tests.rs"]
mod timing_tests;
