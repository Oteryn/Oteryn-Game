//! Prepare and transmit the join snapshot, then initialize the live connection state.

use super::*;

pub(super) fn record_unplayable(admitted: AdmittedSession) {
    let entry_refusal = if admitted.first_entry == FirstEntryOutcome::RefusedUnavailable {
        join_recovery::take_entry_refusal()
    } else {
        None
    };
    crate::gameplay_transport::record_join_progress_with_cause(
        "held_unplayable",
        admitted.first_entry,
        entry_refusal,
    );
}

struct LiveSetup {
    party_icon_updates: Option<tokio::sync::watch::Receiver<()>>,
    integrity: integrity::Integrity,
    initial: snapshot::InitialSnapshot,
    items: snapshot::ItemSnapshot,
    sessions: snapshot::SessionSnapshot,
    world: snapshot::WorldSnapshot,
    ordinary_activity_session: Option<GameSessionId>,
}

/// Why the join did not complete before its snapshot reached the transport.
enum JoinFailure {
    Unprepared(ServeEnd, &'static str),
    Transport,
}

impl JoinFailure {
    fn preparation_phase(phase: &'static str) -> impl FnOnce(ServeEnd) -> Self {
        move |end| {
            let end = failed(&format!("event=join_prepare_failed phase={phase}"), end);
            Self::Unprepared(end, phase)
        }
    }
}

/// A join that could not be prepared reports `SESSION_JOIN_UNAVAILABLE` before the same end;
/// a failed snapshot write has no transport left to report on, and a session that already
/// joined ends as before (FND-02 §13.3: unresolved pending work only disconnects).
// The live loop must not retain scratch space for constructing the join coroutine.
#[inline(never)]
pub(super) fn start<'a, S, A>(
    stream: &'a mut S,
    admitted: &'a mut AdmittedSession,
    authority: &'a A,
    policy: LivenessPolicy,
    actor: ExactActorRef,
    baseline: WorldSpatialObservation,
    integrity: integrity::Integrity,
) -> std::pin::Pin<Box<impl Future<Output = Result<ServeState, ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(prepare(
        stream, admitted, authority, policy, actor, baseline, integrity,
    ))
}

pub(super) async fn prepare<S, A>(
    stream: &mut S,
    admitted: &mut AdmittedSession,
    authority: &A,
    policy: LivenessPolicy,
    actor: ExactActorRef,
    baseline: WorldSpatialObservation,
    integrity: integrity::Integrity,
) -> Result<ServeState, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let generation = admitted.continuity.connection_generation;
    let revision = admitted.continuity.spatial_revision;
    let deadline = crate::durability::holder_deadline();
    let mut staged = *admitted;
    let mut snapshot_started = false;
    let setup = join(
        stream,
        &mut staged,
        authority,
        actor,
        baseline,
        integrity,
        &mut snapshot_started,
        policy,
    );
    let result = match deadline {
        Some(deadline) => crate::durability::with_holder_deadline(deadline, setup).await,
        None => setup.await,
    };
    match result {
        Ok(setup) => {
            *admitted = staged;
            if setup.sessions.npc_active {
                recovered_npc_reply(stream, authority, admitted, deadline, policy).await?;
            }
            live(
                authority, admitted, policy, actor, generation, revision, setup,
            )
            .await
        }
        Err(JoinFailure::Unprepared(end, cause)) => {
            if !snapshot_started && !fresh_acceptance_pending() {
                operator_event(&format!(
                    "event=join_preparation_refused reason_code={} cause={cause}",
                    FoundationProtocolError::SessionJoinUnavailable.code(),
                ));
                send_join_unavailable(stream, generation, deadline).await;
            }
            Err(end)
        }
        Err(JoinFailure::Transport) => Err(ServeEnd::Disconnected),
    }
}

// The liveness policy bounds each join-path peer write (decision A); the other
// arguments are the join state this stage already carried.
#[allow(clippy::too_many_arguments)]
async fn join<S, A>(
    stream: &mut S,
    admitted: &mut AdmittedSession,
    authority: &A,
    actor: ExactActorRef,
    baseline: WorldSpatialObservation,
    integrity: integrity::Integrity,
    snapshot_started: &mut bool,
    policy: LivenessPolicy,
) -> Result<LiveSetup, JoinFailure>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let generation = admitted.continuity.connection_generation;
    let revision = admitted.continuity.spatial_revision;
    let party_icon_updates = if admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::party_skull::CAPABILITY_PARTY_SKULL_V1)
    {
        authority.party_icon_updates(*admitted)
    } else {
        None
    };
    // VIS-3: domain 1 goes first; with capability 6 it is composed after the item view below, so
    // that its objects carry their item handles under capability 4.
    let mut payloads = Vec::new();
    let cast_chat_active = admitted.continuity.selected_capabilities.contains(291)
        && admitted.continuity.selected_capabilities.contains(290);
    if cast_chat_active {
        payloads.push(
            crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
                domain_id: 103,
                revision: 1,
                snapshot_type: 1,
                payload: oteryn_protocol_oteryn::cast::Message::CasterChatEmpty
                    .encode()
                    .map_err(|_| JoinFailure::Unprepared(ServeEnd::Disconnected, "cast_chat"))?,
            },
        );
    }
    record_join_progress("activity_scope", admitted.first_entry);
    let activity_scope = authority
        .activity_scope_snapshot(*admitted)
        .await
        .map_err(|_| ServeEnd::Disconnected)
        .map_err(JoinFailure::preparation_phase("activity_scope"))?;
    let ordinary_activity_session = matches!(activity_scope, ActivityScopeProjection::Ordinary)
        .then_some(admitted.game_session_id);
    if let Some(payload) = activity_scope.into_payload() {
        // Initial/recovery projection is in the already admitted destination
        // stream. Its receipt binding precedes spatial and item state atomically.
        payloads.push(
            crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
                domain_id: oteryn_protocol_oteryn::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE,
                revision: admitted.continuity.connection_generation,
                snapshot_type: 1,
                payload,
            },
        );
    }
    record_join_progress("initial", admitted.first_entry);
    let mut initial = snapshot::initial(authority, actor, admitted, &mut payloads)
        .await
        .map_err(JoinFailure::preparation_phase("initial"))?;
    record_join_progress("items", admitted.first_entry);
    let mut items = snapshot::items(
        authority,
        actor,
        admitted,
        &mut payloads,
        baseline,
        revision,
    )
    .await
    .map_err(JoinFailure::preparation_phase("items"))?;
    if let Some((notice_revision, payload)) = initial.notices.take() {
        payloads.push(
            crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
                domain_id: STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
                revision: notice_revision,
                snapshot_type: SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1,
                payload,
            },
        );
    }
    record_join_progress("sessions", admitted.first_entry);
    let sessions = snapshot::sessions(
        authority,
        actor,
        admitted,
        &mut payloads,
        &mut items.item_view,
    )
    .await
    .map_err(JoinFailure::preparation_phase("sessions"))?;
    record_join_progress("world", admitted.first_entry);
    let world = snapshot::world(
        authority,
        actor,
        admitted,
        &mut payloads,
        &mut items.item_view,
        items.selected_capabilities,
        baseline,
    )
    .await
    .map_err(JoinFailure::preparation_phase("world"))?;
    if admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::player_trade::CAPABILITY_PLAYER_TRADE_V1)
    {
        record_join_progress("trade_open", admitted.first_entry);
        retry_projection(async || authority.player_trade_open(*admitted).await)
            .await
            .ok_or(ServeEnd::Disconnected)
            .map_err(JoinFailure::preparation_phase("trade_open"))?;
        record_join_progress("trade_observation", admitted.first_entry);
        let (revision, state, _) =
            retry_projection(async || authority.snapshot_player_trade(*admitted).await)
                .await
                .ok_or(ServeEnd::Disconnected)
                .map_err(JoinFailure::preparation_phase("trade_observation"))?;
        payloads.push(
            crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
                domain_id: oteryn_protocol_oteryn::player_trade::STATE_DOMAIN_PLAYER_TRADE,
                revision,
                snapshot_type: 1,
                payload: oteryn_protocol_oteryn::player_trade::encode_state_negotiated(
                    &state,
                    admitted.continuity.selected_capabilities.contains(
                        oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1,
                    ),
                    admitted.continuity.selected_capabilities.contains(
                        oteryn_protocol_oteryn::player_trade::CAPABILITY_PLAYER_TRADE_ARTWORK_V1,
                    ),
                )
                .map_err(|_| JoinFailure::Unprepared(ServeEnd::Disconnected, "trade_encode"))?,
            },
        );
    }
    if let Some(message) = zones_nologout_transport::snapshot(authority, admitted) {
        payloads.push(
            message
                .map_err(|()| JoinFailure::Unprepared(ServeEnd::Disconnected, "zones_nologout"))?,
        );
    }
    native_cues::snapshot_observations(authority, actor, admitted, &mut payloads)
        .await
        .map_err(|end| JoinFailure::Unprepared(end, "native_cues"))?;
    cooldowns::snapshot(
        authority,
        admitted,
        initial.cooldowns.as_mut(),
        &mut payloads,
    )
    .await
    .map_err(|end| JoinFailure::Unprepared(end, "cooldowns"))?;
    crate::gameplay_transport::quick_loot::append_filter_snapshot(
        authority,
        *admitted,
        &mut payloads,
    )
    .await
    .map_err(|()| JoinFailure::Unprepared(ServeEnd::Disconnected, "quick_loot_filters"))?;
    let mut domains = payloads
        .iter()
        .map(|domain| DomainSnapshot {
            domain_id: domain.domain_id,
            revision: domain.revision,
            snapshot_type: domain.snapshot_type,
            payload: &domain.payload,
        })
        .collect();
    items.appearances.domain(&mut domains);
    domains.extend(server_save_countdown_transport::snapshot(admitted));
    domains.extend(tutorial_notices_transport::snapshot(admitted));
    record_join_progress("snapshot_encode", admitted.first_entry);
    operator_event(&format!(
        "event=join_snapshot_summary domains={} map_selected={} map_present={} spatial_floor={}",
        domains.len(),
        items
            .selected_capabilities
            .domain_selected(STATE_DOMAIN_WORLD_MAP_VIEW),
        domains
            .iter()
            .any(|domain| domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW),
        baseline.actor_position.floor,
    ));
    let snapshot = encode_snapshot(generation, 1, admitted.continuity.server_sequence, &domains);
    let Ok(snapshot) = snapshot else {
        return Err(JoinFailure::Unprepared(
            ServeEnd::Disconnected,
            "snapshot_encode",
        ));
    };
    let superseded = || JoinFailure::Unprepared(ServeEnd::Disconnected, "transport_generation");
    let fence = authority
        .join_snapshot_fence(actor, *admitted)
        .await
        .ok_or_else(superseded)?;
    record_join_progress("snapshot_write", admitted.first_entry);
    write_join_snapshot(stream, fence, &snapshot, snapshot_started, policy)
        .await
        .ok_or_else(superseded)?
        .map_err(|error| {
            operator_event(&format!(
                "event=join_prepare_failed phase=snapshot_write error={:?} command_id={}",
                error.kind(),
                admitted.continuity.next_command_id,
            ));
            JoinFailure::Transport
        })?;
    record_join_progress("snapshot_flushed", admitted.first_entry);
    zones_nologout_transport::delivered(admitted);
    if let Some(trade) = payloads
        .iter()
        .find(|p| p.domain_id == oteryn_protocol_oteryn::player_trade::STATE_DOMAIN_PLAYER_TRADE)
    {
        admitted.continuity.player_trade_revision = trade.revision;
        authority
            .snapshot_player_trade_delivered(*admitted, trade.revision)
            .await;
    }
    // r4122508665: only a fully, successfully transmitted snapshot (every frame, including
    // `SnapshotCommit`, above) may update continuity. The overlay is Channel-global (unlike
    // `spatial_revision`, this actor's own counter), so the reconnect fence (`resume.rs`,
    // r4122215795) must record what was actually confirmed delivered, never a value written
    // before transmission could still fail partway through.
    admitted.continuity.overlay_revision = initial.overlay_revision;
    if let Some((vitals_revision, _)) = &initial.vitals {
        admitted.continuity.vitals_revision = *vitals_revision;
    }
    if let Some((revision, state)) = &sessions.combat_sent {
        admitted.continuity.combat.snapshot_sent(*revision, *state);
    }
    Ok(LiveSetup {
        party_icon_updates,
        integrity,
        initial,
        items,
        sessions,
        world,
        ordinary_activity_session,
    })
}

/// A reconnect closes focus in the snapshot. Deliver the committed command's
/// dialogue as a following delta, retaining it if the write is interrupted.
pub(super) async fn recovered_npc_reply<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    admitted: &mut AdmittedSession,
    deadline: Option<tokio::time::Instant>,
    policy: LivenessPolicy,
) -> Result<(), ServeEnd> {
    while let Some((command, reply)) = authority.recovered_npc_reply(admitted.game_session_id) {
        let (sequence, frame, revision) = npc_conversation_delta(
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            admitted.continuity.npc.conversation_revision,
            &reply,
        )
        .ok_or(ServeEnd::Disconnected)?;
        join_stage(
            deadline,
            super::join_leaf_wait(
                policy.interval.saturating_mul(policy.missed_limit),
                write_frame(stream, &frame),
            ),
        )
        .await
        .flatten()
        .ok_or_else(|| {
            crate::gameplay_transport::tcp_tls::record_write_timeout();
            ServeEnd::Disconnected
        })?
        .map_err(|_| ServeEnd::Disconnected)?;
        admitted.continuity.server_sequence = sequence;
        admitted.continuity.npc.conversation_revision = revision;
        authority.npc_reply_sent(admitted.game_session_id, command, sequence);
    }
    Ok(())
}

/// Read a required projection again before any of it is published. Trade opening
/// is also replay-safe for the same connection generation. The recovery window
/// bounds only further attempts: a slow read in progress keeps the join's own deadline.
pub(super) async fn retry_projection<T>(mut observe: impl AsyncFnMut() -> Option<T>) -> Option<T> {
    let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    let mut value = observe().await;
    for _ in 0..2 {
        if value.is_some()
            || tokio::time::Instant::now() + crate::gameplay_transport::RECONCILE_BACKOFF
                >= deadline
        {
            break;
        }
        tokio::time::sleep(crate::gameplay_transport::RECONCILE_BACKOFF).await;
        value = observe().await;
    }
    value
}

pub(super) fn unavailable(phase: &'static str, admitted: &AdmittedSession) -> ServeEnd {
    let error = FoundationProtocolError::SessionJoinUnavailable;
    operator_event(&format!(
        "event=join_prepare_failed phase={phase} error=ProjectionUnavailable command_id={} code={}",
        admitted.continuity.next_command_id,
        error.code(),
    ));
    // The join path sends SESSION_JOIN_UNAVAILABLE itself; the serve end stays a disconnect.
    ServeEnd::Disconnected
}

/// Logs the failed join phase with the code the client is sent.
pub(super) fn failed(event: &str, end: ServeEnd) -> ServeEnd {
    crate::gameplay_transport::operator_event(&format!(
        "{event} code={}",
        FoundationProtocolError::SessionJoinUnavailable.code()
    ));
    end
}

async fn live<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    policy: LivenessPolicy,
    actor: ExactActorRef,
    generation: u64,
    revision: u64,
    setup: LiveSetup,
) -> Result<ServeState, ServeEnd> {
    let LiveSetup {
        party_icon_updates,
        integrity,
        initial,
        items,
        sessions,
        world,
        ordinary_activity_session,
    } = setup;
    let snapshot::InitialSnapshot {
        tracker_revision,
        cooldowns,
        spell_catalog,
        overlay_served,
        notices_selected,
        achievement_notices,
        vitals,
        ..
    } = initial;
    let has_vitals = vitals.is_some();
    let vitals_max = vitals
        .as_ref()
        .map(|(_, value)| (value.max_health, value.max_mana));
    let snapshot::ItemSnapshot {
        party_view,
        item_view,
        visibility,
        appearances,
        selected_capabilities,
    } = items;
    let snapshot::SessionSnapshot {
        container_views,
        quest_log,
        chat_active,
        npc_active,
        combat_sent,
    } = sessions;
    let cast_chat_active =
        selected_capabilities.contains(291) && selected_capabilities.contains(290);
    let combat_active = combat_sent.is_some();
    let snapshot::WorldSnapshot {
        world_map,
        world_clock,
        world_clock_pacer,
        weather_sent,
    } = world;
    let sequence = admitted.continuity.server_sequence;
    // Exemption facts are advisory for idle removal, not a join requirement. An
    // unavailable observation preserves continuity until the next successful pass.
    if let Some((training, _)) = observed(
        "idle_exemptions",
        authority.gameplay_idle_exemptions(*admitted),
    )
    .await
    {
        admitted
            .continuity
            .gameplay_idle
            .training(authority.gameplay_idle_now(), training);
    }
    authority.observe_gameplay_idle(*admitted);
    use crate::gameplay_transport::session_ingress::SessionCommandStream;
    let commands = SessionCommandStream::open(authority.session_commands(), admitted);
    let Some(commands) = commands else {
        return Err(ServeEnd::Disconnected);
    };
    let frames = FrameReader::default();
    let liveness = Liveness::new(policy);
    let mut cadence = tokio::time::interval_at(
        tokio::time::Instant::now() + policy.interval,
        policy.interval,
    );
    cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // SPELL-D8 §8.2: only an actor with `ACTOR_VITALS` has a Serene evaluation to run.
    let serene = (has_vitals || spell_catalog.is_some() || selected_capabilities.contains(290))
        .then(|| {
            let mut serene = tokio::time::interval_at(
                tokio::time::Instant::now() + SERENE_EVALUATION,
                SERENE_EVALUATION,
            );
            serene.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            serene
        });
    // QUEST-LOG-WIRE-1: only a session with domain 16 looks for a changed quest copy.
    let quest_log_refresh = quest_log.is_some().then(|| {
        let mut refresh = tokio::time::interval_at(
            tokio::time::Instant::now() + QUEST_LOG_REFRESH,
            QUEST_LOG_REFRESH,
        );
        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        refresh
    });
    // CHAT-WIRE-1: only a session with domain 12 drains its queued lines.
    let chat_refresh = (chat_active || cast_chat_active).then(|| {
        let mut refresh =
            tokio::time::interval_at(tokio::time::Instant::now() + CHAT_REFRESH, CHAT_REFRESH);
        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        refresh
    });
    let party_notice_refresh = selected_capabilities
        .contains(oteryn_protocol_oteryn::party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1)
        .then(|| {
            let mut refresh = tokio::time::interval_at(
                tokio::time::Instant::now() + party_membership::REFRESH,
                party_membership::REFRESH,
            );
            refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            refresh
        });
    // NPC-CMD-1a: a session with domain 7 follows its conversation (chat greeting, walking away).
    let npc_refresh = npc_active.then(|| {
        let mut refresh =
            tokio::time::interval_at(tokio::time::Instant::now() + CHAT_REFRESH, CHAT_REFRESH);
        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        refresh
    });
    // The NPC domain 7 shows as the conversation partner; a fresh snapshot shows none.
    let npc_shown: Option<WireEntityRef> = None;
    // ATTACK-1b: only a session with domain 10 drives swings and follows its combat state.
    let combat_refresh = combat_active.then(|| {
        let mut refresh =
            tokio::time::interval_at(tokio::time::Instant::now() + COMBAT_REFRESH, COMBAT_REFRESH);
        refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        refresh
    });
    // Follow changes made outside this connection to its entity or item views.
    let tracker_active = selected_capabilities.domain_selected(
        oteryn_protocol_oteryn::cyclopedia_tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER,
    );
    let visibility_refresh =
        (visibility.is_some() || item_view.is_some() || tracker_active).then(|| {
            let mut refresh = tokio::time::interval_at(
                tokio::time::Instant::now() + VISIBILITY_REFRESH,
                VISIBILITY_REFRESH,
            );
            refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            refresh
        });
    // SPEED-1 (CONDITIONS-0 §4.3): the actor's pacing clock, this connection's one-step buffer
    // and the frames read while a step waits in it. Those frames run, in order, only after the
    // buffered step's result, because results commit in CommandId order (FND-02 §13); a step
    // among them arrived while the buffer was full and is refused. The buffer ends with the
    // connection, so a resumed connection starts with an empty one; the clock is the actor's
    // (CHASE-1, RANGED-0 §8): it starts from the actor's deadline and records to it, so a
    // replaced or resumed connection never steps sooner.
    let pacer =
        StepPacer::resumed(observed("step_deadline", authority.actor_step_deadline(actor)).await);
    // CHASE-1: this connection's claims on the actor's pacing clock live while it does.
    let step_holder = std::sync::Arc::new(());
    // STEP-PACE-WIRE-1: fixed for the connection; off, every step result keeps its former bytes.
    let step_wait_receipts = authority.step_wait_receipts()
        || admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1);
    let buffered: Option<BufferedStep> = None;
    // Each held frame carries whether it arrived behind a buffered step (SPEED-1) rather than
    // behind a running logout (LOGOUT-RL-01).
    let held: std::collections::VecDeque<(Vec<u8>, bool, tokio::time::Instant)> =
        std::collections::VecDeque::new();
    // CHASE-1 (RANGED-0 §8): when the next chase step is checked, on the same pacing clock as a
    // client step; at most one is pending. Armed by a combat tick that holds a chasing target
    // and by a chase step that moved.
    let chase_due: Option<tokio::time::Instant> = None;
    // CHASE-1: a ready client frame was already read ahead of the due chase step; the next poll
    // runs that step first, so non-step traffic never postpones it indefinitely.
    let chase_yielded = false;
    record_join_progress("live_sounds", admitted.first_entry);
    let sound_cursor = if selected_capabilities
        .contains(oteryn_protocol_oteryn::presentation::CAPABILITY_ITEM_EFFECTS_V1)
        || selected_capabilities
            .contains(oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1)
        || selected_capabilities
            .contains(oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1)
    {
        observed(
            "sounds",
            authority.observe_sounds(actor, admitted.game_session_id, u64::MAX),
        )
        .await
        .map_or(0, |(cursor, _)| cursor)
    } else {
        0
    };
    record_join_progress("live_movement_effects", admitted.first_entry);
    let movement_effect_revision = authority
        .observe_current_actor_movement_effects(actor, admitted.game_session_id, 0)
        .await
        .last()
        .map(|effect| effect.0)
        .unwrap_or(0);
    record_join_progress("live_ready", admitted.first_entry);
    Ok(ServeState {
        command_failure: None,
        team_finder_lapse_retired: false,
        cooldowns,
        input_after_refresh: false,
        next_periodic_refresh: 0,
        activity_ack: None,
        ordinary_activity_session,
        cast_chat_revision: u64::from(cast_chat_active),
        require_session_binding: false,
        spell_catalog,
        integrity,
        stash_rows: None,
        managed_container_move_pending: None,
        stash_container_pending: None,
        stash_revision: 0,
        target_walk: None,
        target_move_window: crate::gameplay_transport::attack::IntentWindow::EMPTY,
        push_window: crate::gameplay_transport::attack::IntentWindow::EMPTY,
        push_due: None,
        admitted: *admitted,
        generation,
        actor,
        revision,
        sequence,
        ambient_revision: 0,
        item_effects_revision: 0,
        sound_cursor,
        movement_effect_revision,
        movement_speech_revision: authority
            .observe_movement_speech(0)
            .last()
            .map_or(0, |entry| entry.0),
        creature_visual_revision: authority
            .observe_creature_visuals(0)
            .last()
            .map_or(0, |entry| entry.0),
        native_cue_actor: actor,
        selected_capabilities,
        overlay_served,
        notices_selected,
        achievement_notices,
        party_view,
        party_icons: Vec::new(),
        party_icon_updates,
        party_icons_retry_at: None,
        guild_emblems: Vec::new(),
        inventory_capacity: None,
        inventory_capacity_refresh_at: None,
        inventory_capacity_vitals_max: vitals_max,
        team_finder_view: Default::default(),
        market_revision: 1,
        cyclopedia_tracker_revision: tracker_revision,
        pending_cyclopedia_trackers: [None, None],
        item_view,
        visibility,
        appearances,
        container_views,
        quest_log,
        world_map,
        map_resync_pending: false,
        world_clock,
        world_clock_pacer,
        weather_sent,
        commands,
        frames,
        liveness,
        cadence,
        serene,
        quest_log_refresh,
        chat_refresh,
        npc_refresh,
        party_notice_refresh,
        npc_shown,
        combat_refresh,
        combat_unlock_due: None,
        visibility_refresh,
        pacer,
        step_holder,
        step_wait_receipts,
        buffered,
        held,
        chase_due,
        chase_yielded,
        policy,
    })
}
