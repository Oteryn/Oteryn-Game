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
        if mailbox.quest.pending_mission_tracking {
            mailbox.quest_pending = false;
            mailbox.quest_tracking_accepted_at = None;
        }
        let panel = &mut mailbox.quest;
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
            mailbox.quest_tracking_accepted_at = Some(result.server_sequence);
            mailbox.quest.mission_removals.clear();
            mailbox.quest.mission_removal_cap = None;
            return;
        }
        mailbox.quest.pending_mission_tracking = false;
        mailbox.quest_pending = false;
        let panel = &mut mailbox.quest;
        panel.tracker.command_failed();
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
    }

    pub(in crate::play) fn quest_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.quest_pending = false;
        if result.status != oteryn_client_runtime::CommandStatus::Accepted {
            mailbox.quest.tracker.command_failed();
        }
        let query = mailbox.quest.pending_query.take();
        let preserve_cap = query.as_ref().is_some_and(QuestLogQuery::is_read_only)
            && matches!(mailbox.quest.state.refusal, Some(QuestRefusal::TrackingCapReached { .. }));
        if result.status != oteryn_client_runtime::CommandStatus::Accepted && preserve_cap {
            return;
        }
        if let Some(QuestLogQuery::FirstUnfinishedMission { quest_index }) = query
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
        if query == Some(QuestLogQuery::ListOnly) {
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
                    _ if !preserve_cap => {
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
            .quest_tracking_accepted_at
            .is_some_and(|sequence| match &delta {
                QuestUpdate::Delta(delta) => delta.server_sequence > sequence,
                QuestUpdate::Snapshot(_) => true,
            })
        {
            mailbox.quest_tracking_accepted_at = None;
            mailbox.quest_pending = false;
            panel.pending_mission_tracking = false;
        }
        #[cfg(bevy_shell)]
        let prior = matches!(&delta, QuestUpdate::Delta(_))
            .then(|| before_list(panel))
            .flatten();
        if let Err(refusal) = panel.state.apply_update(&delta) {
            panel.state.refusal = Some(refusal);
            continue;
        }
        #[cfg(bevy_shell)]
        if let Some(prior) = prior {
            mailbox
                .achievement_banners
                .extend(list_changes(panel, &prior));
        }
        if matches!(&delta, QuestUpdate::Snapshot(_)) {
            panel.tracker.reconcile();
            }
        if matches!(
            &panel.state.log.view,
            Some(oteryn_client_runtime::quest_log::QuestLogView::List(_))
        ) {
            panel.tracker.observe(&panel.state.list);
        }
        panel.tracker.confirm_state(&panel.state);
        panel.mission_removals.retain(|pair| {
            oteryn_client_ui::quest_log::tracked_missions(&panel.state.log.tracked, false)
                .any(|tracked| tracked == *pair)
        });
        if panel.mission_removals.is_empty() {
            panel.mission_removal_cap = None;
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
