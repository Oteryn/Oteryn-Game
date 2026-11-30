use crate::play::{Outbox, Pushed};
use oteryn_client_runtime::quest_log::{
    QuestLog, QuestLogQuery, QuestMissionTrackRefusal, QuestRefusal, QuestState, QuestUpdate,
    decode_quest_mission_track,
};
use oteryn_session::{AppliedDelta, Session, SessionError, SessionStream};

pub(in crate::play) fn quest_log(pushed: &mut Pushed, delta: AppliedDelta<QuestLog>) {
    pushed.quests.push(QuestUpdate::Delta(delta));
}

pub(in crate::play) fn initial<S: SessionStream>(session: &Session<S>) -> QuestState {
    // Session admission has already validated the selected domain's snapshot.
    QuestState::from_snapshot(session.selected_capabilities(), session.gated_snapshot(16))
        .unwrap_or_else(|refusal| QuestState {
            refusal: Some(refusal),
            ..QuestState::default()
        })
}

pub(in crate::play) async fn send<S: SessionStream>(
    session: &mut Session<S>,
    payload: &[u8],
) -> Result<oteryn_session::GatedCommandResult, SessionError> {
    oteryn_client_runtime::quest_log::send(session, payload).await
}

impl Outbox {
    pub(in crate::play) fn quest_initialize(&self, state: QuestState) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.quest_pending = false;
        mailbox.quest_delta_expected_after = None;
        mailbox.quest_automated_query = false;
        mailbox.quest_staged_blocked = false;
        mailbox.quest_staged_retry_at = None;
        let panel = &mut mailbox.quest;
        panel.pending_query = None;
        panel.tracker.reconcile();
        panel.pinned.clear();
        panel.hidden.clear();
        panel.show_hidden = false;
        panel.tracker_selection = None;
        panel.pending_mission_tracking = false;
        panel.mission_tracking_cap = None;
        panel.mission_tracking_cap_observed = None;
        panel.mission_removals.clear();
        panel.mission_removal_cap = None;
        if matches!(
            &state.log.view,
            Some(oteryn_client_runtime::quest_log::QuestLogView::List(_))
        ) {
            panel.tracker.observe(&state.list);
        }
        panel.state = state;
    }

    pub(in crate::play) fn quest_tracking_result(
        &self,
        result: &oteryn_session::GatedCommandResult,
    ) {
        use oteryn_session::CommandStatus;
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        if !mailbox.quest.pending_mission_tracking {
            return;
        }
        if result.status == CommandStatus::Accepted && result.payload.is_empty() {
            mailbox.quest_delta_expected_after = Some(result.server_sequence);
            mailbox.quest.mission_removals.clear();
            mailbox.quest.mission_removal_cap = None;
            return;
        }
        mailbox.quest.pending_mission_tracking = false;
        mailbox.quest_pending = false;
        let panel = &mut mailbox.quest;
        let staged = !panel.mission_removals.is_empty();
        panel.tracker.command_failed();
        if staged && result.status == CommandStatus::Rejected && result.payload.is_empty() {
            // The shared quest rate limit produces an empty refusal. Retry after the
            // window has drained, using the confirmed selection at that time.
            mailbox.quest_staged_retry_at =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(1));
            return;
        }
        if result.status == CommandStatus::Rejected
            && let Ok(QuestMissionTrackRefusal::TrackingCapReached { cap }) =
                QuestMissionTrackRefusal::decode(&result.payload)
        {
            panel.mission_tracking_cap = Some(cap as usize);
            panel.mission_tracking_cap_observed = Some(std::time::Instant::now());
            if panel.mission_removal_cap.is_some() {
                panel.mission_removal_cap = Some(cap as usize);
            }
            panel.state.refusal = Some(QuestRefusal::TrackingCapReached { cap });
        } else if let Err(refusal) = panel.state.record_result(result.status, &result.payload) {
            panel.state.refusal = Some(refusal);
        }
        mailbox.quest_staged_blocked = staged
            && !matches!(panel.state.refusal, Some(QuestRefusal::TrackingCapReached { .. }));
        mailbox.quest_staged_retry_at = None;
    }

    pub(in crate::play) fn quest_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        use oteryn_session::CommandStatus;
        let Some(query) = mailbox.quest.pending_query.take() else {
            return;
        };
        let automated = std::mem::take(&mut mailbox.quest_automated_query);
        mailbox.quest_pending = false;
        if result.status != CommandStatus::Accepted {
            mailbox.quest.tracker.command_failed();
        }
        if automated
            && matches!(query, QuestLogQuery::FirstUnfinishedMission { .. })
            && result.status == CommandStatus::Rejected
            && result.payload.is_empty()
        {
            // This may be rate limiting or an older peer. The next discovery
            // attempt stays read-only so it cannot replace the journal view.
            return;
        }
        let preserve_cap = query.is_read_only()
            && matches!(mailbox.quest.state.refusal, Some(QuestRefusal::TrackingCapReached { .. }));
        if result.status != CommandStatus::Accepted && automated && preserve_cap {
            return;
        }
        if let QuestLogQuery::FirstUnfinishedMission { quest_index } = query
            && result.status == oteryn_client_runtime::CommandStatus::Accepted
        {
            let panel = &mut mailbox.quest;
            match decode_quest_mission_track(&result.payload) {
                Ok(pairs) if pairs.is_empty() || (pairs.len() == 1 && pairs[0].quest_index == quest_index) => {
                    panel.tracker.observe_candidate(quest_index, pairs.first().copied());
                    if !preserve_cap {
                        panel.state.refusal = None;
                    }
                }
                _ if !preserve_cap => panel.state.refusal = Some(QuestRefusal::Malformed),
                _ => {}
            }
            return;
        }
        if query == QuestLogQuery::ListOnly {
            if result.status == oteryn_client_runtime::CommandStatus::Accepted {
                match oteryn_client_runtime::quest_log::decode_quest_log(&result.payload) {
                    Ok(QuestLog {
                        map_marks: _,
                        view: Some(oteryn_client_runtime::quest_log::QuestLogView::List(list)),
                        tracked,
                    }) if tracked.is_empty() => {
                        let panel = &mut mailbox.quest;
                        #[cfg(bevy_shell)]
                        let prior = before_list(panel);
                        panel.tracker.observe(&list);
                        panel.state.list = list;
                        panel.tracker.confirm_state(&panel.state);
                        if !preserve_cap {
                            panel.state.refusal = None;
                        }
                        #[cfg(bevy_shell)]
                        if let Some(prior) = prior {
                            let changes = list_changes(panel, &prior);
                            mailbox.achievement_banners.extend(changes);
                        }
                    }
                    _ if !automated || !preserve_cap => {
                        mailbox.quest.state.refusal = Some(QuestRefusal::Malformed);
                    }
                    _ => {}
                }
            } else if let Err(refusal) = mailbox
                .quest
                .state
                .record_result(result.status, &result.payload)
            {
                mailbox.quest.state.refusal = Some(refusal);
            }
            return;
        }
        if let Err(refusal) = mailbox
            .quest
            .state
            .record_result(result.status, &result.payload)
        {
            mailbox.quest.state.refusal = Some(refusal);
        }
    }
}

#[cfg(bevy_shell)]
fn before_list(
    panel: &oteryn_client_ui::quest_log::QuestPanel,
) -> Option<std::collections::BTreeMap<u32, bool>> {
    (panel.tracker.observed_list()
        || !panel.state.list.is_empty()
        || matches!(
            panel.state.log.view,
            Some(oteryn_client_runtime::quest_log::QuestLogView::List(_))
        ))
    .then(|| {
        panel
            .state
            .list
            .iter()
            .map(|q| (q.quest_index, q.completed))
            .collect()
    })
}

#[cfg(bevy_shell)]
fn list_changes(
    panel: &oteryn_client_ui::quest_log::QuestPanel,
    prior: &std::collections::BTreeMap<u32, bool>,
) -> Vec<String> {
    panel
        .state
        .list
        .iter()
        .filter_map(|entry| {
            let label = match prior.get(&entry.quest_index) {
                Some(false) if entry.completed => "Quest completed",
                None if !entry.completed => "Quest started",
                _ => return None,
            };
            Some(format!("{label}: {}", panel.title(entry.quest_index)))
        })
        .collect()
}

pub(in crate::play) fn reduce(
    mailbox: &mut crate::play::mailbox::Mailbox,
    deltas: Vec<QuestUpdate>,
) {
    let panel = &mut mailbox.quest;
    for delta in deltas {
        if mailbox
            .quest_delta_expected_after
            .is_some_and(|sequence| match &delta {
                QuestUpdate::Delta(delta) => delta.server_sequence > sequence,
                QuestUpdate::Snapshot(_) => true,
            })
        {
            mailbox.quest_delta_expected_after = None;
            mailbox.quest_pending = false;
            panel.pending_mission_tracking = false;
            panel.pending_query = None;
        }
        #[cfg(bevy_shell)]
        let prior = matches!(&delta, QuestUpdate::Delta(_))
            .then(|| before_list(panel))
            .flatten();
        if let Err(refusal) = panel.state.apply_update(&delta) {
            panel.state.refusal = Some(refusal);
            continue;
        }
        mailbox.quest_staged_blocked = false;
        #[cfg(bevy_shell)]
        if let Some(prior) = prior {
            mailbox
                .achievement_banners
                .extend(list_changes(panel, &prior));
        }
        if matches!(&delta, QuestUpdate::Snapshot(_)) {
            panel.tracker.reconcile();
            }
        match &panel.state.log.view {
            Some(oteryn_client_runtime::quest_log::QuestLogView::List(_)) => {
                panel.tracker.observe(&panel.state.list);
            }
            Some(oteryn_client_runtime::quest_log::QuestLogView::Line(line))
                if panel.state.mission_tracking =>
            {
                // The connection emits refreshes and command replies in order.
                // A line buffered before this lookup's reply is older than the
                // lookup observation. It can still update the foreground view.
                if !matches!(
                    panel.pending_query,
                    Some(QuestLogQuery::FirstUnfinishedMission { quest_index })
                        if quest_index == line.quest_index
                ) {
                    panel.tracker.observe_line(line);
                }
            }
            _ => {}
        }
        panel.tracker.confirm_state(&panel.state);
        panel.mission_removals.retain(|pair| {
            oteryn_client_ui::quest_log::tracked_missions(&panel.state.log.tracked, false)
                .any(|tracked| tracked == *pair)
        });
        if panel.mission_removals.is_empty() {
            panel.mission_removal_cap = None;
            mailbox.quest_staged_retry_at = None;
        }
        if panel.tracker_selection.is_some() && panel.tracker_line().is_none() {
            panel.tracker_selection = None;
        }
        let missions = panel
            .journal_line()
            .map_or(&[][..], |line| line.missions.as_slice());
        if !missions
            .iter()
            .any(|m| Some(m.mission_index) == panel.mission)
        {
            panel.mission = missions.first().map(|m| m.mission_index);
        }
    }
}

/// Other gated features can subscribe to the same session notification when they cache a domain.
pub(in crate::play) fn snapshot_replaced(
    pushed: &mut Pushed,
    snapshot: AppliedDelta<oteryn_session::GatedSnapshot>,
) {
    if snapshot.value.domain_id == 16 {
        pushed.quests.push(QuestUpdate::Snapshot(snapshot.value));
    }
}
