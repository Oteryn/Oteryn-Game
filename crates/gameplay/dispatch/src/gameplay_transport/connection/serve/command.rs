//! Decode, reserve and execute one command before producing its ordered output.
use crate::gameplay_transport::{ReceiptOutcome, ReceiptReadFailure, WriteState};

use super::*;
use crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1;
use crate::gameplay_transport::connection::routing::DecidedRoute as _;
use crate::gameplay_transport::{
    forge_world_open::selected as forge_world_open_selected, hotkey_equip::RejectionStage,
    item_use::from_memory::StoredItems,
};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::{
    ClientCommandView,
    chat::COMMAND_TYPE_CHAT_INTENT,
    forge_world_open::{COMMAND_TYPE_FORGE_WORLD_OPEN, Request as ForgeWorldOpenRequest},
    item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
};
use std::cell::Cell;
use std::fmt::Display;

tokio::task_local! {
    static DISCONNECT_COMMAND: Cell<Option<(u64, tokio::time::Instant)>>;
}

pub(super) fn disconnected(source: &'static str, error: impl Display) -> ServeEnd {
    // Shared refresh and write paths also run between commands. Only label failures
    // belonging to the command future, even if Tokio moves it to another thread.
    if let Ok(Some((command_id, started))) = DISCONNECT_COMMAND.try_with(Cell::get) {
        let error = error.to_string();
        // Keep only the kind of a typed error, without its arguments or message.
        let kind = error
            .split(['(', '{', ' '])
            .next()
            .filter(|kind| !kind.is_empty());
        operator_event(&format!(
            "event=serve_disconnect source={source} command_id={command_id} elapsed_ms={} error={}",
            started.elapsed().as_millis(),
            kind.unwrap_or("error"),
        ));
        return ServeEnd::CommandFailure(CommandFailure {
            stage: source,
            kind: kind.unwrap_or("error").to_owned(),
        });
    }
    ServeEnd::Disconnected
}

/// Names the cause of a logout that ended before its owner saw it. The client only learns that
/// it can try again.
pub(super) fn note_unserved_logout(command: ClientCommandView<'_>, stage: &'static str) {
    if command.command_type == oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
        && crate::gameplay_transport::current_write().is_not_issued()
    {
        operator_event(&format!("event=logout_busy stage={stage}"));
    }
}

/// [`disconnected`] for the House loop, which runs its commands outside the command future: it
/// names the source there as well.
pub(super) fn house_disconnected(source: &'static str, error: impl Display) -> ServeEnd {
    let end = disconnected(source, error);
    if matches!(end, ServeEnd::Disconnected) {
        operator_event(&format!(
            "event=serve_disconnect source={source} command_id=none elapsed_ms=none error=none"
        ));
    }
    end
}

pub(super) struct CommandOutcome {
    #[cfg(feature = "qualification-clock")]
    pub(super) logout_release: Option<tokio::time::Instant>,
    pub(super) second_logout: bool,
    pub(super) lost_while_logging_out: bool,
    pub(super) npc_relocation: Option<WorldSpatialObservation>,
    pub(super) training_logged_out: bool,
    pub(super) refresh_capacity: bool,
}

pub(super) fn item_receipt(command_type: u32) -> bool {
    matches!(
        command_type,
        COMMAND_TYPE_ITEM_MOVE_INTENT
            | oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP
    )
}

pub(super) fn store_prewrite_command(command_type: u32) -> bool {
    routing::store::handles_command(command_type)
        || command_type
            == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION
}

/// A Store read can park after dispatch has entered, without issuing a write.
pub(super) fn retain_store_read_refusal(
    commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    write: WriteState,
) {
    if store_prewrite_command(command.command_type)
        && matches!(
            write,
            WriteState::NotIssued
                | WriteState::ReceiptReadFailed(
                    ReceiptReadFailure::Unavailable
                        | ReceiptReadFailure::Deadline
                        | ReceiptReadFailure::RetrySql
                )
        )
        && !commands.requires_receipt(command.command_id)
    {
        let _ = commands.cancel_undispatched(
            command.command_id,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            true,
            &super::wake_exit::store_read_refusal_payload(admitted, command.command_type, write),
        );
    }
}

impl BufferedStep {
    /// A mechanic's prewrite read refused checkout after entering dispatch.
    /// The parked original never issued a write and can be refused on EOF.
    pub(super) fn retain_prewrite_refusal(
        &self,
        commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
        admitted: &AdmittedSession,
        sequence: u64,
    ) {
        if !self.eof_recovery || !self.write.is_not_issued() {
            return;
        }
        let generation = admitted.continuity.connection_generation;
        let Ok(command) = decode_wire_envelope(&self.frame)
            .and_then(|envelope| envelope.client_command(generation))
        else {
            return;
        };
        use oteryn_protocol_oteryn::{
            imbuement::COMMAND_TYPE_IMBUEMENT, world_object::COMMAND_TYPE_USE_INTENT,
        };
        const COMMAND_TYPE_MAIL: u32 = oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL as u32;
        let typed_prewrite_command = command.command_type == COMMAND_TYPE_IMBUEMENT
            || command.command_type == COMMAND_TYPE_USE_INTENT
            || command.command_type == COMMAND_TYPE_MAIL;
        if !typed_prewrite_command || commands.requires_receipt(command.command_id) {
            return;
        }
        if let Some((status, payload)) = wake_exit::discarded_guard_refusal(
            admitted.continuity.selected_capabilities,
            command.command_type,
            None,
        ) {
            let _ = commands.cancel_undispatched(
                command.command_id,
                generation,
                sequence,
                status == CommandStatus::Rejected,
                &payload,
            );
        }
    }

    pub(super) fn retain_store_read_refusal(
        &self,
        commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
        admitted: &AdmittedSession,
    ) {
        if let Ok(command) = decode_wire_envelope(&self.frame)
            .and_then(|envelope| envelope.client_command(admitted.continuity.connection_generation))
        {
            retain_store_read_refusal(commands, admitted, command, self.write);
        }
    }
}

pub(super) fn fresh_read_refusal(command_type: u32) -> bool {
    store_prewrite_command(command_type)
        || crate::gameplay_transport::item_forge::is_command(command_type)
        || matches!(
            command_type,
            oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT
                | oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_ROW_ACTION
                | oteryn_protocol_oteryn::house_rotation::COMMAND
                | oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
        )
}

#[allow(
    clippy::too_many_arguments,
    reason = "the parked step carries the frame, its timing, the holder ticket and the busy proof"
)]
pub(super) fn park_retry(
    commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    frame: Vec<u8>,
    generation: u64,
    received_at: tokio::time::Instant,
    deadline: tokio::time::Instant,
    mut admission: FrameAdmission,
    mut holder_waiter: Option<crate::durability::HolderWaiter>,
    write: crate::gameplay_transport::WriteState,
    root: Option<&crate::durability::DurabilityRoot>,
    _busy: crate::gameplay_transport::HolderBusy,
) -> Result<BufferedStep, ServeEnd> {
    let command = decode_wire_envelope(&frame)
        .and_then(|envelope| envelope.client_command(generation))
        .map_err(|_| ServeEnd::Disconnected)?;
    let buffered_step =
        write.is_not_issued() && command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
    if buffered_step {
        commands
            .buffer_step(command)
            .ok_or(ServeEnd::Disconnected)?;
    }
    let command_type = command.command_type;
    if write.has_issued_write()
        && admission.issued_recovery_deadline.is_none()
        && (item_receipt(command_type)
            || crate::durability::command_replay::ReceiptKey::covers(command_type)
            || super::stash_recovery::covers(command_type))
    {
        admission.issued_recovery_deadline =
            Some(tokio::time::Instant::now() + crate::gameplay_transport::COMMAND_HOLDER_WINDOW);
        // The old ticket carries the live cutoff. Reparks in recovery keep the new ticket.
        drop(holder_waiter.take());
    }
    if holder_waiter.is_none() {
        let holder_deadline = admission.parked_receipt_deadline().unwrap_or(deadline);
        holder_waiter = root.and_then(|root| root.holder_waiter_by(holder_deadline));
    }
    #[cfg(test)]
    {
        use crate::gameplay_transport::{ROPE_HOLDER_REGISTRATIONS, RopeHolderRegistration};
        let _ = ROPE_HOLDER_REGISTRATIONS.try_with(|registrations| {
            let _ = registrations.send(RopeHolderRegistration::Command);
        });
    }
    let eof_recovery = buffered_step
        || (write.is_not_issued()
            && (commands.has_buffered_guard(command.command_id, command.command_type)
                || commands.buffer_guard(command)
                || crate::gameplay_transport::command_write::prewrite_checkout_parked()));
    Ok(BufferedStep {
        frame,
        due: tokio::time::Instant::now() + crate::gameplay_transport::HOLDER_RETRY_FLOOR,
        received_at,
        deadline,
        holder_waiter,
        write,
        admission: Box::new(admission),
        paced: false,
        eof_recovery,
    })
}

#[cfg(test)]
pub(super) async fn execute<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    input: inbound::Input,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    execute_after_probe(stream, authority, session, input, None).await
}

fn receipt_selected(session: &ServeState, command_type: u32) -> bool {
    crate::durability::command_replay::ReceiptKey::covers(command_type)
        && session.selected_capabilities.command_selected(command_type)
}

pub(super) struct ReceiptProbe {
    pub(super) outcome: routing::receipt::Replay,
    deadline: tokio::time::Instant,
    activity_at: tokio::time::Instant,
}

pub(super) async fn probe_receipt(
    authority: &impl FreshAdmissionAuthority,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> ReceiptProbe {
    let activity_at = authority.gameplay_idle_now();
    let deadline = tokio::time::Instant::now() + crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
    let outcome = routing::receipt::replay(authority, admitted, command, deadline).await;
    ReceiptProbe {
        outcome,
        deadline,
        activity_at,
    }
}

pub(super) async fn admit_frame(
    authority: &impl FreshAdmissionAuthority,
    integrity: &mut integrity::Integrity,
    parked: Option<FrameAdmission>,
    probe: Option<&ReceiptProbe>,
) -> FrameAdmission {
    if let Some(admission) = parked {
        return admission;
    }
    // Charge every network command once, including retained replays.
    let activity_at =
        probe.map_or_else(|| authority.gameplay_idle_now(), |probe| probe.activity_at);
    let limited = integrity.admit().await;
    let receipt_deadline = probe.map_or_else(
        || tokio::time::Instant::now() + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        |probe| probe.deadline,
    );
    FrameAdmission::new(activity_at, receipt_deadline, limited)
}

pub(super) async fn selected_for_controller(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command: ClientCommandView<'_>,
) -> Result<bool, ServeEnd> {
    let selected = admitted
        .continuity
        .selected_capabilities
        .command_selected(command.command_type);
    use oteryn_protocol_oteryn::cyclopedia_character as cyclopedia;
    if selected
        && admitted.controller.is_some()
        && admitted.item_fence.is_none()
        && matches!(
            command.command_type,
            cyclopedia::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
                | cyclopedia::COMMAND_TYPE_CYCLOPEDIA_BADGES
                | cyclopedia::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER
                | cyclopedia::blessings_dialog::COMMAND_TYPE_BLESSINGS_HOLDINGS
        )
    {
        return Err(ServeEnd::ControlLost("cyclopedia_character_fence_missing"));
    }
    if !Box::pin(authority.command_controller_current(admitted)).await {
        return Err(ServeEnd::ControlLost("command_controller_stale"));
    }
    Ok(selected)
}

/// A deferred reader may classify an older ordinal without reserving a successor.
pub(super) async fn consume_duplicate(
    stream: &mut (impl AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    command: ClientCommandView<'_>,
) -> Result<bool, ServeEnd> {
    if command.command_id >= session.commands.next_command_id() {
        return Ok(false);
    }
    selected_for_controller(authority, session.admitted, command).await?;
    session.integrity.admit().await;
    begin_command(stream, authority, session, command, false)
        .await
        .map(|execute| !execute)
}

pub(super) async fn terminal_use_on_read_failure(
    authority: &impl FreshAdmissionAuthority,
    selected: SelectedCapabilities,
    command: ClientCommandView<'_>,
    item_view: Option<&SessionItemView>,
    containers: Option<&ContainerViewState>,
    map: Option<&SessionMapView>,
) -> bool {
    use oteryn_protocol_oteryn::world_object::{
        COMMAND_TYPE_USE_INTENT, UseTarget, decode_use_intent_target,
    };

    if command.command_type != COMMAND_TYPE_USE_INTENT {
        return false;
    }
    let Ok(intent) = decode_use_intent_target(&selected.to_vec(), command.payload) else {
        return false;
    };
    let definition = match intent.target {
        UseTarget::ItemByDefinition(definition) => Some(definition),
        UseTarget::Item(handle) => item_view.and_then(|view| {
            let key = view.resolve(handle)?;
            view.projected_definition(key)
                .or_else(|| containers?.projected_definition(key))
                .or_else(|| map?.projected_definition(handle))
        }),
        UseTarget::WorldObject(target) => {
            map.and_then(|map| map.projected_object_definition(&target))
        }
    };
    match definition {
        Some(definition) => {
            authority
                .use_receipt_read_failure_is_terminal(definition)
                .await
        }
        None => false,
    }
}

async fn begin_command(
    stream: &mut (impl AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    command: ClientCommandView<'_>,
    buffered_original: bool,
) -> Result<bool, ServeEnd> {
    match session.commands.begin_command(
        command,
        &session.admitted,
        session.sequence,
        buffered_original,
    ) {
        Err((error, expected)) => {
            crate::gameplay_transport::tcp_tls::record_protocol_failure(&error);
            let _ = match encode_command_protocol_error(
                error,
                session.generation,
                command.command_id,
                expected,
            ) {
                Ok(frame) => write_frame(stream, &frame).await,
                Err(_) => Ok(()),
            };
            Err(ServeEnd::Closed(error))
        }
        Ok(crate::gameplay_transport::session_ingress::CommandAction::ReplayControl(frame)) => {
            write_frame(stream, &frame)
                .await
                .map_err(|_| ServeEnd::Disconnected)?;
            session.map_resync_pending = true;
            Ok(false)
        }
        Ok(crate::gameplay_transport::session_ingress::CommandAction::Replay(frame, binding)) => {
            session.admitted.continuity.server_sequence = session.sequence;
            let result = Box::pin(outbound::replay(
                stream,
                authority,
                &mut session.admitted,
                command,
                frame,
                &binding,
                routing::item_look::LookViews {
                    items: session.item_view.as_ref(),
                    visibility: session.visibility.as_ref(),
                },
            ))
            .await;
            session.sequence = session.admitted.continuity.server_sequence;
            result.map(|()| false)
        }
        Ok(crate::gameplay_transport::session_ingress::CommandAction::Pending) => Ok(false),
        Ok(crate::gameplay_transport::session_ingress::CommandAction::Execute) => Ok(true),
    }
}

pub(super) async fn refuse_unselected(
    stream: &mut (impl AsyncWrite + Unpin),
    admitted: &mut AdmittedSession,
    commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    command: ClientCommandView<'_>,
) -> Result<(), ServeEnd> {
    let (status, payload) = if command.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN {
        (
            CommandStatus::Accepted,
            oteryn_protocol_oteryn::forge_world_open::Status::Unavailable
                .encode()
                .to_vec(),
        )
    } else {
        wake_exit::discarded_guard_refusal(
            admitted.continuity.selected_capabilities,
            command.command_type,
            None,
        )
        .ok_or(ServeEnd::Disconnected)?
    };
    outbound::reject_parked_or_unavailable(
        stream,
        admitted,
        commands,
        command.command_id,
        &payload,
        status,
    )
    .await
}

pub(super) async fn probe_ready_frame(
    authority: &impl FreshAdmissionAuthority,
    session: &ServeState,
    frame: &[u8],
) -> Option<ReceiptProbe> {
    if session.buffered.is_some()
        || !matches!(
            command_session_matches(frame, session.admitted, session.require_session_binding),
            Ok(true)
        )
    {
        return None;
    }
    let command = decode_wire_envelope(frame)
        .ok()?
        .client_command(session.generation)
        .ok()?;
    if command.command_id != session.commands.next_command_id()
        || !receipt_selected(session, command.command_type)
        || !matches!(
            selected_for_controller(authority, session.admitted, command).await,
            Ok(true)
        )
    {
        return None;
    }
    Some(probe_receipt(authority, &session.admitted, command).await)
}

/// Drops the session's stored-value copies when one of its commands ends, on every way out.
struct DropOwnerCopies<'a, A: FreshAdmissionAuthority> {
    authority: &'a A,
    session: crate::foundation::GameSessionId,
}

impl<A: FreshAdmissionAuthority> Drop for DropOwnerCopies<'_, A> {
    fn drop(&mut self) {
        self.authority.drop_owner_copies(self.session);
    }
}

pub(super) async fn execute_after_probe<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    input: inbound::Input,
    replayed: Option<ReceiptProbe>,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let write = input.write;
    let parked = matches!(input.park, Some(ParkWake::Turn));
    let sql_retry_until = input
        .admission
        .as_deref()
        .and_then(FrameAdmission::parked_receipt_deadline)
        .unwrap_or_else(|| {
            if parked {
                input.deadline
            } else {
                input.dispatched_at + crate::gameplay_transport::COMMAND_HOLDER_WINDOW
            }
        });
    let session_id = session.admitted.game_session_id;
    let command = decode_wire_envelope(&input.frame)
        .and_then(|envelope| envelope.client_command(session.generation))
        .ok();
    // Any command may write what a step reads, but for a plain step and those that change
    // runtime state only. This one place covers every write a command makes for its own
    // Character; other writers drop the copy themselves.
    let _copies = command
        .is_some_and(|command| {
            !matches!(
                command.command_type,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                    | wire::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
                    | wire::attack::COMMAND_TYPE_FIGHT_MODES_INTENT
                    | wire::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT
                    | wire::player_typing::COMMAND_TYPE_PLAYER_TYPING
            )
        })
        .then(|| DropOwnerCopies {
            authority,
            session: session_id,
        });
    let identity = command.and_then(|command| {
        crate::gameplay_transport::PendingCommand::from_wire(session_id, command)
    });
    // A woken action that can walk scopes issuance to its initial attempt.
    // Autonomous steps and the eventual arrival attempt use their own windows.
    let scopes_entire_command =
        parked && command.is_none_or(|command| autowalk::target(session, command).is_none());
    let execute = async {
        let issued = crate::gameplay_transport::with_command_write(
            write,
            crate::gameplay_transport::SQL_RETRY_UNTIL.scope(
                sql_retry_until,
                start_execute_inner(stream, authority, session, input, replayed),
            ),
        );
        match identity {
            Some(identity) => {
                crate::gameplay_transport::with_command_identity(identity, issued)
                    .await
                    .0
            }
            None => issued.await.0,
        }
    };
    let result = if scopes_entire_command && !write.has_issued_write() {
        crate::durability::with_pass_issuance_deadline(sql_retry_until, execute).await
    } else {
        execute.await
    };
    match result {
        Err(ServeEnd::CommandFailure(failure)) => {
            session.command_failure = Some(failure);
            Err(ServeEnd::Disconnected)
        }
        result => result,
    }
}

async fn with_issuance_deadline<F: Future>(
    deadline: Option<tokio::time::Instant>,
    work: F,
) -> F::Output {
    if let Some(deadline) = deadline {
        crate::durability::with_pass_issuance_deadline(deadline, work).await
    } else {
        work.await
    }
}

// Drop the construction frame before polling the future that owns the
// pre-dispatch hooks and command execution.
#[inline(never)]
fn start_execute_inner<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    input: inbound::Input,
    replayed: Option<ReceiptProbe>,
) -> std::pin::Pin<Box<impl Future<Output = Result<(), ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(DISCONNECT_COMMAND.scope(
        Cell::new(None),
        execute_inner(stream, authority, session, input, replayed),
    ))
}

// Construct the generated route off the command poll frame and pass only
// its pointer through the task-local holder retry scope.
#[inline(never)]
fn start_route<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'a>,
    outcome: &'a mut CommandOutcome,
    holder_deadline: Option<tokio::time::Instant>,
) -> std::pin::Pin<Box<impl Future<Output = Result<Dispatch, ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(routing::receipt::after_probe(
        session.admitted.game_session_id,
        command,
        Box::pin(async move {
            if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
                && let Some(view) = session.item_view.as_mut()
                && let Ok(oteryn_protocol_oteryn::world_object::UseIntent {
                    target: oteryn_protocol_oteryn::world_object::UseTarget::Item(handle),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: None,
                }) = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                    &session.admitted.continuity.selected_capabilities.to_vec(),
                    command.payload,
                )
            {
                view.remember_plain_use(command.command_id, handle);
            }
            session
                .commands
                .track_reply_receipt(session.admitted.game_session_id, command);
            let selected = session.selected_capabilities;
            if !answers_from_memory(command.command_type)
                && !looks_past_memory(command, &selected)
                && authority.before_stored_items(session.admitted).await == StoredItems::Behind
            {
                // The save of earlier actions is late: the database is busy, and nothing ran.
                note_unserved_logout(command, "stored_items");
                let refused = integrity::refusal(&selected, command.command_type);
                return Ok(busy_after_expiry(
                    selected,
                    command,
                    crate::gameplay_transport::current_write(),
                    refused,
                ));
            }
            let route = crate::durability::track_holder_use(async {
                let entered = crate::gameplay_transport::current_write();
                let dispatch = route::execute(stream, authority, session, command, outcome).await;
                // An owner that settled this command itself keeps its answer.
                let settled = matches!(&dispatch, Ok(Dispatch::Use(use_outcome))
                    if session.commands.has_proven_item_use(command, use_outcome.disposition));
                let dispatch = if settled {
                    if matches!(&dispatch, Ok(Dispatch::Use(use_outcome))
                        if use_outcome.disposition
                            == oteryn_protocol_oteryn::world_object::UseDisposition::Committed)
                    {
                        oteryn_gameplay_dispatch_core::gameplay_transport::forget_parking();
                    }
                    dispatch
                } else {
                    park_refused_route(command, &selected, entered, dispatch)
                };
                log_unresolved_attempt(command, &dispatch);
                dispatch
            });
            let dispatch = if let Some(deadline) = holder_deadline {
                crate::durability::with_pass_issuance_deadline(
                    deadline,
                    crate::durability::with_holder_deadline(deadline, route),
                )
                .await
            } else {
                route.await
            };
            if let Some(view) = session.item_view.as_ref() {
                session.admitted.continuity.item_view.last_plain_use =
                    view.continuity().last_plain_use;
            }
            match dispatch? {
                Dispatch::Retry(busy) => {
                    crate::gameplay_transport::park_command(busy);
                    Ok(Dispatch::Interrupted(
                        crate::gameplay_transport::current_write(),
                    ))
                }
                dispatch => Ok(dispatch),
            }
        }),
    ))
}

/// Commands that no stored item decides, or that save the actions before them themselves: USE,
/// the item move, the equipment hotkey, Quick Loot, a look and an open container. The last two
/// only read. They show what memory knows, wait for the save when they need more, and leave the
/// copy in memory as it is.
/// The rest neither reads nor writes a stored item: riding, VIP lists, status, map marks, console
/// chat, raids, party skulls, the sanction record and the highscores.
/// Before every other command the actions of the session are saved, so an owner that reads and
/// writes the database never meets rows that are behind what the player was shown. Without a list
/// of the Channel that costs nothing.
///
/// A step and a cast stay here although some of them write items (a step trigger, a rune):
/// waiting would stop movement and healing. Such a write cannot take what an unsaved action used:
/// the action's own transaction then finds other rows, is refused, and the session loads again.
fn answers_from_memory(command_type: u32) -> bool {
    matches!(
        command_type,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            | wire::world_object::COMMAND_TYPE_USE_INTENT
            | COMMAND_TYPE_ITEM_MOVE_INTENT
            | wire::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP
            | wire::quick_loot::COMMAND_TYPE_QUICK_LOOT
            | wire::quick_loot::COMMAND_TYPE_QUICK_LOOT_V2
            | wire::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT
            | wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT
            | wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_SEEK
            | wire::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
            | wire::actor_spell_v2::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2
            | wire::actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING
            | wire::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
            | wire::attack::COMMAND_TYPE_FIGHT_MODES_INTENT
            | wire::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT
            | wire::target_move::COMMAND_TYPE_TARGET_MOVE_INTENT
            | wire::target_move::COMMAND_TYPE_FOLLOW_STATE
            | wire::player_typing::COMMAND_TYPE_PLAYER_TYPING
            | wire::action_bar_cooldowns::COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY
            | wire::battle_metadata::COMMAND_TYPE_BATTLE_METADATA_QUERY
            | wire::condition_status::COMMAND_TYPE_CONDITION_STATUS_QUERY
            | wire::potion_durations::COMMAND_TYPE_POTION_DURATIONS_QUERY
            | wire::skill_progress::COMMAND_TYPE_SKILL_PROGRESS_QUERY
            | wire::actor_motion::COMMAND_TYPE_MOUNT
            | wire::vip::COMMAND_TYPE_VIP_LIST
            | wire::vip::COMMAND_TYPE_VIP_CONSENT
            | wire::vip::COMMAND_TYPE_VIP_QUERY
            | wire::zones_nologout::COMMAND_TYPE_PLAYER_STATUS_QUERY
            | wire::personal_map_marks::COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY
            | wire::chat::console::COMMAND
            | wire::raid_schedule::COMMAND_TYPE_RAID_SCHEDULE_QUERY
            | wire::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY
            | wire::sanction_record::COMMAND_TYPE_SANCTION_RECORD_QUERY
            | wire::highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1
            | wire::highscores_catalogue::COMMAND_CATALOGUE
            | wire::highscores_catalogue::COMMAND_QUERY
            | wire::highscores_catalogue::COMMAND_BATTLEYE_CATALOGUE
    )
}

/// A look at rows that no action in memory changes, so it waits for no save: Market offers and
/// depots, the balances and the ledger of a Guild bank, the offers of an NPC shop, the Store, the
/// Forge history, and the lists, the access lists and the move-out notices of Houses.
/// An old Store purchase that opening the Store completes waits for the save itself.
fn looks_past_memory(command: ClientCommandView<'_>, selected: &SelectedCapabilities) -> bool {
    match command.command_type {
        wire::market_details::COMMAND_TYPE_MARKET_DETAILS => true,
        wire::market::COMMAND_TYPE_MARKET => wire::market::decode_request(command.payload)
            .is_ok_and(|request| matches!(request.action, 1..=4)),
        wire::guild_bank::COMMAND_TYPE_GUILD_BANK_QUERY
        | wire::store::COMMAND_TYPE_STORE_CATALOGUE_PAGE
        | wire::store::COMMAND_TYPE_STORE_HISTORY_PAGE
        | wire::store::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE
        | wire::store::browse::COMMAND_TYPE
        | wire::store::browse::COMMAND_TYPE_RECENT
        | wire::store::browse::COMMAND_TYPE_BANNERS
        | wire::house::COMMAND_TYPE_HOUSE_QUERY
        | wire::house::COMMAND_TYPE_HOUSE_AUCTION_LIST
        | wire::house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
        | wire::party::COMMAND_TYPE_PARTY_QUERY => true,
        COMMAND_TYPE_CHAT_INTENT => chat_needs_no_item(command.payload),
        wire::npc_shop::COMMAND_TYPE_NPC_SHOP => looks_at_npc_shop(command, selected),
        wire::item_forge::COMMAND_TYPE_ITEM_FORGE => {
            wire::item_forge::Request::decode(command.payload).is_some_and(|request| {
                request.operation == wire::item_forge::Operation::QueryHistory
            })
        }
        _ => false,
    }
}

/// Chat that only a player or a channel hears. A plain `Say` may greet an NPC, whose answer reads
/// carried items, so it waits; so does a payload that does not decode.
fn chat_needs_no_item(payload: &[u8]) -> bool {
    wire::chat::guild_guest::is_extension(payload)
        || wire::chat::decode_chat_intent(payload).is_ok_and(|intent| {
            !matches!(
                intent,
                wire::chat::ChatIntent::Say {
                    mode: wire::chat::ChatSpeechMode::Say,
                    ..
                }
            )
        })
}

fn looks_at_npc_shop(command: ClientCommandView<'_>, selected: &SelectedCapabilities) -> bool {
    wire::npc_shop::decode_npc_shop_intent_for(
        command.payload,
        selected.contains(wire::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1),
    )
    .is_ok_and(|(intent, _)| intent.action == wire::npc_shop::NpcShopAction::Look)
}

/// An owner that found the holder busy has no result to report, which used to end the connection
/// although nothing was wrong with the command. Such an attempt is parked and repeated like every
/// other busy command, within the command's unchanged deadline. The same holds for an owner that
/// turned the busy holder into a rejection without a reason. A read may repeat whatever it read
/// before. Any other command repeats only if each earlier pass of the attempt ended as a read, so
/// it issued nothing.
///
/// `entered` is the state the attempt began with. A failed read that this attempt recorded itself
/// is void once the attempt is known to have issued nothing; one from before stays.
fn park_refused_route(
    command: ClientCommandView<'_>,
    selected: &SelectedCapabilities,
    entered: WriteState,
    dispatch: Result<Dispatch, ServeEnd>,
) -> Result<Dispatch, ServeEnd> {
    let item_use =
        command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
    let read_failed_here = entered.is_not_issued()
        && matches!(
            crate::gameplay_transport::current_write(),
            WriteState::ReceiptReadFailed(_)
        );
    let unexplained = match &dispatch {
        Err(ServeEnd::Disconnected)
        | Ok(Dispatch::Appearance(None) | Dispatch::House(None) | Dispatch::Vip(None)) => true,
        Ok(Dispatch::Reply(crate::foundation::CommandStatus::Rejected, reason)) => {
            reason.is_empty()
        }
        Ok(Dispatch::Highscores(
            crate::gameplay_transport::highscores::HighscoresReply::Rejected,
        )) => true,
        // A view that could not be read is `STALE`, and so is one that is gone.
        Ok(Dispatch::ContainerView(wire::container_tree::ContainerViewOutcome::Stale, None)) => {
            true
        }
        // An owner reports a refused lane or read as a receipt it could not read, and the legacy
        // USE owners report every failure as a write that may have been issued. The checks below
        // decide that from the passes this attempt really made.
        Ok(Dispatch::Interrupted(WriteState::ReceiptReadFailed(
            crate::gameplay_transport::ReceiptReadFailure::Unavailable,
        ))) => true,
        Ok(Dispatch::Interrupted(WriteState::IssuedUnknown(_))) => item_use,
        Ok(dispatch) if rejected_without_reason(dispatch) => true,
        // The serve loop would replace this answer of an owner that could not read.
        Ok(Dispatch::Use(_)) => item_use && read_failed_here,
        // A STEP parks its own busy holder and carries a typed result for every other refusal.
        Ok(Dispatch::Unregistered) => command.command_type != COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        _ => false,
    };
    if !unexplained
        || !repeats_after_refused_checkout(command.command_type)
        || !(crate::gameplay_transport::current_write().is_not_issued() || read_failed_here)
    {
        return dispatch;
    }
    match crate::durability::checkout_refusal_ended_attempt(is_read_request(command, selected)) {
        Some(busy) => {
            if read_failed_here {
                crate::gameplay_transport::command_write::forget_failed_read();
            }
            Ok(Dispatch::Retry(busy))
        }
        // The legacy USE owners report every failure as a write that may have been issued. An
        // attempt that only read has issued none, so it is refused and the player stays connected.
        None if item_use
            && matches!(
                dispatch,
                Ok(Dispatch::Interrupted(WriteState::IssuedUnknown(_)))
            )
            && crate::durability::attempt_only_read() =>
        {
            Ok(Dispatch::Use(UseOutcome::rejected()))
        }
        None => dispatch,
    }
}

/// The plain refusal of a USE or an item move: it names no rule the player broke, so a read that
/// gave up on the busy holder looks the same.
fn rejected_without_reason(dispatch: &Dispatch) -> bool {
    match dispatch {
        Dispatch::ItemMove(outcome, deltas, None) => {
            *outcome == wire::item_view::ItemMoveOutcome::Rejected && deltas.is_empty()
        }
        Dispatch::Use(outcome) => {
            outcome.disposition == wire::world_object::UseDisposition::Rejected
                && outcome.refusal_detail.is_none()
                && outcome.committed.is_none()
                && outcome.reward_granted.is_none()
                && outcome.earned == EarnedNotice::NoneEarned
        }
        _ => false,
    }
}

/// An attempt without a result ends its session, and a plain refusal tells the player nothing.
/// Name the passes it made, so the owner that lost the result can be found.
fn log_unresolved_attempt(command: ClientCommandView<'_>, dispatch: &Result<Dispatch, ServeEnd>) {
    let state = match dispatch {
        Err(ServeEnd::Disconnected) => "disconnected",
        Err(ServeEnd::CommandRecovery(_)) => "recovery",
        Ok(Dispatch::Interrupted(WriteState::IssuedUnknown(_))) => "issued_unknown",
        Ok(Dispatch::Interrupted(WriteState::ReceiptReadFailed(_))) => "receipt_read_failed",
        Ok(dispatch) if rejected_without_reason(dispatch) => "rejected",
        _ => return,
    };
    let Some(passes) = crate::durability::holder_use_fields() else {
        return;
    };
    operator_event(&format!(
        "event=command_attempt_unresolved command={} command_id={} state={state} {passes}",
        command.command_type, command.command_id,
    ));
}

/// Speech, NPC dialogue and casts change runtime state before their durable pass, and NPC trades
/// keep their own result across holder waits. Their owners park a busy holder themselves.
fn repeats_after_refused_checkout(command_type: u32) -> bool {
    !matches!(
        command_type,
        COMMAND_TYPE_CHAT_INTENT
            | wire::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
            | wire::actor_spell_v2::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2
            | wire::chat::console::COMMAND
            | wire::npc_service::COMMAND_TYPE_NPC_TALK_INTENT
            | wire::npc_service::COMMAND_TYPE_NPC_TRADE_INTENT
            | wire::npc_shop::COMMAND_TYPE_NPC_SHOP
            | wire::player_typing::COMMAND_TYPE_PLAYER_TYPING
    )
}

async fn execute_inner<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    input: inbound::Input,
    replayed: Option<ReceiptProbe>,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let inbound::Input {
        frame,
        arrived_while_buffered,
        buffered_original,
        admission,
        received_at,
        dispatched_at,
        deadline,
        holder_waiter,
        park,
        mut write,
    } = input;
    // Also fence direct/previously buffered dispatch; this is before integrity,
    // command reservation, replay acknowledgement or any owner invocation.
    match command_session_matches(&frame, session.admitted, session.require_session_binding) {
        Ok(false) => return Ok(()),
        Ok(true) => {}
        Err(error) => return Err(close(stream, session.admitted, error).await),
    }
    let command = match decode_wire_envelope(&frame) {
        Err(error) => return Err(close(stream, session.admitted, error).await),
        Ok(envelope) if session.liveness.answers_previous_scope(&envelope) => return Ok(()),
        Ok(envelope) if envelope.connection_generation() != session.generation => {
            return Err(close(
                stream,
                session.admitted,
                FoundationProtocolError::StaleConnectionGeneration,
            )
            .await);
        }
        Ok(envelope) if envelope.message_type() == MessageType::LivenessAck => {
            match envelope.liveness_ack(session.generation).and_then(|ack| {
                session
                    .liveness
                    .ack_applied(authority, &session.admitted, ack)
            }) {
                Ok(()) => return Ok(()),
                Err(error) => return Err(close(stream, session.admitted, error).await),
            }
        }
        Ok(envelope) if envelope.message_type() == MessageType::ResyncRequest => {
            let last_applied = match envelope.resync_request(session.generation) {
                Ok(last_applied) => last_applied,
                Err(error) => return Err(close(stream, session.admitted, error).await),
            };
            if last_applied > session.sequence {
                return Err(close(
                    stream,
                    session.admitted,
                    FoundationProtocolError::MalformedEnvelope,
                )
                .await);
            }
            if !session.map_resync_pending {
                // A retransmitted request has no command or publication effects.
                return Ok(());
            }
            return tokio::time::timeout(
                session.policy.interval,
                Box::pin(super::refresh::resync_map(stream, authority, session)),
            )
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
        }
        Ok(envelope) if envelope.message_type() != MessageType::ClientCommand => {
            return Err(close(
                stream,
                session.admitted,
                FoundationProtocolError::UnknownMessageType,
            )
            .await);
        }
        Ok(envelope) => match envelope.client_command(session.generation) {
            Ok(command) => command,
            Err(error) => return Err(close(stream, session.admitted, error).await),
        },
    };
    let _ = DISCONNECT_COMMAND.try_with(|context| {
        context.set(Some((command.command_id, tokio::time::Instant::now())));
    });
    let mut admission = admit_frame(
        authority,
        &mut session.integrity,
        admission.map(|admission| *admission),
        replayed.as_ref(),
    )
    .await;
    let mut limited = admission.limited;
    let issuance_deadline = (park == Some(ParkWake::Turn) && !write.has_issued_write())
        .then(|| admission.parked_receipt_deadline().unwrap_or(deadline));
    let selected = with_issuance_deadline(
        issuance_deadline,
        selected_for_controller(authority, session.admitted, command),
    )
    .await
    .inspect_err(|_| {
        if buffered_original {
            retain_store_read_refusal(&mut session.commands, &session.admitted, command, write);
        }
    })?;
    let woken = park.is_some();
    admission.holder_turned |= park == Some(ParkWake::Turn);
    let forge_world_open = command.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN;
    let forge_preflight_refusal = forge_world_open
        && (!forge_world_open_selected(&session.admitted.continuity.selected_capabilities)
            || ForgeWorldOpenRequest::decode(command.payload).is_none());
    let selected_hotkey =
        command.command_type == oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;
    let window = if matches!(
        command.command_type,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            | oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
            | oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
    ) {
        crate::durability::ROOT_RECOVERY_WINDOW
    } else {
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW
    };
    let execution_deadline = if admission.receipt_pending {
        admission.receipt_deadline
    } else if matches!(park, Some(ParkWake::Turn | ParkWake::Expired)) {
        admission.execution_deadline.unwrap_or(deadline)
    } else if woken {
        dispatched_at + window
    } else {
        // A first command can make its initial checked attempt after waiting
        // behind another frame.
        tokio::time::Instant::now() + window
    };
    admission.execution_deadline = Some(execution_deadline);
    let holder_deadline = (park == Some(ParkWake::Turn)).then_some(execution_deadline);
    let recovering = buffered_original && write.has_issued_write();
    let recovery_deadline = admission.recovery_turn(park);
    let issued_item = recovery_deadline.is_some() && selected && item_receipt(command.command_type);
    let permit_deadline = recovery_deadline.unwrap_or(execution_deadline);
    let new_command = command.command_id == session.commands.next_command_id();
    let receipt = if !selected {
        None
    } else if recovering {
        if let Some(deadline) = recovery_deadline {
            Some(
                super::stash_recovery::probe_issued(
                    authority,
                    &session.admitted,
                    command,
                    deadline,
                )
                .await,
            )
        } else {
            None
        }
    } else if (!new_command && !buffered_original) || forge_preflight_refusal {
        None
    } else {
        Some(match replayed {
            Some(probe) => probe.outcome,
            None if park == Some(ParkWake::Expired) && write.is_not_issued() => {
                Ok(ReceiptOutcome::not_issued())
            }
            None => {
                with_issuance_deadline(
                    issuance_deadline,
                    routing::receipt::replay(
                        authority,
                        &session.admitted,
                        command,
                        admission.receipt_deadline,
                    ),
                )
                .await
            }
        })
    };
    // A new ordinal with an unreadable receipt stays available for retry, unless this
    // mechanic defines a sequenced pre-write read refusal or the USE source is covered.
    if !woken
        && !fresh_read_refusal(command.command_type)
        && matches!(receipt, Some(Ok(ReceiptOutcome::ReceiptReadFailed(_))))
        && !terminal_use_on_read_failure(
            authority,
            session.selected_capabilities,
            command,
            session.item_view.as_ref(),
            session.container_views.as_ref(),
            session.world_map.as_ref(),
        )
        .await
    {
        return Err(disconnected(
            "command.execute.receipt_read",
            "ReceiptReadFailed",
        ));
    }
    if !begin_command(stream, authority, session, command, buffered_original).await? {
        return Ok(());
    }
    if !selected {
        let result = refuse_unselected(
            stream,
            &mut session.admitted,
            &mut session.commands,
            command,
        )
        .await;
        session.sequence = session.admitted.continuity.server_sequence;
        return result;
    }
    limited |= park == Some(ParkWake::Expired);
    session.admitted.continuity.next_command_id = session.commands.next_command_id();
    if command.command_type == COMMAND_TYPE_CHAT_INTENT {
        session
            .commands
            .mark_chat(command.command_id)
            .ok_or(ServeEnd::Disconnected)?;
    }
    let replayed = match receipt {
        Some(Ok(receipt)) => receipt.route_if_not_issued(&mut write),
        Some(Err(busy)) if park != Some(ParkWake::Expired) => {
            admission.receipt_pending |= write.is_not_issued();
            if write.is_not_issued() {
                session.commands.buffer_guard(command);
            }
            session.buffered = Some(park_retry(
                &mut session.commands,
                frame,
                session.generation,
                received_at,
                deadline,
                admission,
                holder_waiter,
                write,
                authority.item_move_holder_root(),
                busy,
            )?);
            return Ok(());
        }
        Some(Err(_)) => Some(Dispatch::Interrupted(WriteState::ReceiptReadFailed(
            ReceiptReadFailure::Deadline,
        ))),
        None => None,
    };
    admission.receipt_pending = false;
    #[cfg(test)]
    let replayed =
        super::wake_exit_matrix::probe(authority, &session.admitted, command).or(replayed);
    if let Some(dispatch) = replayed {
        let mut dispatch = wake_exit::finish(
            &session.admitted,
            command,
            dispatch,
            write,
            session.item_view.as_mut(),
            Some(&session.commands),
        )?;
        let result = result::encode(session, command, &mut dispatch)?;
        session.sequence = result::next_sequence(session)?;
        session.admitted.continuity.server_sequence = session.sequence;
        session
            .commands
            .terminalize_with(command.command_id, &result, || {
                authority
                    .player_trade_terminalized(session.admitted.game_session_id, command.command_id)
            })
            .ok_or(ServeEnd::Disconnected)?;
        session.admitted.continuity.next_command_id = session.commands.next_command_id();
        outbound::write_frame(stream, &result)
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
        if let Dispatch::Stash(reply) = dispatch {
            session.stash_rows = None;
            outbound::stash_delta(stream, session, &reply).await?;
        }
        return Ok(());
    }
    if recovering && !issued_item {
        note_unserved_logout(command, "receipt_recovery");
        let dispatch = wake_exit::resolve(
            &session.admitted,
            command,
            write,
            false,
            session.item_view.as_mut(),
        )?;
        return finish_unavailable(stream, authority, session, command, dispatch).await;
    }
    if forge_preflight_refusal {
        let dispatch = wake_exit::resolve(
            &session.admitted,
            command,
            write,
            false,
            session.item_view.as_mut(),
        )?;
        return finish_unavailable(stream, authority, session, command, dispatch).await;
    }
    let mut wake_permit = None;
    if woken && (!limited || issued_item) {
        match crate::gameplay_transport::within_operation(
            permit_deadline,
            with_issuance_deadline(
                issuance_deadline,
                Box::pin(authority.enter_input(session.admitted.game_session_id)),
            ),
        )
        .await
        {
            Ok(Some(permit)) if tokio::time::Instant::now() < permit_deadline => {
                wake_permit = Some(permit);
            }
            _ => limited = true,
        }
    }
    if limited && (!issued_item || wake_permit.is_none()) {
        if selected_hotkey {
            RejectionStage::Throttled.log(command.command_id);
        }
        note_unserved_logout(
            command,
            match (woken, park) {
                (false, _) => "command_rate",
                (true, Some(ParkWake::Expired)) => "parked_expired",
                (true, _) => "input_permit",
            },
        );
        let dispatch = if woken {
            let refused = resolve_input_unavailable(
                &session.admitted,
                command,
                write,
                park == Some(ParkWake::Expired),
                session.item_view.as_mut(),
            )?;
            if park == Some(ParkWake::Expired) {
                busy_after_expiry(session.selected_capabilities, command, write, refused)
            } else {
                refused
            }
        } else if command.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN {
            routing::forge_world_open::refusal(session.admitted, command.payload)
        } else {
            integrity::refusal(&session.selected_capabilities, command.command_type)
        };
        return finish_unavailable(stream, authority, session, command, dispatch).await;
    }
    let replay_item = buffered_original && item_receipt(command.command_type);
    let replaced = if replay_item {
        false
    } else {
        super::hotkey_equip::replaced(
            stream,
            authority,
            session,
            command,
            tokio::time::Instant::now().saturating_duration_since(received_at),
        )
        .await?
    };
    let mut input_permit = if woken {
        wake_permit
    } else {
        authority
            .enter_input(session.admitted.game_session_id)
            .await
    };
    let replay = if replay_item {
        if input_permit.is_none() {
            Some(Dispatch::Interrupted(
                crate::gameplay_transport::WriteState::not_issued(),
            ))
        } else {
            match crate::gameplay_transport::within_operation(
                permit_deadline,
                with_issuance_deadline(
                    issuance_deadline,
                    Box::pin(crate::gameplay_transport::detect_parked_command(Box::pin(
                        replay_parked_item(authority, session, command),
                    ))),
                ),
            )
            .await
            {
                Ok(Ok(replay)) => replay
                    .route_if_not_issued(&mut write)
                    .or_else(|| issued_item.then_some(Dispatch::Interrupted(write))),
                Err(_) => Some(Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                    ReceiptReadFailure::Deadline,
                ))),
                Ok(Err(busy)) => {
                    session.buffered = Some(park_retry(
                        &mut session.commands,
                        frame,
                        session.generation,
                        received_at,
                        deadline,
                        admission,
                        holder_waiter,
                        crate::gameplay_transport::current_write(),
                        authority.item_move_holder_root(),
                        busy,
                    )?);
                    return Ok(());
                }
            }
        }
    } else {
        None
    };
    if buffered_original
        && replay.is_none()
        && crate::gameplay_transport::current_write().is_not_issued()
        && session.commands.requires_receipt(command.command_id)
    {
        return Err(ServeEnd::CommandRecovery("command_receipt_unresolved"));
    }
    let mut holder_busy = false;
    let guard_deferred = if replay.is_none() && input_permit.is_some() {
        let guarded = with_issuance_deadline(
            issuance_deadline,
            Box::pin(crate::gameplay_transport::detect_parked_command(Box::pin(
                guards(
                    authority,
                    &mut session.admitted,
                    command,
                    woken,
                    session.ordinary_activity_session,
                ),
            ))),
        );
        let owner_classifies_commit =
            crate::gameplay_transport::item_forge::is_command(command.command_type)
                || routing::npc_trade::packed_command(&session.selected_capabilities, command);
        let outcome = if owner_classifies_commit {
            Ok(crate::durability::with_holder_deadline(execution_deadline, guarded).await)
        } else {
            crate::gameplay_transport::within_operation(execution_deadline, guarded).await
        };
        match outcome {
            Ok(Ok(result)) => {
                let guard = result.map_err(|end| {
                    retain_guard_refusal(
                        &mut session.commands,
                        &session.admitted,
                        command,
                        write,
                        end,
                    )
                })?;
                holder_busy = guard == GuardOutcome::HolderBusy;
                !matches!(guard, GuardOutcome::Ready)
                    || (!owner_classifies_commit
                        && tokio::time::Instant::now() >= execution_deadline)
            }
            Err(_) => true,
            Ok(Err(busy)) => {
                let guarded = crate::gameplay_transport::current_write().is_not_issued()
                    && command.command_type != COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                    && session.commands.buffer_guard(command);
                let mut buffered = park_retry(
                    &mut session.commands,
                    frame,
                    session.generation,
                    received_at,
                    deadline,
                    admission,
                    holder_waiter,
                    crate::gameplay_transport::current_write(),
                    authority.item_move_holder_root(),
                    busy,
                )?;
                buffered.eof_recovery |= guarded;
                session.buffered = Some(buffered);
                return Ok(());
            }
        }
    } else {
        false
    };
    #[cfg(test)]
    if let Ok(barrier) = AFTER_COMMAND_INPUT_GUARDS.try_with(std::sync::Arc::clone) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    if guard_deferred {
        drop(input_permit.take());
    }

    let activity_at = admission.activity_at;
    let gameplay_activity =
        super::super::gameplay_idle::meaningful(command, &session.selected_capabilities);
    // Unknown command types and malformed payloads have no effect. The result payload
    // belongs to the command type, so an unregistered type gets none. USE_INTENT (command
    // type 2, USE-WIRE-V1 #162 5868482467) is dispatched under the same FND-02 CommandId
    // session ingress above for every command. A reserved CommandId never becomes a
    // second operation, including across a same-GameSession connection replacement.
    // Spell retries likewise never cast or pay a second time (SPELL-D3).
    // ACCOUNT_ACHIEVEMENTS_QUERY (command type 10, display contract D223-D228) is a read of
    // the session's own account: the admitted controller's, never the payload's; a session
    // without a controller binding has none and is REJECTED.

    // LOGOUT-RL-01: a second logout read before the first one's result.
    let second_logout = false;
    // A read that failed while a logout ran: the peer is gone once the result is written.
    let lost_while_logging_out = false;
    // OPS-SAVE-2: the permit is held while the command runs, not while its result is
    // written, so the shutdown snapshot waits for the effect only.
    if input_permit.is_some()
        && !guard_deferred
        && command.command_type
            == oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
    {
        return Box::pin(super::house_transfer::execute(
            stream,
            authority,
            session,
            command,
            input_permit,
        ))
        .await;
    }
    let npc_relocation = None;
    if input_permit.is_some()
        && replay.is_none()
        && !guard_deferred
        && needs_exercise_preflight(command)
        && let ready @ (None | Some(false)) = with_issuance_deadline(
            issuance_deadline,
            authority.training_activity(session.admitted, command.command_type),
        )
        .await
    {
        if ready == Some(false) || woken || store_prewrite_command(command.command_type) {
            drop(input_permit.take());
            // A deferred exercise stop has not dispatched the command. Return its
            // normal typed refusal without running any post-dispatch effects.
            let dispatch = match (ready, command.command_type) {
                (
                    Some(false),
                    oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                ) => Dispatch::Spell(SpellCastOutcome::rejected()),
                (
                    Some(false),
                    oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
                    | oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                ) => Dispatch::ItemMove(
                    oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
                    Vec::new(),
                    None,
                ),
                _ => wake_exit::resolve(
                    &session.admitted,
                    command,
                    crate::gameplay_transport::current_write(),
                    false,
                    session.item_view.as_mut(),
                )?,
            };
            return finish_unavailable(stream, authority, session, command, dispatch).await;
        }
        return Err(ServeEnd::ControlLost("training_activity_unavailable"));
    }
    let mut outcome = CommandOutcome {
        second_logout,
        lost_while_logging_out,
        npc_relocation,
        training_logged_out: false,
        refresh_capacity: false,
        #[cfg(feature = "qualification-clock")]
        logout_release: None,
    };
    let mut before_use =
        if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT {
            authority.observe(session.actor).await
        } else {
            None
        };
    if !matches!(
        command.command_type,
        oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT
            | oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_ROW_ACTION
    ) {
        session.stash_rows = None;
    }
    let walk_target = autowalk::target(session, command);
    if input_permit.is_some()
        && ((command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            && decode_step_intent_selected(
                &session.selected_capabilities.to_vec(),
                command.payload,
            )
            .is_ok())
            || (command.command_type == 11 && decode_attack_target_intent(command.payload).is_ok())
            || (command.command_type == 23 && decode_logout_intent(command.payload).is_ok())
            || forge_world_open
            || walk_target.is_some())
    {
        session.target_walk = None;
    }
    if replay.is_none() && input_permit.is_some() {
        session.commands.mark_dispatch_entered(command.command_id);
    }
    let mut dispatch = if let Some(dispatch) = replay {
        dispatch
    } else if guard_deferred
        || (woken && (input_permit.is_none() || tokio::time::Instant::now() >= execution_deadline))
    {
        note_unserved_logout(
            command,
            if guard_deferred {
                "input_guard"
            } else {
                "input_permit"
            },
        );
        resolve_input_unavailable(
            &session.admitted,
            command,
            crate::gameplay_transport::current_write(),
            false,
            session.item_view.as_mut(),
        )?
    } else if forge_world_open && input_permit.is_none() {
        routing::forge_world_open::refusal(session.admitted, command.payload)
    } else if input_permit.is_none()
        && crate::gameplay_transport::item_forge::is_command(command.command_type)
    {
        integrity::refusal(&session.selected_capabilities, command.command_type)
    } else if input_permit.is_none() {
        if selected_hotkey {
            RejectionStage::InputUnavailable.log(command.command_id);
        }
        note_unserved_logout(command, "input_permit");
        resolve_input_unavailable(
            &session.admitted,
            command,
            crate::gameplay_transport::current_write(),
            false,
            session.item_view.as_mut(),
        )?
    } else if replaced {
        RejectionStage::Superseded.log(command.command_id);
        Dispatch::ItemMove(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
            Vec::new(),
            None,
        )
    } else if command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT {
        #[cfg(feature = "qualification-clock")]
        let previous = session.pacer.next_due();
        match crate::durability::with_holder_deadline(
            execution_deadline,
            Box::pin(route::step(
                authority,
                session,
                command,
                arrived_while_buffered,
                buffered_original.then_some(received_at),
            )),
        )
        .await
        {
            route::StepAction::Wait(due) => {
                session
                    .commands
                    .buffer_step(command)
                    .ok_or_else(|| disconnected("command.execute.buffer_step", "none"))?;
                // Pacing throttled this input; the buffered original is charged only once.
                session
                    .integrity
                    .observe(&Dispatch::Step(StepOutcome::too_early(), 0));
                if gameplay_activity {
                    admission.record_activity(&mut session.admitted.continuity);
                }
                session.buffered = Some(BufferedStep {
                    frame,
                    due,
                    received_at,
                    deadline,
                    holder_waiter,
                    write: crate::gameplay_transport::WriteState::not_issued(),
                    admission: Box::new(admission),
                    paced: true,
                    eof_recovery: true,
                });
                authority.observe_gameplay_idle(session.admitted);
                return Ok(());
            }
            route::StepAction::HolderBusy(busy) => {
                session.buffered = Some(park_retry(
                    &mut session.commands,
                    frame,
                    session.generation,
                    received_at,
                    deadline,
                    admission,
                    holder_waiter,
                    crate::gameplay_transport::current_write(),
                    authority.item_move_holder_root(),
                    busy,
                )?);
                return Ok(());
            }
            route::StepAction::Dispatch(Dispatch::Step(
                StepOutcome {
                    disposition: StepDisposition::Rejected,
                    ..
                },
                _,
            )) if tokio::time::Instant::now() >= execution_deadline => {
                Dispatch::Interrupted(crate::gameplay_transport::WriteState::not_issued())
            }
            route::StepAction::Dispatch(dispatch) => {
                #[cfg(feature = "qualification-clock")]
                if matches!(&dispatch, Dispatch::Step(step, _) if step.disposition == StepDisposition::TooEarly)
                {
                    step_clock_trace::refused(session, command.command_id, received_at, previous);
                }
                dispatch
            }
        }
    } else if routing::npc_trade::packed_command(&session.selected_capabilities, command) {
        routing::npc_trade::retain_packed_trade(authority, &session.admitted, command)
            .ok_or(ServeEnd::Disconnected)?;
        // Keep the owner's result across holder waits and receipt reconciliation.
        start_route(
            stream,
            authority,
            session,
            command,
            &mut outcome,
            holder_deadline,
        )
        .await?
    } else {
        match crate::gameplay_transport::detect_parked_command(start_route(
            stream,
            authority,
            session,
            command,
            &mut outcome,
            holder_deadline,
        ))
        .await
        {
            Ok(dispatch) => dispatch?,
            Err(busy) => {
                session.buffered = Some(park_retry(
                    &mut session.commands,
                    frame,
                    session.generation,
                    received_at,
                    deadline,
                    admission,
                    holder_waiter,
                    crate::gameplay_transport::current_write(),
                    authority.item_move_holder_root(),
                    busy,
                )?);
                return Ok(());
            }
        }
    };
    if let Dispatch::Training(result) = &dispatch
        && matches!(result.disposition, 1 | 2)
    {
        session
            .admitted
            .continuity
            .gameplay_idle
            .training(activity_at, result.disposition == 1);
    }
    if gameplay_activity
        && input_permit.is_some()
        && !matches!(
            &dispatch,
            Dispatch::Unregistered
                | Dispatch::Interrupted(_)
                | Dispatch::Retry(_)
                | Dispatch::Reply(CommandStatus::Rejected, _)
        )
        && !matches!(&dispatch, Dispatch::Attack(disposition)
            if *disposition != AttackIntentDisposition::Ok)
        && !matches!(&dispatch, Dispatch::Use(outcome)
            if outcome.refusal_detail == Some(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::FishingMissingBait))
    {
        admission.record_activity(&mut session.admitted.continuity);
    }
    authority.observe_gameplay_idle(session.admitted);
    let mut no_path = false;
    if autowalk::too_far(&dispatch)
        && let Some(target) = walk_target
    {
        // Pacing waits must not hold shutdown's player-input permit. The walk takes one
        // permit per actual step, and the original action reacquires one before its retry.
        drop(input_permit.take());
        drop(holder_waiter);
        // Autonomous STEP effects have their own receipts and cannot settle the queued command.
        let (walked, _) = crate::gameplay_transport::with_command_write(
            WriteState::not_issued(),
            Box::pin(autowalk::walk(
                stream,
                authority,
                session,
                command,
                target,
                holder_deadline,
            )),
        )
        .await;
        let walked = match walked {
            Ok(outcome) => outcome,
            Err(end) => {
                if command.command_type
                    != oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
                    || !authority
                        .quest_callback_unresolved(session.admitted.game_session_id)
                        .await
                {
                    retain_walk_failure(authority, session, command, dispatch)?;
                }
                return Err(end);
            }
        };
        let retry_by = tokio::time::Instant::now() + window;
        match walked {
            autowalk::WalkOutcome::Arrived => 'arrived: {
                let retry_input = crate::gameplay_transport::within_operation(retry_by, async {
                    let permit = authority
                        .enter_input(session.admitted.game_session_id)
                        .await;
                    // Only relocation by the retried USE needs another spatial update.
                    if permit.is_some() && before_use.is_some() {
                        before_use = authority.observe(session.actor).await;
                    }
                    permit
                })
                .await;
                let failure = match retry_input {
                    Ok(Some(permit)) if tokio::time::Instant::now() < retry_by => {
                        input_permit = Some(permit);
                        None
                    }
                    Ok(None) => Some(ReceiptReadFailure::Unavailable),
                    Ok(Some(_)) | Err(_) => Some(ReceiptReadFailure::Deadline),
                };
                if let Some(failure) = failure {
                    if command.command_type == COMMAND_TYPE_ITEM_MOVE_INTENT {
                        // Keep the original TooFar dispatch when the move never ran again.
                        break 'arrived;
                    }
                    let dispatch = wake_exit::resolve(
                        &session.admitted,
                        command,
                        crate::gameplay_transport::current_write()
                            .observe(WriteState::ReceiptReadFailed(failure)),
                        false,
                        session.item_view.as_mut(),
                    )?;
                    return finish_unavailable(stream, authority, session, command, dispatch).await;
                }
                // Exactly one retry of the original CommandId and bytes. Source identity,
                // custody, reach, capacity and fences are read by the existing route.
                dispatch = match crate::gameplay_transport::SQL_RETRY_UNTIL
                    .scope(
                        retry_by,
                        crate::gameplay_transport::detect_parked_command(start_route(
                            stream,
                            authority,
                            session,
                            command,
                            &mut outcome,
                            Some(retry_by),
                        )),
                    )
                    .await
                {
                    Ok(dispatch) => dispatch?,
                    Err(busy) => {
                        admission.execution_deadline = Some(retry_by);
                        session.buffered = Some(park_retry(
                            &mut session.commands,
                            frame,
                            session.generation,
                            received_at,
                            retry_by,
                            admission,
                            None,
                            crate::gameplay_transport::current_write(),
                            authority.item_move_holder_root(),
                            busy,
                        )?);
                        return Ok(());
                    }
                };
            }
            autowalk::WalkOutcome::Cancelled => {}
            autowalk::WalkOutcome::InputDenied
                if command.command_type == COMMAND_TYPE_ITEM_MOVE_INTENT => {}
            autowalk::WalkOutcome::InputDenied | autowalk::WalkOutcome::Unavailable => {
                // Failure to finish walking does not issue the original command.
                // The enclosing write state still preserves any prior unknown write.
                dispatch = Dispatch::Interrupted(WriteState::not_issued());
            }
            autowalk::WalkOutcome::NoPath => no_path = true,
            autowalk::WalkOutcome::HolderBusy {
                busy,
                paced_or_moved,
            } => {
                // Repeated contention on the same step keeps the queue cutoff.
                let retry_by = if woken && !paced_or_moved {
                    execution_deadline
                } else {
                    retry_by
                };
                admission.execution_deadline = Some(retry_by);
                session.buffered = Some(park_retry(
                    &mut session.commands,
                    frame,
                    session.generation,
                    received_at,
                    retry_by,
                    admission,
                    None,
                    crate::gameplay_transport::current_write(),
                    authority.item_move_holder_root(),
                    busy,
                )?);
                return Ok(());
            }
        }
    }
    dispatch = wake_exit::finish(
        &session.admitted,
        command,
        dispatch,
        crate::gameplay_transport::current_write(),
        session.item_view.as_mut(),
        Some(&session.commands),
    )?;
    check_pending_use_receipt(authority, session.admitted.game_session_id, command)?;
    if before_use.is_some()
        && matches!(&dispatch, Dispatch::Use(outcome) if outcome.disposition == UseDisposition::Committed)
    {
        outcome.npc_relocation = newhaven_travel_transport::retire_buffer(
            authority,
            session.actor,
            before_use,
            &mut session.buffered,
        )
        .await;
    }
    let busy_payload = if holder_busy && matches!(dispatch, Dispatch::Unregistered) {
        // Commands with a typed Busy result (Arena) or a typed refusal answer with it.
        session
            .selected_capabilities
            .command_selected(command.command_type)
            .then(|| busy_guard_reply(command))
            .flatten()
            .or_else(|| {
                busy_refusal(session.selected_capabilities, command.command_type)
                    .map(|payload| (crate::foundation::CommandStatus::Rejected, payload))
            })
    } else {
        None
    };
    // The STEP itself is already committed even if its follow-up callback is uncertain.
    // USE has no terminal effect result until the callback receipt is reconciled.
    if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
        && busy_payload.is_none()
        && authority
            .quest_callback_unresolved(session.admitted.game_session_id)
            .await
    {
        return Err(disconnected("command.execute.quest_callback", "unresolved"));
    }
    outcome.refresh_capacity =
        inventory_capacity::reread_immediately_after_command(command, &dispatch);
    dispatch = bank_inventory(authority, session, dispatch).await?;
    drop(input_permit);
    if matches!(
        dispatch,
        Dispatch::Appearance(None) | Dispatch::House(None) | Dispatch::Vip(None)
    ) {
        return Err(ServeEnd::Disconnected);
    }
    if matches!(dispatch, Dispatch::TaskBoardDelivery(_))
        && let Some(view) = session.item_view.as_mut()
    {
        // The client can read its cached inventory as soon as it sees this result.
        // Publish the committed custody deltas before allocating the result sequence.
        let publication = tokio::time::timeout(
            session.policy.interval,
            item_use_view_refresh::refresh(
                stream,
                authority,
                session.actor,
                &mut session.admitted,
                view,
                session.container_views.as_mut(),
                &mut session.sequence,
            ),
        )
        .await;
        // A pending refresh keeps its retry on the next tick, as the other refresh callers
        // do. A failed refresh, or one cut off mid-write by the deadline, ends the serve.
        if !matches!(publication, Ok(Some(()))) {
            return Err(ServeEnd::Disconnected);
        }
    }
    if matches!(&dispatch,Dispatch::Use(result) if result.disposition == oteryn_protocol_oteryn::world_object::UseDisposition::StaleState)
        && session.world_map.is_some()
        && decode_use_intent_target(&session.selected_capabilities.to_vec(), command.payload)
            .is_ok_and(|intent| intent.use_with_map_item.is_some())
    {
        let frame = crate::gameplay_transport::session_ingress::encode_map_resync(
            session.generation,
            command.command_id,
        )
        .map_err(|_| ServeEnd::Disconnected)?;
        session
            .commands
            .terminalize_map_resync(command.command_id, &frame, session.sequence, || {
                authority
                    .player_trade_terminalized(session.admitted.game_session_id, command.command_id)
            })
            .ok_or(ServeEnd::Disconnected)?;
        write_frame(stream, &frame)
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
        session.map_resync_pending = true;
        return Ok(());
    }
    let cast_revision = match &dispatch {
        Dispatch::Spell(cast) | Dispatch::ParameterSpell(cast, _) => {
            cast.vitals.map(|(revision, _)| revision)
        }
        _ => None,
    };
    let cooldown_frames = cooldowns::frames(
        authority,
        session.cooldowns.as_ref(),
        &mut session.admitted.continuity,
        cast_revision,
    )?;
    session.sequence = session.admitted.continuity.server_sequence;
    outcome.training_logged_out =
        matches!(&dispatch, Dispatch::Training(result) if result.disposition == 3);
    // A holder_busy input guard answers the typed busy refusal before any effect.
    // Otherwise a deferred selected read gets it; mutating variants of a shared
    // command type keep their existing refusal.
    if let Some((status, payload)) = busy_payload {
        dispatch = Dispatch::Reply(status, payload);
    } else if guard_deferred
        && matches!(dispatch, Dispatch::Unregistered)
        && session
            .selected_capabilities
            .command_selected(command.command_type)
        && is_read_request(command, &session.selected_capabilities)
    {
        dispatch = Dispatch::Reply(
            crate::foundation::CommandStatus::Rejected,
            wire::COMMAND_BUSY_REFUSAL.to_vec(),
        );
    }
    let result = result::encode(session, command, &mut dispatch)?;
    outbound::finish(
        stream,
        authority,
        session,
        command,
        dispatch,
        (cooldown_frames, result),
        outcome,
    )
    .await?;
    if no_path {
        use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
        tutorial_notices_transport::emit_notice(
            stream,
            &mut session.admitted,
            &mut session.sequence,
            &TutorialNotice::StatusText("There is no way.".into()),
        )
        .await
        .ok_or_else(|| disconnected("command.execute.no_path_notice", "none"))?;
    }
    Ok(())
}

// Classify the request without invoking its owner. Mutating variants of a
// shared command type keep their existing refusal.
fn is_read_request(command: wire::ClientCommandView<'_>, selected: &SelectedCapabilities) -> bool {
    let payload = command.payload;
    match command.command_type {
        wire::account_achievements::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY
        | wire::highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1
        | wire::quest_log::COMMAND_TYPE_QUEST_LOG_QUERY
        | wire::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT
        | wire::guild::COMMAND_TYPE_GUILD_QUERY
        | wire::party::COMMAND_TYPE_PARTY_QUERY
        | wire::vip::COMMAND_TYPE_VIP_QUERY
        | wire::house::COMMAND_TYPE_HOUSE_QUERY
        | wire::world_event::COMMAND_TYPE_WORLD_EVENT_QUERY
        | wire::guild_bank::COMMAND_TYPE_GUILD_BANK_QUERY
        | wire::cyclopedia::COMMAND_TYPE_CYCLOPEDIA_QUERY
        | wire::house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
        | wire::cyclopedia::COMMAND_TYPE_SUBAREA_QUERY
        | wire::character_info::COMMAND_TYPE_CHARACTER_INFO
        | wire::boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS
        | wire::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY
        | wire::raid_schedule::COMMAND_TYPE_RAID_SCHEDULE_QUERY
        | wire::house_podium::COMMAND_QUERY
        | wire::house_podium::COMMAND_PROJECTION
        | wire::daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY
        | wire::depot_search::COMMAND_TYPE_DEPOT_SEARCH
        | wire::store::COMMAND_TYPE_STORE_CATALOGUE_PAGE
        | wire::store::COMMAND_TYPE_STORE_HISTORY_PAGE
        | wire::animus_mastery::COMMAND_TYPE_ANIMUS_MASTERY_QUERY
        | wire::arena::COMMAND_TYPE_ARENA_CATALOGUE
        | wire::atelier::COMMAND_TYPE_ATELIER_QUERY
        | wire::boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN
        | wire::daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY
        | wire::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
        | wire::boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE
        | wire::browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT
        | wire::team_finder_members::COMMAND_TYPE_TEAM_FINDER_QUERY
        | wire::atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY
        | wire::loyalty_skills::COMMAND_TYPE_LOYALTY_SKILLS_QUERY
        | wire::condition_status::COMMAND_TYPE_CONDITION_STATUS_QUERY
        | wire::rest_status::COMMAND_TYPE_REST_STATUS_QUERY
        | wire::battle_instinct_status::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY
        | wire::skill_progress::COMMAND_TYPE_SKILL_PROGRESS_QUERY
        | wire::party_effects::COMMAND_TYPE_PARTY_EFFECTS_QUERY
        | wire::store::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE
        | wire::skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY
        | wire::weapon_proficiency::COMMAND_TYPE_PROFICIENCY_BROWSE
        | wire::weapon_proficiency::COMMAND_TYPE_PROFICIENCY_CATALOGUE
        | wire::potion_durations::COMMAND_TYPE_POTION_DURATIONS_QUERY
        | wire::death_protection::COMMAND_TYPE_DEATH_PROTECTION_QUERY
        | wire::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY
        | wire::mechanics_status::COMMAND_TYPE_MECHANICS_STATUS_QUERY
        | wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_DETAILS
        | wire::weapon_proficiency_state::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE
        | wire::spellbook_details::COMMAND_TYPE_SPELLBOOK_QUERY
        | wire::analyser_catalogue::COMMAND_TYPE_ANALYSER_ITEM_QUERY
        | wire::analyser_party::COMMAND_TYPE_ANALYSER_PARTY_QUERY
        | wire::server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY
        | wire::daily_reward::details::COMMAND_TYPE
        | wire::house_podium::preview::COMMAND_PREVIEW
        | wire::battle_metadata::COMMAND_TYPE_BATTLE_METADATA_QUERY
        | wire::personal_map_marks::COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY
        | wire::forge_preview::COMMAND_TYPE_FORGE_PREVIEW
        | wire::chat::console::COMMAND
        | wire::store::browse::COMMAND_TYPE
        | wire::wheel_presentation::COMMAND_TYPE_WHEEL_PRESENTATION
        | wire::gem_presentation::COMMAND_TYPE_GEM_PRESENTATION
        | wire::daily_reward::returner::QUERY
        | wire::market_details::COMMAND_TYPE_MARKET_DETAILS
        | wire::action_bar_cooldowns::COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY
        | wire::task_board::full::COMMAND_WEEKLY_RESULTS
        | wire::cyclopedia::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY
        | wire::store::cosmetic_tokens::BALANCE
        | wire::atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY
        | wire::sanction_record::COMMAND_TYPE_SANCTION_RECORD_QUERY
        | wire::server_info::COMMAND_TYPE_SERVER_INFO_QUERY
        | wire::highscores_catalogue::COMMAND_CATALOGUE
        | wire::highscores_catalogue::COMMAND_QUERY
        | wire::item_inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ
        | wire::channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_STATUS
        | wire::channel_switch::COMMAND_TYPE_CHANNEL_LOAD
        | wire::daily_reward::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY
        | wire::daily_reward::details::COMMAND_TYPE_WITH_RESET
        | wire::appearance::familiar::QUERY
        | wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_PROTECTION
        | wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_AFFORDABILITY
        | wire::highscores_catalogue::COMMAND_BATTLEYE_CATALOGUE
        | wire::cyclopedia_character::blessings_dialog::COMMAND_TYPE_BLESSINGS_HOLDINGS
        | wire::death_protection::COMMAND_TYPE_DEATH_REPORT_QUERY
        | wire::store::browse::COMMAND_TYPE_RECENT
        | wire::store::browse::COMMAND_TYPE_BANNERS
        | wire::death_protection::COMMAND_TYPE_DEATH_OCCURRENCE
        | wire::cyclopedia_character::kill_credits::COMMAND_TYPE_PLAYER_KILL_CREDITS
        | wire::item_inscription::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION
        | wire::analyser_party::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL
        | wire::analyser_catalogue::COMMAND_TYPE_ANALYSER_NPC_PRICES
        | wire::zones_nologout::COMMAND_TYPE_PLAYER_STATUS_QUERY
        | wire::loop_training::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS
        | wire::target_move::COMMAND_TYPE_FOLLOW_STATE
        | wire::actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING
        | wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_SEEK
        | wire::wheel_presentation::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER
        | wire::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
        | wire::account_achievements::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_FILTER
        | wire::animus_mastery::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY
        | wire::charm_progression::catalogue::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY
        | wire::house::COMMAND_TYPE_HOUSE_AUCTION_LIST => true,
        wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT => matches!(
            wire::container_tree::decode_container_view_intent(payload),
            Ok(wire::container_tree::ContainerViewIntent::Open { .. }
                | wire::container_tree::ContainerViewIntent::OpenDestination { .. }
                | wire::container_tree::ContainerViewIntent::Up { .. })
        ),
        wire::depot::COMMAND_TYPE_DEPOT_INTENT => {
            wire::depot::decode_depot_request(payload, &selected.to_vec())
                .is_ok_and(|request| request.intent.action == wire::depot::DepotAction::Browse)
        }
        wire::timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT => {
            wire::timed_item::decode_timed_item_intent(payload)
                .is_ok_and(|intent| intent.action == wire::timed_item::TimedAction::Inspect)
        }
        wire::vip::COMMAND_TYPE_VIP_CONSENT => {
            wire::vip::decode_request(command.command_type, payload)
                .is_ok_and(|request| request.operation == wire::vip::Operation::Status)
        }
        wire::loop_training::COMMAND_TYPE_EXERCISE_TRAINING => matches!(
            wire::loop_training::decode_exercise_training(payload),
            Ok(wire::loop_training::ExerciseIntent::Status)
        ),
        wire::stash::COMMAND_TYPE_STASH_INTENT => wire::stash::decode_stash_query(payload)
            .is_ok_and(|(intent, _)| intent.action == wire::stash::StashAction::Browse),
        wire::market::COMMAND_TYPE_MARKET => looks_past_memory(command, selected),
        wire::charm_progression::COMMAND_TYPE_CHARM_PROGRESSION => matches!(
            wire::charm_progression::decode_charm_progression_request(payload),
            Ok(wire::charm_progression::CharmProgressionAction::Query)
        ),
        wire::imbuement::COMMAND_TYPE_IMBUEMENT => {
            wire::imbuement::decode_imbuement_request(payload)
                .is_ok_and(|request| request.action == wire::imbuement::ImbuementAction::Query)
        }
        wire::task_board::COMMAND_TYPE_TASK_BOARD => {
            wire::task_board::decode_task_board_request(payload)
                .is_ok_and(|request| request.action == 0)
        }
        wire::npc_shop::COMMAND_TYPE_NPC_SHOP => looks_at_npc_shop(command, selected),
        wire::inspection::COMMAND_TYPE_INSPECTION => wire::inspection::decode_request(payload)
            .is_ok_and(|request| {
                !matches!(
                    request,
                    wire::inspection::Request::Permission { action: 1..=5, .. }
                )
            }),
        wire::prey::COMMAND_TYPE_PREY => matches!(
            wire::prey::decode_request(payload),
            Ok(wire::prey::Request::Query)
        ),
        wire::hazard::COMMAND_TYPE_HAZARD
        | wire::cyclopedia_tracker::COMMAND_TYPE_BESTIARY_TRACKER
        | wire::cyclopedia_tracker::COMMAND_TYPE_BOSSTIARY_TRACKER => payload.is_empty(),
        wire::exiva::COMMAND_TYPE_EXIVA_SETTINGS => wire::exiva::Request::decode(payload)
            .is_some_and(|request| {
                matches!(
                    request.operation,
                    wire::exiva::Operation::List | wire::exiva::Operation::GuildList
                )
            }),
        wire::item_forge::COMMAND_TYPE_ITEM_FORGE => wire::item_forge::Request::decode(payload)
            .is_some_and(|request| request.operation == wire::item_forge::Operation::QueryHistory),
        wire::hireling::COMMAND_TYPE_HIRELING => matches!(
            wire::hireling::Request::decode(payload),
            Some(wire::hireling::Request::Query)
        ),
        wire::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_BADGES => {
            use wire::cyclopedia_character::badge_visibility::Request;
            payload.is_empty() || matches!(Request::decode(payload), Ok(Request::Query(_)))
        }
        wire::arena::COMMAND_TYPE_ARENA_MATCH => matches!(
            wire::arena::decode_match_request(payload),
            Ok(wire::arena::ArenaAction::Status
                | wire::arena::ArenaAction::Drome(wire::arena::DromeAction::Status))
        ),
        wire::hireling::management::COMMAND_TYPE_HIRELING_MANAGEMENT => matches!(
            wire::hireling::management::Request::decode(payload),
            Some(
                wire::hireling::management::Request::List
                    | wire::hireling::management::Request::Projection
            )
        ),
        wire::bosstiary_slots::COMMAND_TYPE_BOSSTIARY_SLOTS => matches!(payload, [0] | [3, 0]),
        wire::cast::COMMAND_TYPE_CAST_CONTROL => {
            matches!(
                wire::cast::Message::decode(payload),
                Ok(wire::cast::Message::ControlQuery)
            )
        }
        wire::cast::COMMAND_TYPE_CAST_CONSENT => {
            matches!(
                wire::cast::Message::decode(payload),
                Ok(wire::cast::Message::ConsentQuery)
            )
        }
        wire::coin_transfer::COMMAND => {
            wire::coin_transfer::decode(payload).is_ok_and(|request| request.action == 3)
        }
        wire::coin_market::COMMAND => wire::coin_market::decode(payload)
            .is_ok_and(|request| matches!(request.action, 1 | 2 | 7..=9)),
        wire::house_sale::COMMAND => {
            wire::house_sale::decode_request(payload).is_ok_and(|request| request.action == 0)
        }
        wire::stash::COMMAND_TYPE_STASH_ROW_ACTION => wire::stash::decode_stash_row_intent(payload)
            .is_ok_and(|intent| !intent.action.changes_loot_list()),
        wire::quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS => {
            wire::quick_loot::decode_quick_loot_request(payload).is_ok_and(|request| {
                request.action == wire::quick_loot::QuickLootAction::ReviewDestinations
            })
        }
        _ => false,
    }
}

fn replay_parked_item<'a, A: FreshAdmissionAuthority>(
    authority: &'a A,
    session: &'a mut ServeState,
    command: ClientCommandView<'a>,
) -> impl std::future::Future<Output = ReceiptOutcome<Dispatch>> + 'a {
    Box::pin(routing::item_move::replay(
        authority,
        session.actor,
        &mut session.admitted,
        command,
        &mut session.item_view,
        &mut session.container_views,
    ))
}

fn retain_walk_failure(
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    command: ClientCommandView<'_>,
    mut dispatch: Dispatch,
) -> Result<(), ServeEnd> {
    // The original returned TooFar and was never retried. An autonomous STEP
    // write belongs to the walk, while an uncertain original stays for recovery.
    if !crate::gameplay_transport::current_write().is_not_issued()
        || session.commands.requires_receipt(command.command_id)
    {
        return Ok(());
    }
    check_pending_use_receipt(authority, session.admitted.game_session_id, command)?;
    session.sequence = session
        .sequence
        .max(session.admitted.continuity.server_sequence);
    let result = result::encode(session, command, &mut dispatch)?;
    let sequence = result::next_sequence(session)?;
    session.sequence = sequence;
    session
        .commands
        .terminalize(command.command_id, &result)
        .ok_or(ServeEnd::Disconnected)?;
    session.admitted.continuity.server_sequence = sequence;
    session.admitted.continuity.next_command_id = session.commands.next_command_id();
    Ok(())
}

/// The answer to a command that got no input permit because its guard was busy. The party and VIP
/// commands say so, like the charm queries, so that the client asks again.
pub(super) fn resolve_input_unavailable(
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    write: WriteState,
    channel_step_expiry: bool,
    item_view: Option<&mut SessionItemView>,
) -> Result<Dispatch, ServeEnd> {
    use oteryn_protocol_oteryn::charm_progression::{
        COMMAND_TYPE_CHARM_PROGRESSION, catalogue::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY,
    };
    use oteryn_protocol_oteryn::party::{COMMAND_TYPE_PARTY_INTENT, COMMAND_TYPE_PARTY_QUERY};
    use oteryn_protocol_oteryn::vip::COMMAND_TYPE_VIP_QUERY;

    if write.is_not_issued()
        && matches!(
            command.command_type,
            COMMAND_TYPE_CHARM_PROGRESSION
                | COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY
                | COMMAND_TYPE_PARTY_QUERY
                | COMMAND_TYPE_PARTY_INTENT
                | COMMAND_TYPE_VIP_QUERY
        )
    {
        return Ok(Dispatch::Reply(
            CommandStatus::Rejected,
            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
        ));
    }
    wake_exit::resolve(admitted, command, write, channel_step_expiry, item_view)
}

pub(super) async fn finish_unavailable(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    command: ClientCommandView<'_>,
    mut dispatch: Dispatch,
) -> Result<(), ServeEnd> {
    let result = result::encode(session, command, &mut dispatch)?;
    outbound::finish(
        stream,
        authority,
        session,
        command,
        dispatch,
        (Vec::new(), result),
        CommandOutcome {
            second_logout: false,
            lost_while_logging_out: false,
            npc_relocation: None,
            training_logged_out: false,
            refresh_capacity: false,
            #[cfg(feature = "qualification-clock")]
            logout_release: None,
        },
    )
    .await
}

pub(super) async fn training_ready(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> bool {
    !needs_exercise_preflight(command)
        || authority
            .training_activity(admitted, command.command_type)
            .await
            == Some(true)
}

fn needs_exercise_preflight(command: wire::ClientCommandView<'_>) -> bool {
    use wire::character_info::{COMMAND_TYPE_CHARACTER_INFO, CharacterInfoOperation};
    use wire::loop_training::{
        COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE, decode_offline_training_skill,
    };
    use wire::quest_log::{COMMAND_TYPE_QUEST_LOG_QUERY, COMMAND_TYPE_QUEST_MISSION_TRACK};

    if command.command_type == COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE {
        return decode_offline_training_skill(command.payload).is_ok();
    }

    match command.command_type {
        COMMAND_TYPE_QUEST_LOG_QUERY | COMMAND_TYPE_QUEST_MISSION_TRACK => false,
        COMMAND_TYPE_CHARACTER_INFO => !matches!(
            crate::gameplay_transport::character_info::decode(command.payload),
            Ok(CharacterInfoOperation::QueryPremium)
        ),
        _ => true,
    }
}

async fn bank_inventory<A>(
    authority: &A,
    session: &mut ServeState,
    dispatch: Dispatch,
) -> Result<Dispatch, ServeEnd>
where
    A: FreshAdmissionAuthority,
{
    Ok(
        // Native deposit/withdraw custody changes use the same inventory refresh as a trade.
        // Typed refusals and balance-only transfers do not manufacture an inventory mutation.
        match dispatch {
            Dispatch::Npc(disposition, update, true) => {
                let mut deltas = Vec::new();
                if let Some(view) = session.item_view.as_mut() {
                    if let Some(inventory) = item_move::observe_inventory(
                        authority,
                        session.actor,
                        session.admitted.game_session_id,
                        view,
                    )
                    .await
                    {
                        let delta = view.inventory_committed(inventory).map_err(|error| {
                            disconnected(
                                "command.bank_inventory.inventory_committed",
                                format_args!("{error:?}"),
                            )
                        })?;
                        session.admitted.continuity.item_view = view.continuity();
                        deltas.extend(delta);
                    } else {
                        // The bank operation is durable and known; the cadence sends the items.
                        view.inventory_refresh_pending = true;
                    }
                }
                Dispatch::NpcTrade(disposition, update, deltas)
            }
            other => other,
        },
    )
}

/// Query and command bodies with no dedicated Busy outcome use Foundation's
/// retryable refusal, without returning a fabricated game-state projection.
pub(super) fn busy_guard_reply(
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Option<(CommandStatus, Vec<u8>)> {
    if let Some(payload) = routing::arena_match::guard_busy(command) {
        return Some((CommandStatus::Accepted, payload));
    }
    if command.command_type == oteryn_protocol_oteryn::boss_encounter::COMMAND_TYPE_BOSS_LEVER {
        use oteryn_protocol_oteryn::boss_encounter as wire;
        return wire::encode_boss_activity_reply(&wire::BossActivityReply::Refused(
            wire::BossActivityRefusal::ContentUnavailable,
        ))
        .ok()
        .map(|payload| (CommandStatus::Rejected, payload));
    }
    let core = matches!(
        command.command_type,
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
            | oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
            | oteryn_protocol_oteryn::account_achievements::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY
            | oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
            | oteryn_protocol_oteryn::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
            | oteryn_protocol_oteryn::attack::COMMAND_TYPE_FIGHT_MODES_INTENT
    );
    // Gated commands keep their own typed refusal contracts.
    core.then(|| {
        (
            CommandStatus::Rejected,
            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
        )
    })
}

/// The busy refusal for a selected command deferred by a busy input-guard holder.
/// A command with its own typed unavailable refusal keeps that contract; Item Forge
/// answers without detail unless Refusal Detail is selected, and Forge world open
/// keeps its typed status. A spell cast's typed Rejected is its non-busy unavailable
/// refusal; a busy holder answers it with the generic busy refusal, as on a Channel.
pub(super) fn busy_refusal(selected: SelectedCapabilities, command_type: u32) -> Option<Vec<u8>> {
    (selected.command_selected(command_type)
        && !crate::gameplay_transport::item_forge::is_command(command_type)
        && command_type != COMMAND_TYPE_FORGE_WORLD_OPEN
        && (matches!(
            command_type,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                | oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
        ) || route::REGISTERED_ROUTES
            .iter()
            .any(|&(kind, _)| kind == command_type))
        && (command_type
            == oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT
            || result::unavailable_payload(command_type, selected)
                .is_ok_and(|typed| typed.is_empty())))
    .then(|| oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec())
}

/// A parked command that ran out of time before it wrote anything only met the busy holder. It
/// says so in place of the empty or plain refusal of its codec. A command that names its busy
/// refusal itself, or that has another contract for it (see [`busy_refusal`]), keeps its answer.
pub(super) fn busy_after_expiry(
    selected: SelectedCapabilities,
    command: ClientCommandView<'_>,
    write: WriteState,
    refused: Dispatch,
) -> Dispatch {
    use oteryn_protocol_oteryn::{
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT, house::COMMAND_TYPE_GUILDHALL_LEADERSHIP,
        logout::COMMAND_TYPE_LOGOUT_INTENT,
    };
    let kind = command.command_type;
    let names_busy = matches!(
        kind,
        COMMAND_TYPE_ATTACK_TARGET_INTENT
            | COMMAND_TYPE_GUILDHALL_LEADERSHIP
            | COMMAND_TYPE_LOGOUT_INTENT
    ) && matches!(&refused, Dispatch::Reply(_, reason) if !reason.is_empty());
    if !write.is_not_issued()
        || names_busy
        || !selected.command_selected(kind)
        || routing::npc_trade::packed_command(&selected, command)
    {
        return refused;
    }
    if let Some(payload) = routing::arena_match::guard_busy(command) {
        return Dispatch::Reply(CommandStatus::Accepted, payload);
    }
    match busy_refusal(selected, kind) {
        Some(payload) => Dispatch::Reply(CommandStatus::Rejected, payload),
        None => refused,
    }
}

/// What a route answers when the busy holder took its result: the attempt repeats if the holder
/// was refused, and a pass that ran out of time is told as busy. `None` when the error is the
/// command's own, or when a write may have been sent.
pub(in crate::gameplay_transport::connection) fn busy_attempt(
    error: &crate::durability::DurabilityError,
    read_only: bool,
) -> Option<Dispatch> {
    if crate::gameplay_transport::current_write().has_issued_write() {
        return None;
    }
    if let Some(busy) = crate::durability::checkout_refusal_ended_attempt(read_only) {
        return Some(Dispatch::Retry(busy));
    }
    let transient = error.is_holder_unavailable()
        || matches!(
            error,
            crate::durability::DurabilityError::RootPassDeadlineExceeded
        );
    (transient && (read_only || crate::durability::attempt_only_read())).then(|| {
        Dispatch::Reply(
            CommandStatus::Rejected,
            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
        )
    })
}

pub(super) fn check_pending_use_receipt<A: FreshAdmissionAuthority>(
    authority: &A,
    session: GameSessionId,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<(), ServeEnd> {
    // These routes use a typed refusal internally to stop legacy fallback.
    // An in-doubt mutation keeps its reservation for receipt recovery.
    if matches!(
        command.command_type,
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
            | oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
            | oteryn_protocol_oteryn::house_rotation::COMMAND
    ) && let Some(ledger) = authority.session_commands()
        && let Ok(id) = crate::foundation::CommandId::new(command.command_id)
        && ledger.awaiting_use_receipt(crate::foundation::CommandRef::new(session, id))
    {
        return Err(ServeEnd::CommandRecovery("command_receipt_unresolved"));
    }
    Ok(())
}

#[derive(PartialEq, Eq)]
pub(super) enum GuardOutcome {
    Ready,
    HolderBusy,
    Deadline,
    Unavailable,
}

/// Retain a refusal before disconnecting after a failed input guard.
pub(super) fn retain_guard_refusal(
    commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    admitted: &AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    write: WriteState,
    end: ServeEnd,
) -> ServeEnd {
    retain_store_read_refusal(commands, admitted, command, write);
    if matches!(end, ServeEnd::ControlLost(_))
        && routing::npc_trade::packed_command(&admitted.continuity.selected_capabilities, command)
    {
        use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, encode_npc_intent_result};
        let _ = commands.cancel_undispatched(
            command.command_id,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            true,
            &encode_npc_intent_result(NpcIntentDisposition::Rejected),
        );
    }
    end
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static PARK_HOUSE_MOVE_GUARD: std::cell::Cell<bool>;
}

/// Keep holder contention distinct from lost authority in both command loops.
pub(super) async fn guards<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    woken: bool,
    ordinary_activity_session: Option<GameSessionId>,
) -> Result<GuardOutcome, ServeEnd> {
    let generation = admitted.continuity.connection_generation;
    let logout = command.command_type == oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
        && admitted
            .continuity
            .selected_capabilities
            .command_selected(command.command_type)
        && decode_logout_intent(command.payload).is_ok();
    let guards = input_guards(
        authority,
        admitted,
        command,
        woken,
        ordinary_activity_session,
    );
    if logout {
        crate::gameplay_transport::logout::with_logout_command(
            generation,
            command.command_id,
            guards,
        )
        .await
    } else {
        guards.await
    }
}

async fn input_guards<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    woken: bool,
    ordinary_activity_session: Option<GameSessionId>,
) -> Result<GuardOutcome, ServeEnd> {
    use crate::gameplay_transport::charm_progression::observe_guard;

    #[cfg(test)]
    if command.command_type == oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
        && PARK_HOUSE_MOVE_GUARD.try_with(|park| park.replace(false)) == Ok(true)
    {
        crate::gameplay_transport::park_command(crate::gameplay_transport::HolderBusy::deadline());
        return Ok(GuardOutcome::HolderBusy);
    }

    let house_input = match admitted.continuity.house_input_pending {
        Some(false) => Ok(()),
        pending => {
            let result = observe_guard(
                command.command_type,
                "house_transfer_input",
                authority.house_transfer_input(*admitted),
            )
            .await;
            if pending == Some(true) && result.is_ok() {
                admitted.continuity.house_input_pending = Some(false);
            }
            result
        }
    };
    let failure = match house_input {
        Err(error) => Some(("house_transfer_input", error)),
        Ok(()) if ordinary_activity_session == Some(admitted.game_session_id) => None,
        Ok(()) => observe_guard(
            command.command_type,
            "activity_transfer_input",
            authority.activity_transfer_input(*admitted),
        )
        .await
        .err()
        .map(|error| ("activity_transfer_input", error)),
    };
    let Some((guard, error)) = failure else {
        return Ok(GuardOutcome::Ready);
    };
    let error_text = format!("{error:?}");
    let (kind, outcome) = match error {
        _ if error.is_holder_unavailable() => {
            if let crate::durability::DurabilityError::HolderBusy(busy) = error
                && (command.command_type != COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                    || decode_step_intent_selected(
                        &admitted.continuity.selected_capabilities.to_vec(),
                        command.payload,
                    )
                    .is_ok())
            {
                crate::gameplay_transport::park_command(busy);
            }
            ("holder_busy", GuardOutcome::HolderBusy)
        }
        crate::durability::DurabilityError::RootPassDeadlineExceeded => {
            ("deadline", GuardOutcome::Deadline)
        }
        // A retryable statement conflict proves no lost authority; defer like a deadline.
        crate::durability::DurabilityError::Database(
            crate::durability::SqlxFailureClass::RetryableStatement,
        ) => ("database_busy", GuardOutcome::Deadline),
        crate::durability::DurabilityError::SessionUseAuthorization(
            GameSessionUseAuthorizationErrorV1::StaleAuthority,
        ) => {
            return Err(ServeEnd::ControlLost(guard));
        }
        crate::durability::DurabilityError::Unavailable
        | crate::durability::DurabilityError::Database(_)
        | crate::durability::DurabilityError::CommitRejected
        | crate::durability::DurabilityError::CommitTransactionTimeout
            if crate::gameplay_transport::item_forge::is_command(command.command_type) =>
        {
            ("unavailable", GuardOutcome::Deadline)
        }
        _ if routing::npc_trade::packed_command(
            &admitted.continuity.selected_capabilities,
            command,
        ) =>
        {
            // These are input guard failures. The purchase writer has not run.
            ("storage_read_failed", GuardOutcome::Deadline)
        }
        crate::durability::DurabilityError::Unavailable => {
            ("unavailable", GuardOutcome::Unavailable)
        }
        _ => {
            operator_event(&format!(
                "event=command_guard_failed phase=input_guard guard={guard} error={error_text} command_type={} command_id={}",
                command.command_type, command.command_id,
            ));
            return Err(ServeEnd::command_recovery(woken, "command_guard_authority"));
        }
    };
    let event = if outcome == GuardOutcome::Unavailable {
        "command_guard_refused"
    } else {
        "command_guard_deferred"
    };
    operator_event(&format!(
        "event={event} phase=input_guard guard={guard} kind={kind} error={error_text} command_type={} command_id={}",
        command.command_type, command.command_id,
    ));
    Ok(outcome)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod consumable_recovery_tests {
    #[test]
    fn kooldown_receipt_is_ordered_and_keeps_the_spell_lane_until_reset() {
        let durability = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../durability/src/durability/item_use/concoction/kooldown_aid.rs"
        ));
        let (_, current) = durability
            .split_once("async fn find_kooldown_aid_receipt")
            .unwrap_or_default();
        let (current, _) = current
            .split_once("pub async fn commit_kooldown_aid")
            .unwrap_or_default();
        let (_, locked) = current
            .split_once("match assert_item_only_fence(")
            .unwrap_or_default();
        assert!(locked.contains("let result = read_receipt("));
        assert!(
            !current
                .split_once("match assert_item_only_fence(")
                .is_some_and(|(before, _)| before.contains("read_receipt("))
        );

        let owner = include_str!(
            "../../../../../dispatch-items/src/gameplay_transport/item_use/drome_cube/ports/kooldown_aid.rs"
        );
        let (_, recovery) = owner
            .split_once("Err(error) if item_use_commit_unknown(&error)")
            .unwrap_or_default();
        let (recovery, _) = recovery
            .split_once("Err(ItemUseError::Unavailable(_))")
            .unwrap_or_default();
        assert!(recovery.contains("current_kooldown_aid_receipt("));
        assert!(!recovery.contains("drop(permit"));
    }

    #[test]
    fn issued_consumables_preserve_the_use_ordinal_for_receipt_recovery() {
        let (wealth, fluid) =
            include_str!("../../../../../dispatch-items/src/gameplay_transport/item_use.rs")
                .split_once("async fn commit_fluid_at")
                .unwrap_or_default();
        let (_, wealth) = wealth.split_once("async fn item_use(").unwrap_or_default();
        let aid = include_str!(
            "../../../../../dispatch-items/src/gameplay_transport/item_use/drome_cube/ports/kooldown_aid.rs"
        );
        for owner in [wealth, fluid, aid] {
            assert!(
                owner.contains("ConsumableSettlement::IssuedUnknown"),
                "issued consumables must leave the ordinal pending when receipt reads fail"
            );
        }
        let channel = include_str!("command.rs");
        let (_, channel) = channel
            .split_once("fn check_pending_use_receipt")
            .unwrap_or_default();
        let (guard, _) = channel.split_once("fn guards").unwrap_or_default();
        assert!(guard.contains("ledger.awaiting_use_receipt("));
        assert!(include_str!("house_transfer.rs").contains("check_pending_use_receipt("));
    }
}

#[cfg(test)]
mod item_save_gate_tests {
    use super::*;
    use wire::chat::{ChatIntent, ChatRoom, ChatSpeechMode};

    fn waits(command_type: u32, payload: &[u8]) -> bool {
        let command = ClientCommandView {
            command_id: 1,
            command_type,
            payload,
        };
        !answers_from_memory(command_type)
            && !looks_past_memory(command, &SelectedCapabilities::NONE)
    }

    #[test]
    fn commands_that_meet_no_stored_item_wait_for_no_save() {
        for command_type in [
            wire::actor_motion::COMMAND_TYPE_MOUNT,
            wire::vip::COMMAND_TYPE_VIP_LIST,
            wire::vip::COMMAND_TYPE_VIP_CONSENT,
            wire::vip::COMMAND_TYPE_VIP_QUERY,
            wire::zones_nologout::COMMAND_TYPE_PLAYER_STATUS_QUERY,
            wire::personal_map_marks::COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY,
            wire::chat::console::COMMAND,
            wire::raid_schedule::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            wire::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
            wire::sanction_record::COMMAND_TYPE_SANCTION_RECORD_QUERY,
            wire::highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1,
            wire::highscores_catalogue::COMMAND_CATALOGUE,
            wire::highscores_catalogue::COMMAND_QUERY,
            wire::highscores_catalogue::COMMAND_BATTLEYE_CATALOGUE,
        ] {
            assert!(!waits(command_type, &[]), "command {command_type}");
        }
    }

    #[test]
    fn value_commands_wait_for_the_save() {
        for command_type in [
            wire::npc_service::COMMAND_TYPE_NPC_TALK_INTENT,
            wire::npc_service::COMMAND_TYPE_NPC_TRADE_INTENT,
            wire::npc_shop::COMMAND_TYPE_NPC_SHOP,
            wire::market::COMMAND_TYPE_MARKET,
            u32::from(wire::mail::COMMAND_TYPE_MAIL),
            wire::player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT,
            wire::depot::COMMAND_TYPE_DEPOT_INTENT,
            wire::stash::COMMAND_TYPE_STASH_INTENT,
            wire::item_forge::COMMAND_TYPE_ITEM_FORGE,
            wire::item_rotate::COMMAND_TYPE_ITEM_ROTATE,
            wire::house::COMMAND_TYPE_HOUSE_INTENT,
            wire::coin_transfer::COMMAND,
            // It raises the stored revision that the copies in memory were read under.
            wire::appearance::COMMAND_TYPE_APPEARANCE_CHANGE,
        ] {
            assert!(waits(command_type, &[]), "command {command_type}");
        }
    }

    #[test]
    fn only_chat_that_an_npc_may_answer_waits_for_the_save() {
        let text = || "hi".to_owned();
        let say = |mode| ChatIntent::Say { mode, text: text() };
        for (intent, expected) in [
            (say(ChatSpeechMode::Say), true),
            (say(ChatSpeechMode::Whisper), false),
            (say(ChatSpeechMode::Yell), false),
            (
                ChatIntent::Private {
                    recipient_name: "Other".to_owned(),
                    text: text(),
                },
                false,
            ),
            (
                ChatIntent::Room {
                    room: ChatRoom::Help,
                    text: text(),
                },
                false,
            ),
            (ChatIntent::OpenRoom(ChatRoom::Help), false),
            (ChatIntent::CloseRoom(ChatRoom::Help), false),
            (ChatIntent::Guild { text: text() }, false),
            (ChatIntent::Party { text: text() }, false),
        ] {
            let payload = wire::chat::encode_chat_intent(&intent).unwrap_or_default();
            assert!(!payload.is_empty(), "{intent:?} encodes");
            assert_eq!(
                waits(COMMAND_TYPE_CHAT_INTENT, &payload),
                expected,
                "{intent:?}"
            );
        }
        assert!(waits(COMMAND_TYPE_CHAT_INTENT, &[0xFF]));
    }
}

#[cfg(test)]
mod refused_route_tests {
    use super::*;

    async fn parks(command_type: u32, dispatch: fn() -> Result<Dispatch, ServeEnd>) -> bool {
        let command = ClientCommandView {
            command_id: 1,
            command_type,
            payload: &[],
        };
        crate::durability::track_holder_use(async {
            crate::durability::note_refused_checkout_for_test();
            matches!(
                park_refused_route(
                    command,
                    &SelectedCapabilities::NONE,
                    crate::gameplay_transport::current_write(),
                    dispatch()
                ),
                Ok(Dispatch::Retry(_))
            )
        })
        .await
    }

    fn unexplained() -> Result<Dispatch, ServeEnd> {
        Ok(Dispatch::Reply(CommandStatus::Rejected, Vec::new()))
    }

    fn unread() -> Result<Dispatch, ServeEnd> {
        Ok(Dispatch::Interrupted(WriteState::ReceiptReadFailed(
            crate::gameplay_transport::ReceiptReadFailure::Unavailable,
        )))
    }

    /// What a legacy USE owner returns for a refused spell lane.
    fn perhaps_issued() -> Result<Dispatch, ServeEnd> {
        let mut session = [1; 16];
        session[6] = 0x71;
        session[8] = 0x81;
        crate::foundation::GameSessionId::decode(&session)
            .ok()
            .and_then(|session| {
                let command = ClientCommandView {
                    command_id: 1,
                    command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                    payload: &[],
                };
                crate::gameplay_transport::PendingCommand::from_wire(session, command)
            })
            .map(|identity| Dispatch::Interrupted(WriteState::IssuedUnknown(identity)))
            .ok_or(ServeEnd::Disconnected)
    }

    fn unregistered() -> Result<Dispatch, ServeEnd> {
        Ok(Dispatch::Unregistered)
    }

    fn moved(outcome: wire::item_view::ItemMoveOutcome) -> Dispatch {
        Dispatch::ItemMove(outcome, Vec::new(), None)
    }

    #[tokio::test]
    async fn a_busy_holder_parks_every_outcome_without_a_reason() {
        let query = wire::animus_mastery::COMMAND_TYPE_ANIMUS_MASTERY_QUERY;
        assert!(parks(query, unexplained).await);
        assert!(parks(query, unregistered).await);
        assert!(parks(query, || Err(ServeEnd::Disconnected)).await);
        // A result that says something is the command's answer.
        assert!(
            !parks(query, || Ok(Dispatch::Reply(
                CommandStatus::Rejected,
                vec![1]
            )))
            .await
        );
        assert!(
            !parks(query, || Ok(Dispatch::Reply(
                CommandStatus::Accepted,
                Vec::new()
            )))
            .await
        );
        let item_use = oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
        assert!(parks(item_use, unread).await);
        assert!(matches!(perhaps_issued(), Ok(Dispatch::Interrupted(_))));
        assert!(parks(item_use, perhaps_issued).await);
        assert!(!parks(COMMAND_TYPE_ITEM_MOVE_INTENT, perhaps_issued).await);
        // A write that this attempt recorded as sent is never repeated.
        let sent = match perhaps_issued() {
            Ok(Dispatch::Interrupted(state)) => state,
            _ => WriteState::not_issued(),
        };
        let repeat = parks(item_use, perhaps_issued);
        assert!(
            !crate::gameplay_transport::with_command_write(sent, repeat)
                .await
                .0
        );
        // A receipt that could not be read behind the busy holder issued nothing, so every command
        // repeats it; `park_refused_route` proves that from the passes of the attempt.
        assert!(parks(COMMAND_TYPE_ITEM_MOVE_INTENT, unread).await);
        // A USE or a move refused without a rule may only have met the busy holder.
        let refused = || Ok(Dispatch::Use(UseOutcome::rejected()));
        assert!(parks(item_use, refused).await);
        let refused = || Ok(moved(wire::item_view::ItemMoveOutcome::Rejected));
        assert!(parks(COMMAND_TYPE_ITEM_MOVE_INTENT, refused).await);
        let too_far = || Ok(moved(wire::item_view::ItemMoveOutcome::TooFar));
        assert!(!parks(COMMAND_TYPE_ITEM_MOVE_INTENT, too_far).await);
        // These owners park a busy holder themselves.
        assert!(!parks(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, unregistered).await);
        assert!(!parks(COMMAND_TYPE_CHAT_INTENT, unexplained).await);
        // Without a refused holder a rejection is final.
        let command = ClientCommandView {
            command_id: 1,
            command_type: query,
            payload: &[],
        };
        assert!(matches!(
            crate::durability::track_holder_use(async {
                park_refused_route(
                    command,
                    &SelectedCapabilities::NONE,
                    WriteState::not_issued(),
                    unexplained(),
                )
            })
            .await,
            Ok(Dispatch::Reply(CommandStatus::Rejected, _))
        ));
    }

    /// A legacy USE owner that failed after nothing but reads, with no busy holder, is refused. A
    /// write that was sent keeps its unknown outcome.
    #[tokio::test]
    async fn a_use_that_only_read_is_refused_and_keeps_the_connection() {
        let command = ClientCommandView {
            command_id: 1,
            command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            payload: &[],
        };
        let attempt = |read: bool| {
            crate::durability::track_holder_use(async move {
                if read {
                    crate::durability::note_read_pass_for_test();
                }
                park_refused_route(
                    command,
                    &SelectedCapabilities::NONE,
                    crate::gameplay_transport::current_write(),
                    perhaps_issued(),
                )
            })
        };
        assert!(matches!(
            attempt(true).await,
            Ok(Dispatch::Use(outcome)) if outcome == UseOutcome::rejected()
        ));
        // Without a single pass nothing is proven, so the outcome stays unknown.
        assert!(matches!(
            attempt(false).await,
            Ok(Dispatch::Interrupted(WriteState::IssuedUnknown(_)))
        ));
        let sent = match perhaps_issued() {
            Ok(Dispatch::Interrupted(state)) => state,
            _ => WriteState::not_issued(),
        };
        assert!(matches!(
            crate::gameplay_transport::with_command_write(sent, attempt(true))
                .await
                .0,
            Ok(Dispatch::Interrupted(WriteState::IssuedUnknown(_)))
        ));
    }

    /// An owner that could not take the spell lane records a failed read and answers with a
    /// rejection. The attempt issued nothing, so it parks and the record is void. A failure
    /// from before the attempt is not its own to drop.
    #[tokio::test]
    async fn a_failed_read_of_a_proven_attempt_parks_and_is_forgotten() {
        use crate::gameplay_transport::{command_write, current_write, with_command_write};
        let command = ClientCommandView {
            command_id: 1,
            command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            payload: &[],
        };
        let attempt = |refused: bool| {
            crate::durability::track_holder_use(async move {
                let entered = current_write();
                if refused {
                    crate::durability::note_refused_checkout_for_test();
                }
                command_write::record_read_failed();
                matches!(
                    park_refused_route(
                        command,
                        &SelectedCapabilities::NONE,
                        entered,
                        Ok(Dispatch::Use(
                            crate::gameplay_transport::UseOutcome::rejected()
                        )),
                    ),
                    Ok(Dispatch::Retry(_))
                )
            })
        };
        let failed = WriteState::ReceiptReadFailed(
            crate::gameplay_transport::ReceiptReadFailure::Unavailable,
        );
        let clean = WriteState::not_issued();
        assert_eq!(
            with_command_write(clean, attempt(true)).await,
            (true, clean)
        );
        assert_eq!(
            with_command_write(clean, attempt(false)).await,
            (false, failed)
        );
        assert_eq!(
            with_command_write(failed, attempt(true)).await,
            (false, failed)
        );
    }

    /// Loot of the used corpse is not saved yet. The attempt gives way, unless it has written.
    #[tokio::test]
    async fn an_unsaved_corpse_parks_only_an_attempt_that_wrote_nothing() {
        use crate::gameplay_transport::{command_write, observe_parking, with_command_write};
        let sent = match perhaps_issued() {
            Ok(Dispatch::Interrupted(state)) => state,
            _ => WriteState::not_issued(),
        };
        assert!(!sent.is_not_issued());
        for (start, parks) in [(WriteState::not_issued(), true), (sent, false)] {
            let attempt =
                crate::durability::track_holder_use(async { command_write::park_unsaved_corpse() });
            let (_, busy) = observe_parking(with_command_write(start, attempt)).await;
            assert_eq!(busy.is_some(), parks);
        }
    }
}
