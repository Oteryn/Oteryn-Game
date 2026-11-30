use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::quest_log::QuestPanel;

pub(super) fn mission_allowance(mailbox: &crate::play::mailbox::Mailbox) -> Option<usize> {
    if !mailbox.quest.state.mission_tracking {
        return None;
    }
    let reported_cap = mailbox.quest.mission_tracking_cap_observed
        .zip(mailbox.quest.mission_tracking_cap);
    #[cfg(bevy_shell)]
    if let Some((observed_at, premium)) = mailbox.premium_game.view.current_quest_tracker_premium()
    {
        if let Some((reported_at, cap)) = reported_cap
            && reported_at > observed_at
        {
            return Some(cap);
        }
        use oteryn_client_ui::quest_log::{MAX_FREE_TRACKED_MISSIONS, MAX_PREMIUM_TRACKED_MISSIONS};
        return Some(if premium {
            MAX_PREMIUM_TRACKED_MISSIONS
        } else {
            MAX_FREE_TRACKED_MISSIONS
        });
    }
    reported_cap
        .filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(30))
        .map(|(_, cap)| cap)
}

impl PlayLink {
    #[must_use]
    pub fn quest_window_open(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.quest.open || mailbox.quest.tracker_open
    }

    /// Presentation visibility only; confirmed quest/tracker state is retained.
    pub fn quest_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.quest.open = open;
        if !open {
            mailbox.quest.tracker_selection = None;
            mailbox.quest.mission_removals.clear();
            mailbox.quest.mission_removal_cap = None;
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
    pub(crate) fn update_quest_snapshot(&self, snapshot: &mut QuestPanel) -> bool {
        let mailbox = lock(&self.mailbox);
        let cap = mission_allowance(&mailbox);
        let old_cap = std::mem::replace(
            &mut snapshot.mission_tracking_cap,
            mailbox.quest.mission_tracking_cap,
        );
        let changed = mailbox.quest != *snapshot || cap != old_cap;
        if changed {
            snapshot.clone_from(&mailbox.quest);
        }
        snapshot.mission_tracking_cap = cap;
        changed
    }

    #[cfg(bevy_shell)]
    pub(crate) fn quest_sort_selection(&self) -> usize {
        lock(&self.mailbox).quest.list_sort.selection()
    }

    /// A consistent projection for the native feature window and recorded-frame tests.
    #[must_use]
    pub fn quest_panel(&self) -> QuestPanel {
        let mailbox = lock(&self.mailbox);
        let mut panel = mailbox.quest.clone();
        panel.mission_tracking_cap = mission_allowance(&mailbox);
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
    pub(crate) fn refresh_quest_allowance(&self) {
        let should_refresh = {
            let mailbox = lock(&self.mailbox);
            let premium = &mailbox.premium_game;
            mailbox.quest.state.mission_tracking
                && (mailbox.quest.open || mailbox.quest.tracker_open)
                && (!premium.view.fresh()
                    || premium.view.current_quest_tracker_premium().is_some_and(|(observed_at, _)| {
                        mailbox.quest.mission_tracking_cap_observed.is_some_and(|reported_at| reported_at > observed_at)
                    }))
                && premium
                    .started
                    .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(30))
        };
        if should_refresh {
            self.premium_overview_refresh();
        }
    }

    pub fn quest_tracker_visible(&self) -> bool {
        lock(&self.mailbox).quest.tracker_open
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
            panel.open = true;
        }
    }
    pub fn open_quest_tracker(&self) {
        self.quest_request(&oteryn_client_ui::quest_log::QuestLogQuery::ListOnly);
        lock(&self.mailbox).quest.tracker_open = true;
    }
}

#[cfg(all(test, bevy_shell))]
impl crate::play::Outbox {
    pub(crate) fn bevy_journal_quest_state(
        &self,
        state: oteryn_client_runtime::quest_log::QuestState,
    ) {
        self.quest_initialize(state);
    }

    pub(crate) fn bevy_journal_auto_track_fixture(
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
#[cfg(all(test, bevy_shell))]
impl crate::play::Outbox {
    pub(crate) fn bevy_journal_quest_result(&self, result: &oteryn_session::GatedCommandResult) {
        self.quest_result(result);
    }
}

#[cfg(all(test, bevy_shell))]
impl crate::play::Outbox {
    pub(crate) fn bevy_journal_tracking_refusal(&self, cap: u32, age: std::time::Duration) {
        use oteryn_client_runtime::quest_log::QuestMissionTrackRefusal;
        use oteryn_session::{CommandStatus, GatedCommandResult};
        self.quest_tracking_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: QuestMissionTrackRefusal::TrackingCapReached { cap }.encode(),
        });
        if !age.is_zero() {
            lock(&self.0).quest.mission_tracking_cap_observed =
                Some(std::time::Instant::now() - age);
        }
    }

    pub(crate) fn bevy_journal_premium_observation(&self, age: std::time::Duration) -> Option<()> {
        use oteryn_protocol_oteryn::premium_overview::{Overview, State};
        use oteryn_session::{CommandStatus, GatedCommandResult};
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.premium_game;
        panel.selected = true;
        {
            let command = panel.request()?;
            panel.started = Some(std::time::Instant::now() - age);
            let overview = Overview {
                state: State::Active,
                observed_at_us: 1,
                expires_at_us: Some(120_000_001),
                valid_for_us: 60_000_000,
                authority_revision: 1,
                features: vec![],
            };
            panel.apply(&command, &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: overview.encode()?,
            });
        }
        Some(())
    }
}
