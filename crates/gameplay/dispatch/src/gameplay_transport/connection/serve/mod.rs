//! Ordered private phases of an admitted actor connection.
mod vip_presence;

use super::*;
use crate::gameplay_transport::{ReceiptOutcome, operator_event, record_join_progress};

mod achievement_notices;
mod activity_transfer;
mod analyser;
mod autowalk;
#[cfg(test)]
pub(in crate::gameplay_transport) use autowalk::PAUSE_ITEM_WALK_AFTER_STEP;
mod command;
#[cfg(test)]
pub(in crate::gameplay_transport) use command::PARK_HOUSE_MOVE_GUARD;
mod creature_push;
mod cyclopedia_tracker;
mod forge;
mod guild_emblem;
mod hotkey_equip;
mod house_hireling;
mod house_login;
mod house_transfer;
mod idle;
mod inbound;
pub(in crate::gameplay_transport::connection) mod integrity;
mod inventory_capacity;
#[cfg(test)]
mod inventory_capacity_tests;
#[cfg(test)]
pub(in crate::gameplay_transport) mod melee_tick_test;
#[cfg(test)]
pub(in crate::gameplay_transport) use inventory_capacity_tests::regression_grizzly_step_capacity;
mod party_membership;
mod party_skull;
mod player_trade;
mod poll;
mod pvp_expert;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod recovered_npc_reply_tests;
mod refresh;
mod setup;
mod sidecar;
mod snapshot;
mod spell_catalog;
mod spell_repair;
pub(in crate::gameplay_transport) mod stash_recovery;
#[cfg(feature = "qualification-clock")]
pub(in crate::gameplay_transport) mod step_clock_trace;
mod target_move;
mod wake_exit;
#[cfg(test)]
mod wake_exit_matrix;
use command::CommandOutcome;
pub(super) use command::busy_attempt;
pub(crate) use wake_exit::{discarded_guard_refusal, reject_parked_command};
mod cooldowns;
mod effects;
mod native_cues;
pub(crate) mod outbound;
use outbound::{deliver_frame, delivered, write_frame};
mod result;
mod route;
#[cfg(test)]
pub(super) use route::REGISTERED_ROUTES;
mod use_effects;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(in crate::gameplay_transport) fn run_connection_test<F>(
    make: impl FnOnce() -> F + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>>
where
    F: Future<Output = Result<(), Box<dyn std::error::Error>>>,
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(make())
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "connection test thread panicked")?
        .map_err(Into::into)
}

/// State established on the first admission of one network frame.
#[derive(Clone, Copy)]
pub(super) struct FrameAdmission {
    activity_at: tokio::time::Instant,
    receipt_deadline: tokio::time::Instant,
    execution_deadline: Option<tokio::time::Instant>,
    // Set on the first issued park and retained across receipt-only turns.
    issued_recovery_deadline: Option<tokio::time::Instant>,
    limited: bool,
    activity_recorded: bool,
    receipt_pending: bool,
    holder_turned: bool,
}

impl FrameAdmission {
    fn new(
        activity_at: tokio::time::Instant,
        receipt_deadline: tokio::time::Instant,
        limited: bool,
    ) -> Self {
        Self {
            activity_at,
            receipt_deadline,
            execution_deadline: None,
            issued_recovery_deadline: None,
            limited,
            activity_recorded: false,
            receipt_pending: false,
            holder_turned: false,
        }
    }

    fn parked_receipt_deadline(&self) -> Option<tokio::time::Instant> {
        self.issued_recovery_deadline
            .or(self.receipt_pending.then_some(self.receipt_deadline))
    }

    fn recovery_turn(&self, wake: Option<ParkWake>) -> Option<tokio::time::Instant> {
        self.issued_recovery_deadline.filter(|deadline| {
            wake == Some(ParkWake::Turn) && tokio::time::Instant::now() < *deadline
        })
    }

    fn record_activity(&mut self, continuity: &mut SessionContinuity) {
        if !self.activity_recorded
            && continuity
                .gameplay_idle
                .last_activity()
                .is_none_or(|last| last <= self.activity_at)
        {
            continuity.gameplay_idle.activity(self.activity_at);
        }
        self.activity_recorded = true;
    }
}

impl BufferedStep {
    async fn wait(&self, root: Option<&crate::durability::DurabilityRoot>) -> ParkWake {
        if self.paced && !self.admission.holder_turned {
            tokio::time::sleep_until(self.due).await;
            ParkWake::Paced
        } else if let Some(deadline) = self.admission.parked_receipt_deadline() {
            // Receipt-only work can use the full window.
            wait_parked_until(root, self.holder_waiter.as_ref(), self.due, deadline).await
        } else {
            wait_parked(root, self.holder_waiter.as_ref(), self.due, self.deadline).await
        }
    }
}

/// Routes a storage refusal through the ordinary sequenced USE result.
pub(crate) fn reject_unavailable_use() -> UseOutcome {
    UseOutcome::rejected()
}

/// Observe a slow owner without cancelling, retrying or extending its work. One pending
/// event is emitted even if it never returns; normal fast calls remain silent.
async fn observed<T>(phase: &'static str, work: impl std::future::Future<Output = T>) -> T {
    let started = tokio::time::Instant::now();
    let mut work = std::pin::pin!(work);
    let mut warning = std::pin::pin!(tokio::time::sleep(std::time::Duration::from_secs(1)));
    let mut reported = false;
    let result = std::future::poll_fn(|cx| {
        if let std::task::Poll::Ready(result) = work.as_mut().poll(cx) {
            return std::task::Poll::Ready(result);
        }
        if !reported && warning.as_mut().poll(cx).is_ready() {
            operator_event(&format!(
                "event=connection_phase_wait phase={phase} state=pending elapsed_ms={}",
                started.elapsed().as_millis(),
            ));
            reported = true;
        }
        std::task::Poll::Pending
    })
    .await;
    if reported {
        operator_event(&format!(
            "event=connection_phase_wait phase={phase} state=completed elapsed_ms={}",
            started.elapsed().as_millis(),
        ));
    }
    result
}

impl ServeState {
    fn death_occurrence_selected(&self) -> bool {
        self.selected_capabilities
            .contains(oteryn_protocol_oteryn::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1)
    }
}

// Fields drop in the reverse order of the original connection locals. In particular,
// release the pacing claim before dropping the session command stream (which locks ingress).
struct ServeState {
    command_failure: Option<CommandFailure>,
    team_finder_lapse_retired: bool,
    cooldowns: Option<cooldowns::CooldownFeed>,
    cast_chat_revision: u64,
    spell_catalog: Option<spell_catalog::SessionCatalog>,
    integrity: integrity::Integrity,
    target_walk: Option<target_move::PendingWalk>,
    target_move_window: crate::gameplay_transport::attack::IntentWindow,
    push_window: crate::gameplay_transport::attack::IntentWindow,
    push_due: Option<tokio::time::Instant>,
    chase_yielded: bool,
    input_after_refresh: bool,
    next_periodic_refresh: u8,
    chase_due: Option<tokio::time::Instant>,
    held: std::collections::VecDeque<(Vec<u8>, bool, tokio::time::Instant)>,
    buffered: Option<BufferedStep>,
    step_wait_receipts: bool,
    step_holder: std::sync::Arc<()>,
    pacer: StepPacer,
    visibility_refresh: Option<tokio::time::Interval>,
    combat_refresh: Option<tokio::time::Interval>,
    combat_unlock_due: Option<tokio::time::Instant>,
    npc_shown: Option<WireEntityRef>,
    npc_refresh: Option<tokio::time::Interval>,
    party_notice_refresh: Option<tokio::time::Interval>,
    chat_refresh: Option<tokio::time::Interval>,
    quest_log_refresh: Option<tokio::time::Interval>,
    serene: Option<tokio::time::Interval>,
    cadence: tokio::time::Interval,
    liveness: Liveness,
    frames: FrameReader,
    ordinary_activity_session: Option<GameSessionId>,
    activity_ack: Option<oteryn_protocol_oteryn::activity_scope::ActivityScopeAck>,
    commands: crate::gameplay_transport::session_ingress::SessionCommandStream,
    sequence: u64,
    movement_effect_revision: u64,
    movement_speech_revision: u64,
    creature_visual_revision: u64,
    native_cue_actor: ExactActorRef,
    sound_cursor: u64,
    ambient_revision: u64,
    item_effects_revision: u64,
    weather_sent: Option<WorldWeather>,
    world_clock_pacer: WorldClockDeltaPacer,
    world_clock: WorldClockSource,
    world_map: Option<SessionMapView>,
    map_resync_pending: bool,
    quest_log: Option<QuestLogState>,
    container_views: Option<ContainerViewState>,
    visibility: Option<SessionVisibility>,
    own_spatial: WorldSpatialObservation,
    appearances: SessionAppearance,
    selected_capabilities: SelectedCapabilities,
    item_view: Option<SessionItemView>,
    stash_rows: Option<Vec<[u8; 16]>>,
    managed_container_move_pending: Option<routing::managed_container_move::Pending>,
    stash_container_pending: Option<routing::stash_container::Pending>,
    stash_revision: u64,
    party_icons: Vec<oteryn_protocol_oteryn::party_skull::PartyIcon>,
    party_icon_updates: Option<tokio::sync::watch::Receiver<()>>,
    party_icons_retry_at: Option<tokio::time::Instant>,
    /// GUILD-EMBLEM-1: the emblems last sent on this connection under capability 509.
    guild_emblems: Vec<oteryn_protocol_oteryn::guild_emblem::GuildEmblem>,
    /// INVCAP-1: the capacity last sent on this connection under capability 508.
    inventory_capacity: Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>,
    inventory_capacity_refresh_at: Option<tokio::time::Instant>,
    /// INVCAP-1: the maximum health and mana last observed; a change rereads the capacity.
    inventory_capacity_vitals_max: Option<(u32, u32)>,
    party_view: crate::gameplay_transport::party_command::SessionPartyView,
    team_finder_view: crate::gameplay_transport::team_finder_members::SessionTeamFinderView,
    market_revision: u64,
    /// P22d: the domain 98 revision this connection has seen; 1 after the join snapshot.
    cyclopedia_tracker_revision: u64,
    pending_cyclopedia_trackers:
        [Option<oteryn_protocol_oteryn::cyclopedia_tracker::TrackerSnapshot>; 2],
    notices_selected: bool,
    achievement_notices: Option<achievement_notices::SeenAchievements>,
    overlay_served: bool,
    revision: u64,
    actor: ExactActorRef,
    generation: u64,
    require_session_binding: bool,
    admitted: AdmittedSession,
    policy: LivenessPolicy,
}

/// L2: the sole owner of a socket's session-binding requirement. Once a
/// same-socket replacement commits (an activity switch, a Channel -> House
/// transfer or a House -> Channel return), every later destination on that
/// socket requires the explicit GameSession binding, because the destination
/// restarts generation1/command1 and an unbound source frame would otherwise
/// count against it. A new socket starts under the fresh/cold policy.
struct SocketBinding {
    origin: GameSessionId,
    required: bool,
}

impl SocketBinding {
    fn new(admitted: AdmittedSession) -> Self {
        Self {
            origin: admitted.game_session_id,
            required: false,
        }
    }

    /// A committed replacement, even one that keeps the session id.
    fn replaced(&mut self) {
        self.required = true;
    }

    /// The requirement for the destination about to build its ingress.
    fn observe(&mut self, admitted: AdmittedSession) -> bool {
        if admitted.game_session_id != self.origin {
            self.required = true;
        }
        self.required
    }
}

/// A wire command belongs to one GameSession, even when a successor restarts
/// generation1/command1 on the same socket. Never acknowledge stale-session
/// bytes against the successor's fresh counter or charge its ingress window.
/// Lookahead also uses this validator, so terminal callers record any loss.
fn command_session_matches(
    frame: &[u8],
    admitted: AdmittedSession,
    required: bool,
) -> Result<bool, FoundationProtocolError> {
    let envelope = decode_wire_envelope(frame)?;
    if envelope.message_type() != MessageType::ClientCommand
        || envelope.connection_generation() != admitted.continuity.connection_generation
    {
        // Existing message/generation validators retain their original errors.
        return Ok(true);
    }
    Ok(match envelope.client_command_session_id()? {
        Some(session) => session == admitted.game_session_id.as_bytes(),
        None => !required,
    })
}

impl Drop for ServeState {
    fn drop(&mut self) {
        if let Some(buffered) = &self.buffered {
            buffered.retain_store_read_refusal(&mut self.commands, &self.admitted);
            buffered.retain_prewrite_refusal(&mut self.commands, &self.admitted, self.sequence);
        }
        if let Some(buffered) = &self.buffered
            && buffered.eof_recovery
        {
            // A guard or STEP still in its buffer can hold a cancellation proof.
            if self
                .commands
                .cancel_buffered_guard(&buffered.frame, self.generation, self.sequence)
                .is_none()
            {
                let _ = self.commands.cancel_buffered_step(
                    &buffered.frame,
                    self.generation,
                    self.sequence,
                );
            }
        }
    }
}

pub(crate) enum ServeEnd {
    Transferred(Box<AdmittedSession>),
    Disconnected,
    CommandFailure(CommandFailure),
    FrameReadFailed(std::io::ErrorKind),
    CommandRecovery(&'static str),
    ControlLost(&'static str),
    LoggedOut,
    Closed(FoundationProtocolError),
}

pub(crate) struct CommandFailure {
    stage: &'static str,
    kind: String,
}

impl ServeEnd {
    fn log_command_close(
        &self,
        admitted: AdmittedSession,
        command: Option<u32>,
        failure: Option<CommandFailure>,
    ) {
        let (stage, kind) = if let Some(failure) = failure {
            (failure.stage, failure.kind)
        } else {
            match self {
                Self::CommandFailure(failure) => (failure.stage, failure.kind.clone()),
                Self::CommandRecovery(stage) => (*stage, "OutcomeUnavailable".into()),
                Self::ControlLost(stage) => (*stage, "ControlLost".into()),
                Self::Disconnected => ("command", "OutcomeUnavailable".into()),
                Self::Closed(error) => ("command", format!("{error:?}")),
                Self::FrameReadFailed(error) => ("command", format!("{error:?}")),
                Self::LoggedOut | Self::Transferred(_) => return,
            }
        };
        let command = command.map_or_else(|| "unknown".into(), |kind| kind.to_string());
        operator_event(&format!(
            "event=serve_command_close stage={stage} kind={kind} command={command} next_command_id={}",
            admitted.continuity.next_command_id,
        ));
    }

    fn command_recovery(woken: bool, reason: &'static str) -> Self {
        if woken {
            Self::ControlLost(reason)
        } else {
            Self::CommandRecovery(reason)
        }
    }

    #[track_caller]
    fn finish(self, admitted: AdmittedSession) -> ConnectionEnd {
        self.finish_with_phase(admitted, None)
    }

    #[track_caller]
    fn finish_with_phase(
        self,
        admitted: AdmittedSession,
        phase: Option<&'static str>,
    ) -> ConnectionEnd {
        if let Self::Closed(error) = &self {
            crate::gameplay_transport::listener::transport_owner(admitted);
            crate::durability::set_holder_session_generations(
                admitted.continuity.connection_generation,
                admitted
                    .item_fence
                    .map(|fence| fence.character_lease_generation),
            );

            crate::gameplay_transport::tcp_tls::record_protocol_failure(error);
        }
        let reason = match &self {
            Self::Transferred(_) => "transferred",
            Self::Disconnected | Self::CommandFailure(_) => "disconnected",
            Self::FrameReadFailed(_) => "frame_read_failed",
            Self::CommandRecovery(_) => "command_recovery",
            Self::ControlLost(_) => "control_lost",
            Self::LoggedOut => "logged_out",
            Self::Closed(_) => "protocol_error",
        };
        let path = match &self {
            Self::CommandRecovery(path) | Self::ControlLost(path) => format!(" path={path}"),
            _ => String::new(),
        };
        let phase = phase.map_or_else(String::new, |phase| format!(" phase={phase}"));
        operator_event(&format!(
            "event=serve_end reason={reason}{path}{phase} source={} next_command_id={} server_sequence={}",
            std::panic::Location::caller(),
            admitted.continuity.next_command_id,
            admitted.continuity.server_sequence,
        ));
        match self {
            Self::Transferred(next) => ConnectionEnd::AdmittedThenDisconnected(*next),
            Self::Disconnected | Self::CommandFailure(_) | Self::CommandRecovery(_) => {
                ConnectionEnd::AdmittedThenDisconnected(admitted)
            }
            Self::FrameReadFailed(kind) => {
                ConnectionEnd::AdmittedThenFrameReadFailed(admitted, kind)
            }
            Self::ControlLost(_) => ConnectionEnd::AdmittedThenControlLost(admitted),
            Self::LoggedOut => ConnectionEnd::AdmittedThenLoggedOut(admitted),
            Self::Closed(error) => ConnectionEnd::AdmittedThenClosed(admitted, error),
        }
    }
}

async fn close<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    error: FoundationProtocolError,
) -> ServeEnd {
    let _ = close_admitted(stream, admitted, error).await;
    ServeEnd::Closed(error)
}

/// [`close`] for a join stage that has left its deadline scope: the error write keeps the join
/// deadline (decision A) instead of waiting on the peer without a bound.
async fn close_by<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    error: FoundationProtocolError,
    join: Option<tokio::time::Instant>,
) -> ServeEnd {
    match join {
        Some(join) => {
            crate::durability::with_holder_deadline(join, close(stream, admitted, error)).await
        }
        None => close(stream, admitted, error).await,
    }
}

// Construct the coroutine in a synchronous frame that drops before the live loop is polled.
pub(super) fn start_admitted_actor<S, A>(
    stream: &mut S,
    admitted: AdmittedSession,
    authority: &A,
    policy: LivenessPolicy,
    join_deadline: Option<tokio::time::Instant>,
) -> std::pin::Pin<Box<impl Future<Output = ConnectionEnd>>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(serve_admitted_actor(
        stream,
        admitted,
        authority,
        policy,
        join_deadline,
    ))
}

#[inline(never)]
fn start_hold_refused<S>(
    stream: &mut S,
    admitted: AdmittedSession,
    policy: LivenessPolicy,
) -> std::pin::Pin<Box<impl Future<Output = ConnectionEnd> + '_>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    Box::pin(hold_refused(stream, admitted, policy))
}

async fn write_join_snapshot<S: AsyncWrite + Unpin>(
    stream: &mut S,
    fence: crate::gameplay_transport::spell_cooldowns::JoinSnapshotFence,
    frames: &[Vec<u8>],
    started: &mut bool,
    policy: LivenessPolicy,
) -> Option<std::io::Result<()>> {
    let stall_bound = policy.interval.saturating_mul(policy.missed_limit);
    let timed_out = || {
        Some(Err(
            crate::gameplay_transport::tcp_tls::record_write_timeout(),
        ))
    };
    if let Some(acceptance) = fresh_acceptance_frame() {
        let result = super::join_leaf_wait(
            stall_bound,
            fence.publish(write_frame_with_progress(stream, &acceptance, started)),
        )
        .await;
        if *started {
            take_fresh_acceptance();
        }
        match result {
            Some(Some(Ok(()))) => (),
            Some(Some(Err(error))) => return Some(Err(error)),
            Some(None) => return None,
            None => return timed_out(),
        }
    }
    // Decision A: each frame is one peer-write leaf with its own stall bound, taken
    // again per frame; the timer stays outside the generation fence. The last frame
    // records publication in the same fenced future, so no pause can land between.
    let Some((last, head)) = frames.split_last() else {
        return match super::join_leaf_wait(stall_bound, fence.publish(async { join_published() }))
            .await
        {
            Some(Some(())) => Some(Ok(())),
            Some(None) => None,
            None => timed_out(),
        };
    };
    for frame in head {
        match super::join_leaf_wait(
            stall_bound,
            fence.publish(write_frame_with_progress(stream, frame, started)),
        )
        .await
        {
            Some(Some(Ok(()))) => {}
            Some(Some(Err(error))) => return Some(Err(error)),
            Some(None) => return None,
            None => return timed_out(),
        }
    }
    let last = async {
        write_frame_with_progress(stream, last, started).await?;
        join_published();
        Ok(())
    };
    match super::join_leaf_wait(stall_bound, fence.publish(last)).await {
        Some(result) => result,
        None => timed_out(),
    }
}

async fn serve_admitted_actor<S, A>(
    stream: &mut S,
    mut admitted: AdmittedSession,
    authority: &A,
    policy: LivenessPolicy,
    mut join_deadline: Option<tokio::time::Instant>,
) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // Staff visibility shares the view cadence; input/timer ticks must not turn
    // best-effort reads into continuous contention for the gameplay DB holder.
    let mut next_staff_refresh = tokio::time::Instant::now() + VISIBILITY_REFRESH;
    let jail_poll_interval = std::time::Duration::from_secs(1);
    let mut next_jail_refresh = tokio::time::Instant::now() + jail_poll_interval;
    let mut integrity = integrity::Integrity::default();
    let root_authority = authority;
    // Keep one guard across owner changes. It must also drop the transferred
    // recipient if a handoff write is cancelled before destination setup.
    let mut server_messages = None;
    let mut scoped_authority: Option<A> = None;
    let mut activity_input = None;
    let mut binding = SocketBinding::new(admitted);
    let mut handoff_effect_start = None;
    let mut liveness = Liveness::new(policy);
    loop {
        crate::gameplay_transport::listener::transport_owner(admitted);
        let authority = scoped_authority.as_ref().unwrap_or(root_authority);
        let generation = admitted.continuity.connection_generation;
        // Keep the deadline-scoped join work from enlarging the live connection future.
        let Some(scope) = join_stage(
            join_deadline,
            Box::pin(authority.resolve_native_scope(admitted)),
        )
        .await
        else {
            return join_unavailable_by(stream, admitted, generation, join_deadline).await;
        };
        match scope {
            Ok(Some(next)) => scoped_authority = Some(next),
            Ok(None) => {}
            Err(())
                if join_deadline
                    .is_some_and(|deadline| tokio::time::Instant::now() >= deadline) =>
            {
                return join_unavailable_by(stream, admitted, generation, join_deadline).await;
            }
            Err(()) => return ServeEnd::Disconnected.finish(admitted),
        }
        let authority = scoped_authority.as_ref().unwrap_or(root_authority);
        // Resolve the admitted scope before checking its actor, including a
        // reconnect whose actor already belongs to an activity Instance.
        let Some(staff_ready) =
            join_stage(join_deadline, Box::pin(authority.staff_refresh(admitted))).await
        else {
            return join_unavailable_by(stream, admitted, generation, join_deadline).await;
        };
        if !staff_ready {
            return if join_deadline.is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
            {
                join_unavailable_by(stream, admitted, generation, join_deadline).await
            } else {
                ServeEnd::Disconnected.finish(admitted)
            };
        }
        if !authority.remember_activity_connection(admitted) {
            return ServeEnd::Disconnected.finish(admitted);
        }
        if admitted.runtime_actor.is_some()
            && matches!(
                admitted.first_entry,
                FirstEntryOutcome::Positioned
                    | FirstEntryOutcome::Reconciled
                    | FirstEntryOutcome::AwaitingSpellRepair
            )
        {
            Box::pin(authority.await_admitted_premium(admitted)).await;
        }
        let Some(callbacks_ready) = join_stage(
            join_deadline,
            Box::pin(authority.prepare_quest_callback_resume(&mut admitted)),
        )
        .await
        else {
            return join_unavailable_by(stream, admitted, generation, join_deadline).await;
        };
        if !callbacks_ready {
            return if join_deadline.is_some() {
                join_unavailable_by(stream, admitted, generation, join_deadline).await
            } else {
                ServeEnd::Disconnected.finish(admitted)
            };
        }
        let mut repaired_io = if admitted.first_entry == FirstEntryOutcome::AwaitingSpellRepair
            && admitted.runtime_actor.is_some()
            && fresh_acceptance_pending()
        {
            if super::bounded_leaf_wait(
                join_deadline,
                policy.interval.saturating_mul(policy.missed_limit),
                Box::pin(authority.repair_pending_spells(admitted)),
            )
            .await
                != Some(true)
            {
                return ServeEnd::Disconnected.finish(admitted);
            }
            admitted.first_entry = FirstEntryOutcome::Reconciled;
            None
        } else if admitted.first_entry == FirstEntryOutcome::AwaitingSpellRepair
            && admitted.runtime_actor.is_some()
        {
            match Box::pin(spell_repair::wait(
                stream,
                &mut admitted,
                authority,
                policy,
                &mut liveness,
                join_deadline,
            ))
            .await
            {
                Ok(io) => Some(io),
                Err(end) => return end.finish(admitted),
            }
        } else {
            None
        };
        if admitted.item_fence.is_some_and(|fence| {
            matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            ) && admitted
                .runtime_actor
                .is_none_or(|actor| actor.runtime_scope() != fence.runtime_scope)
        }) {
            // House services carry their own routing and view futures. Keep that
            // branch off the Channel connection's inline future, as for autowalk.
            let source_generation = admitted.continuity.connection_generation;
            admitted = match house_transfer::start(
                stream,
                admitted,
                authority,
                root_authority,
                &mut server_messages,
                house_transfer::Join {
                    policy,
                    integrity: &mut integrity,
                    require_session_binding: binding.observe(admitted),
                    deadline: join_deadline.take(),
                    repaired_io: repaired_io.take(),
                    liveness: &mut liveness,
                },
            )
            .await
            {
                Ok(next) => next,
                Err(end) => return *end,
            };
            liveness = liveness.handed_off(source_generation);
            // The House exit is a new destination bootstrap on the same socket.
            join_deadline =
                Some(tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW);
        }
        crate::gameplay_transport::listener::transport_owner(admitted);
        let generation = admitted.continuity.connection_generation;
        let playable = matches!(
            admitted.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        );
        let Some(actor) = admitted.runtime_actor.filter(|_| playable) else {
            setup::record_unplayable(admitted);
            operator_event(&format!(
                "event=join_refused phase=held_unplayable error={:?} command_id={}",
                admitted.first_entry, admitted.continuity.next_command_id,
            ));
            // An unavailable first entry is a retryable join refusal, not a held session.
            return if join_deadline.is_some()
                || admitted.first_entry == FirstEntryOutcome::RefusedUnavailable
            {
                join_unavailable_by(stream, admitted, generation, join_deadline).await
            } else {
                start_hold_refused(stream, admitted, policy).await
            };
        };
        if join_stage(
            join_deadline,
            Box::pin(authority.reconcile_jail(admitted, true)),
        )
        .await
            != Some(true)
        {
            operator_event("event=join_preparation_refused cause=jail_reconcile");
            return join_unavailable_by(stream, admitted, generation, join_deadline).await;
        }
        record_join_progress("baseline", admitted.first_entry);
        let Some(baseline) = join_stage(join_deadline, Box::pin(authority.observe(actor))).await
        else {
            return join_unavailable_by(stream, admitted, generation, join_deadline).await;
        };
        let Some(baseline) = baseline else {
            record_join_progress("held_no_baseline", admitted.first_entry);
            return if join_deadline.is_some() {
                join_unavailable_by(stream, admitted, generation, join_deadline).await
            } else {
                start_hold_refused(stream, admitted, policy).await
            };
        };
        // Keep the join snapshot and its temporary session state out of the
        // connection coroutine, which also carries the live command path.
        let motd_was_sent = admitted.continuity.server_motd_sent;
        let setup = setup::start(
            stream,
            &mut admitted,
            authority,
            policy,
            actor,
            baseline,
            integrity,
        );
        let prepared = match join_deadline.take() {
            Some(deadline) => crate::durability::with_holder_deadline(deadline, setup).await,
            None => setup.await,
        };
        let mut session = match prepared {
            Ok(session) => session,
            Err(end) => {
                let error = match &end {
                    ServeEnd::Closed(error) => format!("{error:?}"),
                    ServeEnd::ControlLost(path) => (*path).to_owned(),
                    _ => "JoinEnded".into(),
                };
                operator_event(&format!(
                    "event=join_refused phase=prepare error={error} command_id={}",
                    admitted.continuity.next_command_id,
                ));
                return end.finish_with_phase(admitted, Some("prepare"));
            }
        };
        session.liveness = liveness;
        if let Some((frames, cadence)) = repaired_io {
            session.frames = frames;
            session.cadence = cadence;
        }
        if let Some((frames, expected)) = activity_input.take() {
            session.frames = frames;
            if let Some(expected) = expected
                && let Err(end) =
                    activity_transfer::acknowledge(stream, authority, &mut session, expected).await
            {
                return end.finish(session.admitted);
            }
        }
        if let Some(cursor) = handoff_effect_start.take() {
            session.movement_effect_revision = cursor;
        }
        session.require_session_binding = binding.observe(admitted);
        if server_messages.is_none() {
            server_messages =
                crate::gameplay_transport::raid_notices::ServerMessageConnection::join(
                    root_authority,
                    session.admitted,
                );
            if server_messages.is_none() {
                return ServeEnd::Disconnected.finish(session.admitted);
            }
            if !motd_was_sent {
                root_authority.server_modal_login_notice(session.admitted);
            }
        }
        // Seed capacity after the snapshot and any mandatory activity acknowledgement.
        if let Err(end) = inventory_capacity::refresh(stream, authority, &mut session).await {
            authority.player_trade_disconnected(session.admitted.game_session_id);
            return end.finish(authority.current_activity_connection(session.admitted));
        }
        let mut live_started = false;
        let mut deferred_timer = None;
        loop {
            if !authority.remember_activity_connection(session.admitted) {
                return ServeEnd::Disconnected.finish(session.admitted);
            }
            match observed(
                "activity_switch",
                activity_transfer::pending(stream, authority, &mut session),
            )
            .await
            {
                Ok(Some((next, cursor))) => {
                    binding.replaced();
                    handoff_effect_start = cursor;
                    activity_input = Some((
                        std::mem::take(&mut session.frames),
                        session.activity_ack.take(),
                    ));
                    liveness = session.liveness.handed_off(session.generation);
                    admitted = next;
                    integrity = std::mem::take(&mut session.integrity);
                    break;
                }
                Ok(None) => {}
                Err(end) => return end.finish(session.admitted),
            }
            if let Err(end) =
                observed("analyser", analyser::emit(stream, authority, &mut session)).await
            {
                authority.player_trade_disconnected(session.admitted.game_session_id);
                return end.finish(authority.current_activity_connection(session.admitted));
            }
            let mut priority_reply = None;
            let next = if let Some(next) = deferred_timer.take() {
                next
            } else {
                let next = poll::next(stream, authority, &mut session).await;
                let closing_timer = matches!(next, poll::Next::Probe)
                    || tokio::time::Instant::now() >= next_staff_refresh
                        && !matches!(
                            next,
                            poll::Next::Frame(_) | poll::Next::Held(..) | poll::Next::StepDue(_)
                        );
                if closing_timer
                    && session.buffered.is_none()
                    && let Some(frame) =
                        poll::ready_receipt_input(stream, &mut session.frames, session.generation)
                            .await
                {
                    priority_reply = command::probe_ready_frame(authority, &session, &frame)
                        .await
                        .filter(|probe| !matches!(probe.outcome, Ok(ReceiptOutcome::NotIssued)));
                    if priority_reply.is_some() {
                        // Give the receipt or its reservation one turn
                        // without skipping the timer.
                        deferred_timer = Some(next);
                        poll::Next::Frame(Ok(frame))
                    } else {
                        session.frames.put_back(Ok(frame));
                        next
                    }
                } else {
                    next
                }
            };
            if !live_started {
                operator_event(&format!(
                    "event=connection_live_started phase={}",
                    next.phase()
                ));
                live_started = true;
            }
            // A member who did not issue the lever may have changed owner while
            // waiting for input. Its buffered source command never reaches the
            // destination's fresh command stream.
            match observed(
                "activity_switch",
                activity_transfer::pending(stream, authority, &mut session),
            )
            .await
            {
                Ok(Some((next, cursor))) => {
                    binding.replaced();
                    handoff_effect_start = cursor;
                    activity_input = Some((
                        std::mem::take(&mut session.frames),
                        session.activity_ack.take(),
                    ));
                    liveness = session.liveness.handed_off(session.generation);
                    admitted = next;
                    integrity = std::mem::take(&mut session.integrity);
                    break;
                }
                Ok(None) => {}
                Err(end) => return end.finish(session.admitted),
            }
            // A ready receipt may precede staff refresh once its command has
            // passed the capability and controller checks.
            let staff_due = tokio::time::Instant::now() >= next_staff_refresh;
            let replayed = if priority_reply.is_some() {
                priority_reply
            } else if staff_due {
                match &next {
                    poll::Next::Frame(Ok(frame)) | poll::Next::Held(frame, _, _) => {
                        command::probe_ready_frame(authority, &session, frame).await
                    }
                    _ => None,
                }
            } else {
                None
            };
            if tokio::time::Instant::now() >= next_jail_refresh {
                let _ = authority.reconcile_jail(session.admitted, false).await;
                next_jail_refresh = tokio::time::Instant::now() + jail_poll_interval;
            }
            if staff_due
                && !replayed
                    .as_ref()
                    .is_some_and(|probe| !matches!(probe.outcome, Ok(ReceiptOutcome::NotIssued)))
            {
                match observed(
                    "staff_refresh",
                    Box::pin(activity_transfer::refresh_staff(
                        stream,
                        authority,
                        &mut session,
                    )),
                )
                .await
                {
                    Ok(Some((next, cursor))) => {
                        binding.replaced();
                        handoff_effect_start = cursor;
                        activity_input = Some((
                            std::mem::take(&mut session.frames),
                            session.activity_ack.take(),
                        ));
                        liveness = session.liveness.handed_off(session.generation);
                        admitted = next;
                        integrity = std::mem::take(&mut session.integrity);
                        break;
                    }
                    Ok(None) => {}
                    Err(end) => return end.finish(session.admitted),
                }
                next_staff_refresh = tokio::time::Instant::now() + VISIBILITY_REFRESH;
            }
            let inbound_phase = next.phase();
            if let poll::Next::Frame(Err(error)) = &next {
                operator_event(&format!(
                    "event=serve_read_failed phase={inbound_phase} error={:?} os_error={:?} command_id={}",
                    error.kind(),
                    error.raw_os_error(),
                    session.admitted.continuity.next_command_id,
                ));
            }
            let received = observed(
                inbound_phase,
                Box::pin(inbound::receive(stream, authority, &mut session, next)),
            )
            .await;
            let input = match received {
                Ok(Some(input)) => input,
                Ok(None) => continue,
                Err(end) => {
                    authority.player_trade_disconnected(session.admitted.game_session_id);
                    return end.finish_with_phase(
                        authority.current_activity_connection(session.admitted),
                        Some(inbound_phase),
                    );
                }
            };
            let command = decode_wire_envelope(&input.frame)
                .ok()
                .and_then(|envelope| {
                    envelope
                        .client_command(session.generation)
                        .ok()
                        .map(|command| command.command_type)
                });
            if let Err(end) = observed(
                "command",
                Box::pin(command::execute_after_probe(
                    stream,
                    authority,
                    &mut session,
                    input,
                    replayed,
                )),
            )
            .await
            {
                if let ServeEnd::Transferred(next) = end {
                    liveness = session.liveness.handed_off(session.generation);
                    activity_input = Some((
                        std::mem::take(&mut session.frames),
                        session.activity_ack.take(),
                    ));
                    admitted = *next;
                    // The source snapshot consumed its deadline before this House handoff.
                    join_deadline =
                        Some(tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW);
                    integrity = std::mem::take(&mut session.integrity);
                    break;
                }
                end.log_command_close(session.admitted, command, session.command_failure.take());
                operator_event(&format!(
                    "event=serve_command_end next_command_id={}",
                    session.admitted.continuity.next_command_id,
                ));
                authority.player_trade_disconnected(session.admitted.game_session_id);
                return end.finish(authority.current_activity_connection(session.admitted));
            }
        }
    }
}

/// Drive the actual STEP router and return its advertised pacing interval.
#[cfg(test)]
pub(in crate::gameplay_transport) async fn regression_routed_step_with_wait<
    A: FreshAdmissionAuthority,
>(
    authority: &A,
    mut admitted: AdmittedSession,
    actor: ExactActorRef,
    direction: StepDirection,
) -> Result<(StepOutcome, u32), &'static str> {
    let (mut stream, _client) = tokio::io::duplex(1 << 22);
    let baseline = authority.observe(actor).await.ok_or("step baseline")?;
    let mut session = setup::prepare(
        &mut stream,
        &mut admitted,
        authority,
        IDLE_LIVENESS,
        actor,
        baseline,
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "step setup")?;
    let payload = oteryn_protocol_oteryn::world_spatial::encode_step_intent(direction);
    let command = oteryn_protocol_oteryn::ClientCommandView {
        command_id: admitted.continuity.next_command_id,
        command_type: oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        payload: &payload,
    };
    loop {
        match route::step(authority, &mut session, command, false).await {
            route::StepAction::Dispatch(Dispatch::Step(outcome, wait_ms)) => {
                return Ok((outcome, wait_ms));
            }
            route::StepAction::Wait(due) => tokio::time::sleep_until(due).await,
            _ => return Err("step router did not dispatch"),
        }
    }
}

/// Sequence a retryable NPC purchase refusal using the existing NPC result codec.
pub(crate) fn packed_trade_rejection() -> (crate::foundation::CommandStatus, Vec<u8>) {
    (
        crate::foundation::CommandStatus::Rejected,
        oteryn_protocol_oteryn::npc_service::encode_npc_intent_result(
            oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::RateLimited,
        ),
    )
}

/// The input preflight and then one owning item read meet a busy holder.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) enum ItemUseContention {
    InputOnly,
    ContainerRead,
    PotionRead,
}

/// Run the first item USE after readmission while another pass holds the
/// PostgreSQL holder, then prove a second ordered command still passes ingress.
#[cfg(test)]
pub(in crate::gameplay_transport) async fn regression_item_use_with_busy_holder(
    authority: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    stream: &mut tokio::io::DuplexStream,
    item: crate::gameplay_transport::item_view::ItemKey,
    contention: ItemUseContention,
) -> Result<oteryn_protocol_oteryn::item_view::ItemHandle, Box<dyn std::error::Error>> {
    use crate::gameplay_transport::{
        composed_admission::HolderCheckoutProbe, item_ref_admission::USE_INVENTORY_CHECKOUT_PROBE,
        loop_move::CONTAINER_USE_CHECKOUT_PROBE,
    };
    use oteryn_protocol_oteryn::world_object::{
        COMMAND_TYPE_USE_INTENT, UseIntent, UseTarget, encode_item_use_intent,
    };
    use std::{cell::Cell, sync::Arc};

    let actor = admitted.runtime_actor.ok_or("readmitted actor")?;
    let baseline = authority
        .observe(actor)
        .await
        .ok_or("readmitted position")?;
    let mut session = setup::prepare(
        stream,
        &mut admitted,
        authority,
        IDLE_LIVENESS,
        actor,
        baseline,
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "readmitted item USE setup")?;
    let handle = session
        .item_view
        .as_ref()
        .and_then(|view| view.table().handle(&item))
        .ok_or("current item handle")?;
    let intent = UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    };
    let payload =
        encode_item_use_intent(&intent).map_err(|error| format!("item USE payload: {error:?}"))?;
    let frame = oteryn_protocol_oteryn::encode_client_command(
        session.generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: session.commands.next_command_id(),
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )?;
    let input = inbound::receive(
        stream,
        authority,
        &mut session,
        poll::Next::Held(frame, false, tokio::time::Instant::now()),
    )
    .await
    .map_err(|_| "receive readmitted item USE")?
    .ok_or("missing readmitted item USE")?;
    let definition = session
        .item_view
        .as_ref()
        .and_then(|view| view.projected_definition(item))
        .or_else(|| {
            session
                .container_views
                .as_ref()
                .and_then(|views| views.projected_definition(item))
        })
        .ok_or("projected item definition")?;
    let held = authority.root.issue_ready_semantic_pass().await?;
    // The same check as ordinary USE routing, which skips the Drome owner for a
    // projected plain item.
    assert!(
        !authority.drome_use_candidate(definition).await,
        "the plain item must bypass the Drome probes while the holder is busy"
    );
    let probe = Arc::new(HolderCheckoutProbe::default());
    let container =
        matches!(contention, ItemUseContention::ContainerRead).then(|| Arc::clone(&probe));
    let potion = matches!(contention, ItemUseContention::PotionRead).then(|| Arc::clone(&probe));
    // The receipt probe parks the frame while the holder is busy; its holder turn runs the
    // frame again, as in the serve loop.
    let work = async {
        command::execute(stream, authority, &mut session, input).await?;
        while let Some(parked) = session.buffered.as_ref() {
            let wake = parked.wait(authority.item_move_holder_root()).await;
            let next = poll::Next::StepDue(wake);
            let input = inbound::receive(stream, authority, &mut session, next)
                .await?
                .ok_or(ServeEnd::Disconnected)?;
            command::execute(stream, authority, &mut session, input).await?;
        }
        Ok::<(), ServeEnd>(())
    };
    let work = CONTAINER_USE_CHECKOUT_PROBE.scope(
        Cell::new(container),
        USE_INVENTORY_CHECKOUT_PROBE.scope(Cell::new(potion), work),
    );
    // The fixture's checkout belongs to the command's owner, whose place in the holder queue
    // would otherwise refuse it.
    let contended = crate::durability::DurabilityRoot::with_holder_owner(async {
        let mut work = std::pin::pin!(work);
        // Hold through the real input preflight, then move contention to the owning item's
        // read so unrelated command guards can proceed.
        tokio::select! {
            biased;
            outcome = work.as_mut() => {
                outcome.map_err(|end| format!("readmitted USE with a busy preflight: {:?}", end.finish(admitted)))?;
                return Err("first USE resolved while its preflight holder was busy".into());
            }
            () = async {
                while !authority.root.has_holder_waiter() {
                    tokio::task::yield_now().await;
                }
            } => {}
        }
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        if !matches!(contention, ItemUseContention::InputOnly) {
            tokio::select! {
                outcome = work.as_mut() => {
                    outcome.map_err(|end| format!("readmitted USE before item checkout: {:?}", end.finish(admitted)))?;
                    return Err("first USE resolved before the owning checkout was contended".into());
                }
                released = probe.contend(authority.root) => released?,
            }
        }
        work.await
            .map_err(|end| format!("first readmitted item USE: {:?}", end.finish(admitted)))?;
        Ok::<(), Box<dyn std::error::Error>>(())
    });
    contended.await?;
    // A second ordered command must still pass ingress on the same connection.
    let follow_up = oteryn_protocol_oteryn::encode_client_command(
        session.generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: session.commands.next_command_id(),
            command_type: u32::MAX,
            payload: &[],
        },
    )?;
    let input = inbound::receive(
        stream,
        authority,
        &mut session,
        poll::Next::Held(follow_up, false, tokio::time::Instant::now()),
    )
    .await
    .map_err(|_| "receive follow-up command")?
    .ok_or("missing follow-up command")?;
    command::execute(stream, authority, &mut session, input)
        .await
        .map_err(|end| {
            format!(
                "follow-up after readmitted item USE: {:?}",
                end.finish(admitted)
            )
        })?;
    Ok(handle)
}

/// Run the first live command while a background pass holds the PostgreSQL holder.
#[cfg(test)]
pub(in crate::gameplay_transport) async fn regression_world_use_with_busy_holder(
    authority: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    stream: &mut tokio::io::DuplexStream,
    target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, encode_use_intent};
    use std::{future::Future, task::Poll};

    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let baseline = authority.observe(actor).await.ok_or("admitted position")?;
    let mut session = setup::prepare(
        stream,
        &mut admitted,
        authority,
        IDLE_LIVENESS,
        actor,
        baseline,
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "world USE setup")?;
    let command = UseCommand {
        game_session_id: session.admitted.game_session_id,
        command_id: session.commands.next_command_id(),
        item_fence: session.admitted.item_fence,
    };
    let payload =
        encode_use_intent(&target).map_err(|error| format!("world USE payload: {error:?}"))?;
    let frame = oteryn_protocol_oteryn::encode_client_command(
        session.generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: command.command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )?;
    let held = authority.root.issue_ready_semantic_pass().await?;
    let input = inbound::receive(
        stream,
        authority,
        &mut session,
        poll::Next::Held(frame, false, tokio::time::Instant::now()),
    )
    .await
    .map_err(|_| "receive world USE")?
    .ok_or("missing world USE")?;
    // Prove both unrelated receipts can return absence with the holder still occupied.
    // The command's receipt probe parks the frame while the holder is busy; its holder
    // turn runs the frame again, as in the serve loop.
    assert!(
        authority
            .use_event_world_object(actor, command, target.clone())
            .await
            .map_err(|_| "harvest probe closed on ladder")?
            .is_none()
    );
    assert!(
        authority
            .use_cake_world_object(actor, command, &target)
            .await
            .is_none()
    );
    let work = crate::durability::DurabilityRoot::with_holder_owner(async {
        command::execute(stream, authority, &mut session, input).await?;
        while let Some(parked) = session.buffered.as_ref() {
            let wake = parked.wait(authority.item_move_holder_root()).await;
            let next = poll::Next::StepDue(wake);
            let input = inbound::receive(stream, authority, &mut session, next)
                .await?
                .ok_or(ServeEnd::Disconnected)?;
            command::execute(stream, authority, &mut session, input).await?;
        }
        Ok::<(), ServeEnd>(())
    });
    let mut work = std::pin::pin!(work);
    let first = std::future::poll_fn(|cx| Poll::Ready(work.as_mut().poll(cx))).await;
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    match first {
        Poll::Ready(outcome) => outcome,
        Poll::Pending => work.await,
    }
    .map_err(|end| format!("world USE: {:?}", end.finish(admitted)))?;
    Ok(())
}

/// Prove periodic vitals keep publishing mana regeneration while the spell lane is held.
#[cfg(test)]
pub(in crate::gameplay_transport) async fn check_mana_publication_while_spell_lane_is_held(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    paid_mana: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::gameplay_transport::actor_spell::native_combat_cast::SPELL_LANE_WAIT;
    use std::sync::atomic::Ordering;
    use tokio::io::AsyncReadExt;
    use tokio::time::{Instant, advance, interval_at};

    let actor = admitted.runtime_actor.ok_or("fixture actor")?;
    let baseline = owner.observe(actor).await.ok_or("fixture observation")?;
    let (mut snapshot, _snapshot_peer) = tokio::io::duplex(1 << 20);
    let mut session = setup::prepare(
        &mut snapshot,
        &mut admitted,
        owner,
        IDLE_LIVENESS,
        actor,
        baseline,
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "prepare vitals connection")?;
    assert!(
        session.serene.is_some() && session.admitted.continuity.vitals_revision > 0,
        "the connection must have periodic vitals"
    );
    let _permit = owner
        .spell_lane
        .acquire()
        .await
        .map_err(|_| "hold spell lane")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 16);
    tokio::time::pause();
    let started = Instant::now();
    session.serene = Some(interval_at(started + SERENE_EVALUATION, SERENE_EVALUATION));
    let lane_wait = std::sync::Arc::new(tokio::sync::Notify::new());
    let refresh = SPELL_LANE_WAIT.scope(std::sync::Arc::clone(&lane_wait), async {
        loop {
            let Some(cadence) = session.serene.as_mut() else {
                return Err::<(), _>("periodic vitals");
            };
            cadence.tick().await;
            if refresh::serene(&mut server, owner, &mut session)
                .await
                .is_err()
            {
                return Err("refresh vitals");
            }
        }
    });
    let mut refresh = std::pin::pin!(refresh);
    let mut mana = paid_mana;
    let mut published = Vec::new();
    // Sample just after each scheduled tick to allow for timer rounding.
    let mut sample = SERENE_EVALUATION + std::time::Duration::from_millis(1);
    // Fed mana completes every five owner seconds (soc-069), so two credits need ten or eleven.
    for second in 1..=11 {
        owner
            .states
            .test_owner_time
            .store(second * 1_000_000 + 1, Ordering::Relaxed);
        advance(sample.saturating_sub(started.elapsed())).await;
        // The first pass makes PostgreSQL round trips (I10a splash expiry), so it runs on the
        // live clock: a paused clock skips to their deadlines while they are in flight. It then
        // queues behind the held lane for good, and only its timer runs at the later ticks.
        if second == 1 {
            tokio::time::resume();
        }
        tokio::select! {
            biased;
            result = &mut refresh => {
                result?;
                return Err("vitals refresh loop ended".into());
            }
            () = lane_wait.notified(), if second == 1 => {}
            () = std::future::ready(()), if second > 1 => {}
        }
        if second == 1 {
            tokio::time::pause();
        }
        // Skip the ticks that passed on the live clock.
        while sample <= started.elapsed() {
            sample += SERENE_EVALUATION;
        }
        while let Some(size) = tokio::select! {
            biased;
            size = client.read_u32() => Some(size?),
            _ = std::future::ready(()) => None,
        } {
            let mut frame = vec![0; size as usize];
            client.read_exact(&mut frame).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
                if delta.domain_id == oteryn_protocol_oteryn::actor_spell::STATE_DOMAIN_ACTOR_VITALS
                {
                    let current =
                        oteryn_protocol_oteryn::actor_spell::decode_actor_vitals(delta.payload)
                            .map_err(|_| "decode published vitals")?
                            .mana;
                    if current > mana {
                        published.push(second);
                        mana = current;
                    }
                }
            }
        }
    }
    tokio::time::resume();
    assert_eq!(
        published.len(),
        2,
        "published mana increases: {published:?}"
    );
    assert!((5..=6).contains(&published[0]));
    assert_eq!(published[1] - published[0], 5);
    Ok(())
}
