use crate::play::{Outbox, Pushed};
use oteryn_client_runtime::quest_log::{
    QuestLog, QuestLogQuery, QuestLogView, QuestState, QuestUpdate,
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
        mailbox.quest_last_reply = None;
        mailbox.quest_reply_before = None;
        mailbox.quest_automatic_pending = false;
        if mailbox.quest_legacy_lookup.take().is_some() {
            mailbox.quest_pending = false;
            mailbox.quest.pending_query = None;
        }
        let panel = &mut mailbox.quest;
        panel.request_busy = false;
        panel.pinned.clear();
        panel.hidden.clear();
        panel.show_hidden = false;
        panel.tracker_selection = None;
        panel.pending_missions = None;
        panel.mission_removals.clear();
        panel.clear_wishes();
        if matches!(
            &state.log.view,
            Some(oteryn_client_runtime::quest_log::QuestLogView::List(_))
        ) {
            panel.tracker.observe(&state.list);
        }
        panel.state = state;
        if panel.open {
            panel.tracker.defer_list_poll(std::time::Instant::now());
        }
    }

    pub(in crate::play) fn quest_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mailbox = &mut *crate::play::mailbox::lock(&self.0);
        mailbox.quest.request_busy = false;
        let automatic = std::mem::take(&mut mailbox.quest_automatic_pending);
        if std::mem::take(&mut mailbox.quest_pending) {
            let acknowledged_at = std::time::Instant::now();
            mailbox.quest_reply_before = mailbox.quest_last_reply.replace(acknowledged_at);
        }
        if automatic
            && matches!(
                mailbox.quest.pending_query,
                Some(QuestLogQuery::Quest { .. } | QuestLogQuery::List)
            )
            && let Some(lookup) = mailbox.quest_legacy_lookup.as_mut()
        {
            if result.status == oteryn_client_runtime::CommandStatus::Accepted
                && result.payload.is_empty()
            {
                lookup.reply_after = Some(result.server_sequence);
                mailbox.quest_pending = true;
            } else {
                mailbox.quest.pending_query = None;
                if !lookup.detail_complete {
                    // Empty refusals include rate limits. Retry the legacy detail
                    // once the normal acknowledged query window has drained.
                    mailbox.quest_legacy_lookup = None;
                } else if result.status == oteryn_client_runtime::CommandStatus::Rejected
                    && result.payload.is_empty()
                {
                    lookup.restore_refusals = lookup.restore_refusals.saturating_add(1);
                    if lookup.restore == Some(QuestLogQuery::List) && lookup.restore_refusals >= 2 {
                        lookup.restore = None;
                    }
                } else {
                    lookup.restore = None;
                }
            }
            return;
        }
        if !automatic
            && result.status == oteryn_client_runtime::CommandStatus::Accepted
            && matches!(
                mailbox.quest.pending_query,
                Some(QuestLogQuery::Quest { .. } | QuestLogQuery::List)
            )
        {
            mailbox.quest_legacy_lookup = None;
        }
        let panel = &mut mailbox.quest;
        if panel.pending_missions.is_some() {
            use oteryn_client_runtime::quest_log::{QuestMissionTrackRefusal, QuestRefusal};
            if result.status == oteryn_client_runtime::CommandStatus::Rejected
                && let Ok(QuestMissionTrackRefusal::TrackingCapReached { cap }) =
                    QuestMissionTrackRefusal::decode(&result.payload)
            {
                panel.state.refusal = Some(QuestRefusal::TrackingCapReached { cap });
                panel.pending_missions = None;
                panel
                    .tracker
                    .mission_cap_reached(usize::try_from(cap).unwrap_or(usize::MAX));
                return;
            }
            if result.status == oteryn_client_runtime::CommandStatus::Rejected
                && result.payload.is_empty()
                && !panel.mission_removals.is_empty()
            {
                // Command 6318 shares the journal window. Keep the complete
                // replacement staged and retry after the acknowledged window.
                panel.pending_missions = None;
                return;
            }
            if let Err(refusal) = panel.state.record_result(result.status, &result.payload) {
                panel.state.refusal = Some(refusal);
            }
            if let Some(refusal) = panel.state.refusal {
                panel.pending_missions = None;
                // Only a plain rejection proves the candidate stale; replays and
                // malformed replies keep the ordinary retry.
                if refusal == QuestRefusal::Rejected {
                    panel.tracker.missions_rejected();
                } else {
                    panel.tracker.command_failed();
                }
            }
            return;
        }
        if let Some(oteryn_client_runtime::quest_log::QuestLogQuery::FirstUnfinishedMission {
            quest_index,
        }) = panel.pending_query
        {
            panel.pending_query = None;
            // The runtime admitted at most one pair of this quest in an accepted reply.
            match (
                result.status,
                oteryn_client_runtime::quest_log::decode_quest_mission_track(&result.payload),
            ) {
                (oteryn_client_runtime::CommandStatus::Accepted, Ok(pairs)) => panel
                    .tracker
                    .observe_candidate(quest_index, pairs.first().copied()),
                (oteryn_client_runtime::CommandStatus::Rejected, _)
                    if automatic && result.payload.is_empty() =>
                {
                    panel.tracker.defer_to_legacy_lookup(quest_index);
                }
                _ => panel.tracker.lookup_rejected(quest_index),
            }
            return;
        }
        if result.status != oteryn_client_runtime::CommandStatus::Accepted {
            mailbox.quest.tracker.command_failed();
        }
        if mailbox.quest.pending_query.take()
            == Some(oteryn_client_runtime::quest_log::QuestLogQuery::ListOnly)
        {
            if result.status == oteryn_client_runtime::CommandStatus::Accepted {
                match oteryn_client_runtime::quest_log::decode_quest_log(&result.payload) {
                    Ok(QuestLog {
                        map_marks: _,
                        view: Some(oteryn_client_runtime::quest_log::QuestLogView::List(list)),
                        tracked,
                    }) if tracked.is_empty() => {
                        let mut retired = false;
                        if automatic
                            && let Some(lookup) = mailbox.quest_legacy_lookup.as_mut()
                            && lookup.restore_refusals == 2
                            && let Some(QuestLogQuery::Quest { quest_index }) = lookup.restore
                        {
                            lookup.restore_refusals = 0;
                            if !list.iter().any(|entry| entry.quest_index == quest_index) {
                                lookup.restore = None;
                                retired = true;
                            }
                        }
                        let panel = &mut mailbox.quest;
                        #[cfg(any(bevy_shell, test, feature = "test-support"))]
                        let prior = before_list(panel);
                        panel.tracker.observe(&list);
                        if retired {
                            panel.state.log.view = Some(QuestLogView::List(list.clone()));
                            panel.tracker_selection = None;
                            panel.mission = None;
                        }
                        panel.state.list = list;
                        panel.tracker.confirm_state(&panel.state);
                        if !automatic {
                            panel.state.refusal = None;
                        }
                        #[cfg(any(bevy_shell, test, feature = "test-support"))]
                        if let Some(prior) = prior {
                            let changes = list_changes(panel, &prior);
                            mailbox.achievement_banners.extend(changes);
                        }
                    }
                    _ => {
                        mailbox.quest.state.refusal =
                            Some(oteryn_client_runtime::quest_log::QuestRefusal::Malformed)
                    }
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

#[cfg(any(bevy_shell, test, feature = "test-support"))]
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

#[cfg(any(bevy_shell, test, feature = "test-support"))]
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
                Some(false) | None if entry.completed => "Quest completed",
                None => "Quest started",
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
        let shown = panel.journal_line().map(|line| line.quest_index);
        #[cfg(any(bevy_shell, test, feature = "test-support"))]
        let prior = matches!(&delta, QuestUpdate::Delta(_))
            .then(|| before_list(panel))
            .flatten();
        let foreground = mailbox
            .quest_legacy_lookup
            .as_ref()
            .map(|_| (panel.state.log.view.clone(), panel.state.refusal));
        if let Err(refusal) = panel.state.apply_update(&delta) {
            panel.state.refusal = Some(refusal);
            continue;
        }
        if let QuestUpdate::Snapshot(_) = &delta {
            if mailbox.quest_legacy_lookup.take().is_some() {
                mailbox.quest_pending = false;
                panel.pending_query = None;
            }
        } else if let QuestUpdate::Delta(delta) = &delta
            && let Some(lookup) = mailbox.quest_legacy_lookup.as_mut()
        {
            let after_reply = lookup
                .reply_after
                .is_some_and(|seq| delta.server_sequence > seq)
                && panel.state.revision == Some(delta.new_revision);
            let view = &panel.state.log.view;
            let restored = after_reply
                && lookup.detail_complete
                && match (&lookup.restore, view) {
                    (Some(QuestLogQuery::List), Some(QuestLogView::List(_))) => true,
                    (
                        Some(QuestLogQuery::Quest { quest_index }),
                        Some(QuestLogView::Line(line)),
                    ) => *quest_index == line.quest_index,
                    _ => false,
                };
            if restored {
                mailbox.quest_legacy_lookup = None;
                mailbox.quest_pending = false;
                panel.pending_query = None;
            } else if let Some(QuestLogView::Line(line)) = view
                && line.quest_index == lookup.index
            {
                if (after_reply || lookup.detail_complete)
                    && panel.state.revision == Some(delta.new_revision)
                {
                    panel.tracker.observe_quest_detail(line);
                }
                if after_reply && !lookup.detail_complete {
                    lookup.detail_complete = true;
                    lookup.reply_after = None;
                    mailbox.quest_pending = false;
                    panel.pending_query = None;
                }
                if let Some((view, refusal)) = foreground {
                    panel.state.log.view = view;
                    panel.state.refusal = refusal;
                }
            }
        } else if let Some(QuestLogView::Line(line)) = &panel.state.log.view {
            panel.tracker.observe_quest_detail(line);
        }
        #[cfg(any(bevy_shell, test, feature = "test-support"))]
        if let Some(prior) = prior {
            mailbox
                .achievement_banners
                .extend(list_changes(panel, &prior));
        }
        if matches!(&delta, QuestUpdate::Snapshot(_)) {
            panel.tracker.reconcile();
            panel.pending_missions = None;
            panel.mission_removals.clear();
        }
        if panel
            .pending_missions
            .as_ref()
            .is_some_and(|expected| panel.confirmed_missions().eq(expected.iter().copied()))
        {
            panel.pending_missions = None;
            panel.mission_removals.clear();
        } else if !panel.mission_removals.is_empty() {
            let confirmed = panel
                .confirmed_missions()
                .collect::<std::collections::BTreeSet<_>>();
            panel
                .mission_removals
                .retain(|pair| confirmed.contains(pair));
        }
        if matches!(
            &panel.state.log.view,
            Some(oteryn_client_runtime::quest_log::QuestLogView::List(_))
        ) {
            panel.tracker.observe(&panel.state.list);
        }
        panel.tracker.confirm_state(&panel.state);
        if panel.tracker_selection.is_some() && panel.tracker_line().is_none() {
            panel.tracker_selection = None;
        }
        let line = panel.journal_line();
        // Mission numbers repeat in each quest: another quest starts at its first mission.
        let moved = shown.is_some() && line.is_some_and(|line| Some(line.quest_index) != shown);
        let missions = line.map_or(&[][..], |line| line.missions.as_slice());
        if moved
            || !missions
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
    match snapshot.value.domain_id {
        16 => pushed.quests.push(QuestUpdate::Snapshot(snapshot.value)),
        18 => {
            pushed.world_clock =
                crate::play::feature_0019_world_light::protocol::decoded(&snapshot.value.payload);
        }
        22 => {
            pushed.world_weather =
                crate::play::feature_0026_world_weather::protocol::decoded(&snapshot.value.payload);
        }
        _ => {}
    }
}
