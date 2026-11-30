//! Ordered private phases of an admitted actor connection.
mod vip_presence;

use super::*;
use crate::gameplay_transport::operator_event;
use crate::gameplay_transport::record_join_progress;

mod achievement_notices;
mod activity_transfer;
mod analyser;
mod autowalk;
mod command;
mod creature_push;
mod cyclopedia_tracker;
mod forge;
mod guild_emblem;
mod hotkey_equip;
mod house_hireling;
mod house_transfer;
mod idle;
mod inbound;
mod integrity;
mod inventory_capacity;
#[cfg(test)]
pub(in crate::gameplay_transport) mod melee_tick_test;
mod party_membership;
mod party_skull;
mod player_trade;
mod poll;
mod pvp_expert;
mod refresh;
mod setup;
mod sidecar;
mod snapshot;
mod spell_catalog;
mod spell_repair;
mod target_move;
use command::CommandOutcome;
mod cooldowns;
mod effects;
mod native_cues;
mod outbound;
use outbound::write_frame;
mod result;
mod route;
mod use_effects;

#[cfg(test)]
#[derive(Default)]
pub(in crate::gameplay_transport) struct CommandCheckoutGate {
    pub(in crate::gameplay_transport) ready: tokio::sync::Notify,
    pub(in crate::gameplay_transport) proceed: tokio::sync::Notify,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static COMMAND_CHECKOUT_GATE:
        std::sync::Arc<CommandCheckoutGate>;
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

// Fields drop in the reverse order of the original connection locals. In particular,
// release the pacing claim before dropping the session command stream (which locks ingress).
struct ServeState {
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
    npc_shown: Option<WireEntityRef>,
    npc_refresh: Option<tokio::time::Interval>,
    chat_refresh: Option<tokio::time::Interval>,
    quest_log_refresh: Option<tokio::time::Interval>,
    serene: Option<tokio::time::Interval>,
    cadence: tokio::time::Interval,
    liveness: Liveness,
    frames: FrameReader,
    activity_ack: Option<oteryn_protocol_oteryn::activity_scope::ActivityScopeAck>,
    reconcile_original_bank: bool,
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
    quest_log: Option<QuestLogState>,
    container_views: Option<ContainerViewState>,
    visibility: Option<SessionVisibility>,
    appearances: SessionAppearance,
    selected_capabilities: SelectedCapabilities,
    item_view: Option<SessionItemView>,
    stash_rows: Option<Vec<[u8; 16]>>,
    managed_container_move_pending: Option<routing::managed_container_move::Pending>,
    stash_container_pending: Option<routing::stash_container::Pending>,
    stash_revision: u64,
    party_icons: Vec<oteryn_protocol_oteryn::party_skull::PartyIcon>,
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

/// A wire command belongs to one GameSession, even when a successor restarts
/// generation1/command1 on the same socket. Never acknowledge stale-session
/// bytes against the successor's fresh counter or charge its ingress window.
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
            // Only a frame still waiting here is proven not to have entered its
            // movement owner. An in-flight STEP has already taken this buffer.
            let _ =
                self.commands
                    .cancel_buffered_step(&buffered.frame, self.generation, self.sequence);
        }
    }
}

enum ServeEnd {
    Transferred(Box<AdmittedSession>),
    Disconnected,
    Failure {
        command_id: Option<u64>,
        source: &'static str,
        error: String,
    },
    ControlLost(&'static str),
    LoggedOut,
    Closed(FoundationProtocolError),
}

impl From<CommandFailure> for ServeEnd {
    fn from(failure: CommandFailure) -> Self {
        Self::Failure {
            command_id: None,
            source: failure.stage,
            error: failure.kind,
        }
    }
}

fn command_type_of(frame: &[u8]) -> Option<u32> {
    let envelope = decode_wire_envelope(frame).ok()?;
    envelope
        .client_command(envelope.connection_generation())
        .ok()
        .map(|command| command.command_type)
}

impl ServeEnd {
    fn in_phase(self, stage: &'static str) -> Self {
        match self {
            Self::Disconnected => CommandFailure::new(stage, "OutcomeUnavailable").into(),
            end => end,
        }
    }

    fn log_command_close(
        &self,
        admitted: AdmittedSession,
        command_type: Option<u32>,
        phase: &'static str,
    ) {
        let (stage, kind) = match self {
            Self::Failure { source, error, .. } => (*source, error.clone()),
            Self::Closed(error) => (phase, format!("{error:?}")),
            Self::Disconnected => (phase, "OutcomeUnavailable".to_owned()),
            Self::ControlLost(stage) => (*stage, "ControlLost".to_owned()),
            Self::LoggedOut => (phase, "LoggedOut".to_owned()),
            Self::Transferred(_) => return,
        };
        let command = command_type.map_or_else(|| "unknown".to_owned(), |kind| kind.to_string());
        operator_event(&format!(
            "event=serve_command_close stage={stage} kind={kind} command={command} next_command_id={}",
            admitted.continuity.next_command_id,
        ));
    }

    fn failure(source: &'static str, error: impl std::fmt::Debug) -> Self {
        CommandFailure::coded(source, error).into()
    }

    fn for_command(mut self, id: u64) -> Self {
        if let Self::Failure { command_id, .. } = &mut self {
            *command_id = Some(id);
        }
        self
    }

    #[track_caller]
    fn finish(self, admitted: AdmittedSession) -> ConnectionEnd {
        self.finish_with_command(admitted, None, None)
    }

    #[track_caller]
    fn finish_with_command(
        self,
        admitted: AdmittedSession,
        phase: Option<&'static str>,
        command: Option<u32>,
    ) -> ConnectionEnd {
        self.log_command_close(admitted, command, phase.unwrap_or("serve"));
        let reason = match &self {
            Self::Transferred(_) => "transferred",
            Self::Disconnected | Self::Failure { .. } => "disconnected",
            Self::ControlLost(_) => "control_lost",
            Self::LoggedOut => "logged_out",
            Self::Closed(_) => "protocol_error",
        };
        let path = match &self {
            Self::ControlLost(path) => format!(" path={path}"),
            _ => String::new(),
        };
        let cause = match &self {
            Self::Failure {
                command_id: Some(command_id),
                source,
                error,
            } => {
                operator_event(&format!(
                    "event=serve_command_end error={error} command_id={command_id} source={source} next_command_id={}",
                    admitted.continuity.next_command_id,
                ));
                format!(" command_id={command_id} error={error} failure_source={source}")
            }
            Self::Failure { source, error, .. } => {
                format!(" error={error} failure_source={source}")
            }
            _ => String::new(),
        };
        let phase = phase.map_or_else(String::new, |phase| format!(" phase={phase}"));
        operator_event(&format!(
            "event=serve_end reason={reason}{path}{phase}{cause} source={} next_command_id={} server_sequence={}",
            std::panic::Location::caller(),
            admitted.continuity.next_command_id,
            admitted.continuity.server_sequence,
        ));
        match self {
            Self::Transferred(next) => ConnectionEnd::AdmittedThenDisconnected(*next),
            Self::Disconnected | Self::Failure { .. } => {
                ConnectionEnd::AdmittedThenDisconnected(admitted)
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

pub(super) async fn serve_admitted_actor<S, A>(
    stream: &mut S,
    mut admitted: AdmittedSession,
    authority: &A,
    policy: LivenessPolicy,
) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // Staff visibility shares the view cadence; input/timer ticks must not turn
    // best-effort reads into continuous contention for the gameplay DB holder.
    let mut next_staff_refresh = tokio::time::Instant::now() + VISIBILITY_REFRESH;
    let mut integrity = integrity::Integrity::default();
    let root_authority = authority;
    // Keep one guard across owner changes. It must also drop the transferred
    // recipient if a handoff write is cancelled before destination setup.
    let mut server_messages = None;
    let mut scoped_authority: Option<A> = None;
    let mut activity_input = None;
    let mut require_session_binding = false;
    let mut handoff_effect_start = None;
    loop {
        crate::durability::set_holder_session_generations(
            admitted.continuity.connection_generation,
            admitted
                .item_fence
                .map(|fence| fence.character_lease_generation),
        );
        let authority = scoped_authority.as_ref().unwrap_or(root_authority);
        match authority.resolve_native_scope(admitted).await {
            Ok(Some(next)) => scoped_authority = Some(next),
            Ok(None) => {}
            Err(()) => return ServeEnd::Disconnected.finish(admitted),
        }
        let authority = scoped_authority.as_ref().unwrap_or(root_authority);
        // Resolve the admitted scope before checking its actor, including a
        // reconnect whose actor already belongs to an activity Instance.
        if !Box::pin(authority.staff_refresh(admitted)).await {
            return ServeEnd::Disconnected.finish(admitted);
        }
        if !authority.remember_activity_connection(admitted) {
            return ServeEnd::Disconnected.finish(admitted);
        }
        if !authority.prepare_quest_callback_resume(&mut admitted).await {
            return ServeEnd::Disconnected.finish(admitted);
        }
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
            admitted = match Box::pin(house_transfer::serve(
                stream,
                admitted,
                authority,
                root_authority,
                &mut server_messages,
                policy,
                &mut integrity,
                require_session_binding,
            ))
            .await
            {
                Ok(next) => next,
                Err(end) => return *end,
            };
        }
        let repaired_io = if admitted.first_entry == FirstEntryOutcome::AwaitingSpellRepair
            && admitted.runtime_actor.is_some()
        {
            match spell_repair::wait(stream, &mut admitted, authority, policy).await {
                Ok(io) => Some(io),
                Err(end) => return end.finish(admitted),
            }
        } else {
            None
        };
        let playable = matches!(
            admitted.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        );
        let Some(actor) = admitted.runtime_actor.filter(|_| playable) else {
            record_join_progress("held_unplayable", admitted.first_entry);
            operator_event(&format!(
                "event=join_refused phase=held_unplayable error={:?} command_id={}",
                admitted.first_entry, admitted.continuity.next_command_id,
            ));
            if admitted.first_entry == FirstEntryOutcome::RefusedUnavailable {
                let generation = admitted.continuity.connection_generation;
                send_join_unavailable(stream, generation).await;
                return ServeEnd::Closed(FoundationProtocolError::SessionJoinUnavailable)
                    .finish_with_command(admitted, Some("held_unplayable"), None);
            }
            return hold_refused(stream, admitted, policy).await;
        };
        record_join_progress("baseline", admitted.first_entry);
        let Some(baseline) = authority.observe(actor).await else {
            record_join_progress("held_no_baseline", admitted.first_entry);
            return hold_refused(stream, admitted, policy).await;
        };
        // Keep the join snapshot and its temporary session state out of the
        // connection coroutine, which also carries the live command path.
        let mut session = match Box::pin(setup::prepare(
            stream,
            &mut admitted,
            authority,
            policy,
            actor,
            baseline,
            integrity,
        ))
        .await
        {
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
                return end.finish_with_command(admitted, Some("prepare"), None);
            }
        };
        if let Some((frames, liveness, cadence)) = repaired_io {
            session.frames = frames;
            session.liveness = liveness;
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
        session.require_session_binding = require_session_binding;
        if server_messages.is_none() {
            server_messages =
                crate::gameplay_transport::raid_notices::ServerMessageConnection::join(
                    root_authority,
                    session.admitted,
                );
            if server_messages.is_none() {
                return ServeEnd::Disconnected.finish(session.admitted);
            }
        }
        // Seed capacity after the snapshot and any mandatory activity acknowledgement.
        if let Err(end) = inventory_capacity::refresh(stream, authority, &mut session).await {
            authority.player_trade_disconnected(session.admitted.game_session_id);
            return end.finish(authority.current_activity_connection(session.admitted));
        }
        let mut live_started = false;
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
                    require_session_binding = true;
                    handoff_effect_start = cursor;
                    activity_input = Some((
                        std::mem::take(&mut session.frames),
                        session.activity_ack.take(),
                    ));
                    admitted = next;
                    integrity = std::mem::take(&mut session.integrity);
                    break;
                }
                Ok(None) => {}
                Err(end) => return end.finish(session.admitted),
            }
            // A committed handoff has retired the source actor. Cross its
            // barrier before refreshing staff facts through the new owner.
            if tokio::time::Instant::now() >= next_staff_refresh {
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
                        require_session_binding = true;
                        handoff_effect_start = cursor;
                        activity_input = Some((
                            std::mem::take(&mut session.frames),
                            session.activity_ack.take(),
                        ));
                        admitted = next;
                        integrity = std::mem::take(&mut session.integrity);
                        break;
                    }
                    Ok(None) => {}
                    Err(end) => return end.finish(session.admitted),
                }
                next_staff_refresh = tokio::time::Instant::now() + VISIBILITY_REFRESH;
            }
            if let Err(end) =
                observed("analyser", analyser::emit(stream, authority, &mut session)).await
            {
                authority.player_trade_disconnected(session.admitted.game_session_id);
                return end.finish(authority.current_activity_connection(session.admitted));
            }
            let next = poll::next(stream, authority, &mut session).await;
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
                    require_session_binding = true;
                    handoff_effect_start = cursor;
                    activity_input = Some((
                        std::mem::take(&mut session.frames),
                        session.activity_ack.take(),
                    ));
                    admitted = next;
                    integrity = std::mem::take(&mut session.integrity);
                    break;
                }
                Ok(None) => {}
                Err(end) => return end.finish(session.admitted),
            }
            if tokio::time::Instant::now() >= next_staff_refresh {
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
                        require_session_binding = true;
                        handoff_effect_start = cursor;
                        activity_input = Some((
                            std::mem::take(&mut session.frames),
                            session.activity_ack.take(),
                        ));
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
            let inbound_command = match &next {
                poll::Next::Frame(Ok(frame)) | poll::Next::Held(frame, ..) => {
                    command_type_of(frame)
                }
                _ => None,
            };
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
                    // A frame read error is transport loss. Required holder
                    // expiry is returned later as a normal command result.
                    return end.finish_with_command(
                        authority.current_activity_connection(session.admitted),
                        Some(inbound_phase),
                        inbound_command,
                    );
                }
            };
            let command_type = command_type_of(&input.frame);
            if let Err(end) = observed(
                "command",
                Box::pin(command::execute(stream, authority, &mut session, input)),
            )
            .await
            {
                if let ServeEnd::Transferred(next) = end {
                    activity_input = Some((
                        std::mem::take(&mut session.frames),
                        session.activity_ack.take(),
                    ));
                    admitted = *next;
                    integrity = std::mem::take(&mut session.integrity);
                    break;
                }
                if !matches!(
                    end,
                    ServeEnd::Failure {
                        command_id: Some(_),
                        ..
                    }
                ) {
                    operator_event(&format!(
                        "event=serve_command_end next_command_id={}",
                        session.admitted.continuity.next_command_id,
                    ));
                }
                authority.player_trade_disconnected(session.admitted.game_session_id);
                return end.finish_with_command(
                    authority.current_activity_connection(session.admitted),
                    Some("command"),
                    command_type,
                );
            }
        }
    }
}

/// Drive the actual STEP router with a production admission snapshot in dispatch regressions.
#[cfg(test)]
pub(in crate::gameplay_transport) async fn regression_routed_step<A: FreshAdmissionAuthority>(
    authority: &A,
    mut admitted: AdmittedSession,
    actor: ExactActorRef,
    direction: StepDirection,
) -> Result<StepOutcome, &'static str> {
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
            route::StepAction::Dispatch(Dispatch::Step(outcome, _)) => return Ok(outcome),
            route::StepAction::Wait(due) => tokio::time::sleep_until(due).await,
            _ => return Err("step router did not dispatch"),
        }
    }
}

#[cfg(feature = "qualification-cast-evidence")]
fn qualification_frame_timestamp(session: &ServeState, sequence: u64) {
    let session_id = crate::gameplay_transport::format_connection_trace(
        *session.admitted.game_session_id.as_bytes(),
    );
    operator_event(&format!("c18a_server_frame session={session_id} sequence={sequence}"));
}
