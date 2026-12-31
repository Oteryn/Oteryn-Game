//! The scope barrier belongs to the connection; the owner decides the transfer.
use super::*;
use crate::durability::house_transfer::HouseResidentAccess;
use crate::gameplay_transport::connection::routing::DecidedRoute as _;
use crate::gameplay_transport::house_podium::Approach;
use crate::gameplay_transport::raid_notices::ServerMessageConnection;
use crate::gameplay_transport::{PendingCommand, ReceiptOutcome, ReceiptReadFailure, WriteState};
use oteryn_gameplay_dispatch_core::gameplay_transport::house_eviction::HouseEviction;
use oteryn_protocol_oteryn::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE;
use oteryn_protocol_oteryn::house_podium::{COMMAND_QUERY, decode_item};
use oteryn_protocol_oteryn::house_transfer::{
    COMMAND_TYPE_HOUSE_TRANSFER, STATE_DOMAIN_HOUSE_SCOPE,
};
use oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;
use oteryn_protocol_oteryn::party::{
    CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1, DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1,
    PartyMembershipNotice, encode_party_membership_notice,
};
use oteryn_protocol_oteryn::refusal_detail::CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT;
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_ZONES_NOLOGOUT_V1, SERVER_MESSAGES_EMPTY_SNAPSHOT, STATE_DOMAIN_SERVER_MESSAGES,
};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::serve::house_transfer::refusal_payload;

pub(super) async fn execute<S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    permit: Option<InputPermit<'_>>,
) -> Result<(), ServeEnd> {
    let (next, payload) = match authority
        .house_transfer(session.admitted, command.command_id, command.payload)
        .await
        .into_result()
    {
        Ok(outcome) => outcome,
        Err(exit) => {
            drop(permit);
            let write = crate::gameplay_transport::current_write().observe(exit);
            if matches!(write, WriteState::ReceiptReadFailed(_)) {
                return Err(command::house_disconnected(
                    "house_transfer.execute.receipt_read",
                    "none",
                ));
            }
            let dispatch = super::wake_exit::resolve(
                &session.admitted,
                command,
                write,
                false,
                session.item_view.as_mut(),
            )?;
            return super::command::finish_unavailable(
                stream, authority, session, command, dispatch,
            )
            .await;
        }
    };
    drop(permit);
    let sequence = session
        .sequence
        .checked_add(1)
        .ok_or_else(|| command::house_disconnected("house_transfer.execute.sequence", "none"))?;
    let status = if next.is_some() {
        CommandStatus::Accepted
    } else {
        CommandStatus::Rejected
    };
    let fallback = refusal_payload(command.command_type, true, status, &payload);
    let payload = fallback
        .as_ref()
        .map_or(payload.as_slice(), |bytes| bytes.as_slice());
    let result = encode_command_result(
        session.generation,
        sequence,
        command.command_id,
        status,
        payload,
    )
    .map_err(|error| {
        command::house_disconnected(
            "house_transfer.execute.encode_result",
            format_args!("{error:?}"),
        )
    })?;
    session
        .commands
        .terminalize_with(command.command_id, &result, || {})
        .ok_or_else(|| command::house_disconnected("house_transfer.execute.terminalize", "none"))?;
    session.admitted.continuity.server_sequence = sequence;
    session.admitted.continuity.next_command_id = session.commands.next_command_id();
    session.sequence = sequence;
    if let Some(next) = next {
        session.admitted = next;
        crate::gameplay_transport::listener::transport_owner(session.admitted);
    }
    write_frame(stream, &result).await.map_err(|error| {
        command::house_disconnected(
            "house_transfer.execute.write_result",
            format_args!("{:?}", error.kind()),
        )
    })?;
    if next.is_some()
        && session
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1)
    {
        // A House has no Channel cadence: leaving the sound zone must stop its loop now.
        refresh::ambient_sound(stream, session, 0).await?;
    }
    match next {
        Some(_) => Err(ServeEnd::Transferred(Box::new(session.admitted))),
        None => Ok(()),
    }
}

pub(super) struct Join<'a> {
    pub(super) policy: LivenessPolicy,
    pub(super) integrity: &'a mut integrity::Integrity,
    pub(super) require_session_binding: bool,
    pub(super) deadline: Option<tokio::time::Instant>,
    pub(super) repaired_io: Option<spell_repair::RepairedIo>,
    /// The probes of this socket, kept current for the scope that follows.
    pub(super) liveness: &'a mut Liveness,
}

async fn emit_party_notices<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    admitted: &mut AdmittedSession,
) -> Result<(), ServeEnd> {
    // A busy holder keeps the notices queued for the next delivery.
    let Some(notices) = crate::durability::DurabilityRoot::with_background_holder(
        authority.take_party_membership_notices(*admitted),
    )
    .await
    else {
        return Ok(());
    };
    let mut sequence = admitted.continuity.server_sequence;
    for notice in notices {
        let Some(member_handle) =
            crate::gameplay_transport::party_command::party_notice_handle(*admitted, &notice)
        else {
            continue;
        };
        let payload = encode_party_membership_notice(PartyMembershipNotice {
            member_handle,
            change: notice.change,
        })
        .map_err(|_| command::house_disconnected("house_transfer.party_notices.encode", "none"))?;
        zones_nologout_transport::emit_delta(
            stream,
            admitted,
            &mut sequence,
            DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1,
            &payload,
        )
        .await
        .ok_or_else(|| command::house_disconnected("house_transfer.party_notices.write", "none"))?;
    }
    Ok(())
}

/// House custody serves commands within the admitted House scope.
// Keep the House coroutine's construction out of the Channel poll frame.
#[inline(never)]
pub(super) fn start<'a, 'root: 'a, S, A>(
    stream: &'a mut S,
    admitted: AdmittedSession,
    authority: &'a A,
    root_authority: &'root A,
    server_messages: &'a mut Option<ServerMessageConnection<'root, A>>,
    join: Join<'a>,
    leftover: &'a mut Option<FrameReader>,
) -> std::pin::Pin<Box<impl Future<Output = Result<AdmittedSession, Box<ConnectionEnd>>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(serve_until_exit(
        stream,
        admitted,
        authority,
        root_authority,
        server_messages,
        join,
        leftover,
    ))
}

/// Prepares the House services, again when the busy holder ended one of their reads before the
/// join deadline (the appearance read has a shorter window of its own). The reads publish
/// nothing and `staged` takes only a complete preparation. Any other failure is final.
async fn prepare_services<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    staged: &mut AdmittedSession,
) -> Result<
    (
        house_hireling::State,
        Vec<crate::gameplay_transport::item_view::ItemViewSnapshotDomain>,
    ),
    ServeEnd,
> {
    use crate::gameplay_transport::AdmissionRetryBudget;
    let budget = authority
        .admission_durability_root()
        .map(AdmissionRetryBudget::for_initial_read);
    loop {
        let mut attempt = *staged;
        let (prepared, refused) = crate::durability::observe_checkout_refusal(Box::pin(
            house_hireling::State::prepare(authority, actor, &mut attempt),
        ))
        .await;
        let end = match prepared {
            Ok(ready) => {
                *staged = attempt;
                return Ok(ready);
            }
            Err(end) => end,
        };
        let repeat = match budget.as_ref().filter(|_| refused.is_some()) {
            Some(budget) => {
                budget
                    .retries_unavailable(super::super::AdmissionRefusal::Unavailable)
                    .await
            }
            None => false,
        };
        if !repeat {
            return Err(end);
        }
    }
}

/// Pause before access is read again after an unanswered read or an exit that was refused.
const EVICTION_RETRY: Duration = Duration::from_secs(1);

/// Moves a resident without access to the Channel. `Ok(true)`: `admitted` is the Channel session
/// and the client has the scope change.
async fn evict<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    admitted: &mut AdmittedSession,
    generation: u64,
) -> Result<bool, ServeEnd> {
    let (next, barrier) = match authority.evict_from_house(*admitted).await {
        HouseEviction::Stays => return Ok(false),
        HouseEviction::Unknown => {
            return Err(command::house_disconnected(
                "house_transfer.evict.outcome",
                "none",
            ));
        }
        HouseEviction::Left { next, barrier } => (next, barrier),
    };
    let sequence = admitted.continuity.server_sequence.checked_add(1);
    // The exit is durable: from here on a failure ends the connection of the Channel session.
    *admitted = *next;
    crate::gameplay_transport::listener::transport_owner(*admitted);
    let (Some(sequence), Some(payload)) = (sequence, barrier) else {
        // This client cannot adopt a new scope that it did not ask for; it reconnects outside.
        return Err(command::house_disconnected(
            "house_transfer.evict.barrier",
            "none",
        ));
    };
    let frames = encode_single_chunk_snapshot(
        generation,
        sequence,
        sequence,
        &[DomainSnapshot {
            domain_id: STATE_DOMAIN_ACTIVITY_SCOPE,
            revision: 1,
            snapshot_type: 1,
            payload: &payload,
        }],
    )
    .map_err(|_| command::house_disconnected("house_transfer.evict.encode", "none"))?;
    for frame in frames {
        write_frame(stream, &frame)
            .await
            .map_err(|_| command::house_disconnected("house_transfer.evict.write", "none"))?;
    }
    super::outbound::delivered(stream)
        .await
        .map_err(|_| command::house_disconnected("house_transfer.evict.flush", "none"))?;
    Ok(true)
}

#[cfg(test)]
pub(super) async fn serve<'a, S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    admitted: AdmittedSession,
    authority: &A,
    root_authority: &'a A,
    server_messages: &mut Option<ServerMessageConnection<'a, A>>,
    join: Join<'_>,
) -> Result<AdmittedSession, Box<ConnectionEnd>> {
    serve_until_exit(
        stream,
        admitted,
        authority,
        root_authority,
        server_messages,
        join,
        &mut None,
    )
    .await
}

/// `leftover` gets the unread input when the server moved the resident out by itself.
async fn serve_until_exit<'a, S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    mut admitted: AdmittedSession,
    authority: &A,
    root_authority: &'a A,
    server_messages: &mut Option<ServerMessageConnection<'a, A>>,
    join: Join<'_>,
    leftover: &mut Option<FrameReader>,
) -> Result<AdmittedSession, Box<ConnectionEnd>> {
    let Join {
        policy,
        integrity,
        require_session_binding,
        deadline: join_deadline,
        repaired_io,
        liveness,
    } = join;
    let generation = admitted.continuity.connection_generation;
    let selected = admitted.continuity.selected_capabilities;
    let mut staged = admitted;
    let mut snapshot_started = false;
    // Names the read that refused the join; the client is told only the code.
    let mut stage = "scope_ack";
    let bootstrap = async {
        // Each read below waits for a busy holder on its own, within the join deadline, but
        // gives its queue place up when it ends. One place over all of them keeps owners
        // refused later from passing between two reads and spending the whole join window.
        let place = authority.admission_durability_root().and_then(|root| {
            root.holder_waiter_by(Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW)
        });
        let (_, projection) = authority
            .house_scope_ack(staged)
            .await
            .map_err(|_| {
                command::house_disconnected("house_transfer.join.scope_ack_error", "none")
            })?
            .ok_or_else(|| {
                command::house_disconnected("house_transfer.join.scope_ack_none", "none")
            })?;
        let sequence = staged
            .continuity
            .server_sequence
            .checked_add(1)
            .ok_or_else(|| command::house_disconnected("house_transfer.join.sequence", "none"))?;
        let actor = staged
            .runtime_actor
            .ok_or_else(|| command::house_disconnected("house_transfer.join.actor", "none"))?;
        stage = "services";
        let (mut services, mut item_domains) =
            prepare_services(authority, actor, &mut staged).await?;
        if selected.domain_selected(STATE_DOMAIN_WORLD_OBJECT_OVERLAY) {
            // The House has no legacy Channel door overlay. The join still needs
            // a complete empty domain unless the negotiated map replaces it.
            item_domains.push(
                crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
                    domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    revision: 0,
                    snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    payload: encode_world_object_overlay_snapshot(&[]).map_err(|_| {
                        command::house_disconnected("house_transfer.join.encode_overlay", "none")
                    })?,
                },
            );
            staged.continuity.overlay_revision = 0;
        }
        stage = "cooldowns";
        super::cooldowns::snapshot(
            authority,
            &staged,
            services.cooldowns.as_mut(),
            &mut item_domains,
        )
        .await?;
        stage = "cyclopedia_tracker";
        cyclopedia_tracker::snapshot(authority, staged, &mut item_domains).await?;
        stage = "quick_loot";
        crate::gameplay_transport::quick_loot::append_filter_snapshot(
            authority,
            staged,
            &mut item_domains,
        )
        .await
        .map_err(|()| command::house_disconnected("house_transfer.join.quick_loot", "none"))?;
        // The first join of this socket is a login into the House: nothing was sent before it.
        let login = server_messages.is_none();
        let mut combat_sent = None;
        if login {
            stage = "login";
            combat_sent = Box::pin(house_login::complete(
                authority,
                actor,
                &mut staged,
                &mut item_domains,
            ))
            .await?;
        }
        drop(place);
        stage = "snapshot";
        let mut domains = vec![DomainSnapshot {
            domain_id: STATE_DOMAIN_HOUSE_SCOPE,
            revision: 1,
            snapshot_type: 1,
            payload: &projection,
        }];
        if selected.contains(CAPABILITY_ZONES_NOLOGOUT_V1) {
            domains.push(DomainSnapshot {
                domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                revision: staged.continuity.server_message_revision,
                snapshot_type: 1,
                payload: SERVER_MESSAGES_EMPTY_SNAPSHOT,
            });
        }
        domains.extend(item_domains.iter().map(|domain| DomainSnapshot {
            domain_id: domain.domain_id,
            revision: domain.revision,
            snapshot_type: domain.snapshot_type,
            payload: &domain.payload,
        }));
        services.appearance_domain(&mut domains);
        if login {
            domains.extend(server_save_countdown_transport::snapshot(&staged));
            domains.extend(tutorial_notices_transport::snapshot(&staged));
        }
        // A login carries every selected domain, which can need more than one chunk.
        let snapshot = encode_snapshot(
            staged.continuity.connection_generation,
            sequence,
            sequence,
            &domains,
        )
        .map_err(|_| command::house_disconnected("house_transfer.join.encode_snapshot", "none"))?;
        stage = "snapshot_fence";
        let fence = authority
            .join_snapshot_fence(actor, staged)
            .await
            .ok_or_else(|| {
                command::house_disconnected("house_transfer.join.snapshot_fence", "none")
            })?;
        stage = "snapshot_write";
        write_join_snapshot(stream, fence, &snapshot, &mut snapshot_started, policy)
            .await
            .ok_or_else(|| {
                command::house_disconnected("house_transfer.join.write_snapshot_stopped", "none")
            })?
            .map_err(|_| {
                command::house_disconnected("house_transfer.join.write_snapshot", "none")
            })?;
        staged.continuity.server_sequence = sequence;
        if let Some((revision, state)) = combat_sent {
            staged.continuity.combat.snapshot_sent(revision, state);
        }
        let motd_was_sent = staged.continuity.server_motd_sent;
        zones_nologout_transport::delivered(&mut staged);
        let npc_active = item_domains
            .iter()
            .any(|domain| domain.domain_id == STATE_DOMAIN_NPC_CONVERSATION);
        // A retained idle owner survives a House handoff or transport retry.
        // Only a genuinely fresh recovered actor needs its initial clock value.
        if staged.continuity.gameplay_idle.last_activity().is_none() {
            staged
                .continuity
                .gameplay_idle
                .activity(authority.gameplay_idle_now());
        }
        authority.observe_gameplay_idle(staged);
        if server_messages.is_none() {
            *server_messages = Some(
                ServerMessageConnection::join(root_authority, staged).ok_or_else(|| {
                    command::house_disconnected("house_transfer.join.server_messages", "none")
                })?,
            );
            // A login recovered into House custody joins here first; the
            // Channel join after the House exit no longer sees an unsent MOTD.
            if !motd_was_sent {
                root_authority.server_modal_login_notice(staged).await;
            }
        }
        Ok::<_, ServeEnd>((services, npc_active))
    };
    let (mut services, npc_active) = match join_stage(join_deadline, bootstrap).await {
        Some(Ok(ready)) => {
            admitted = staged;
            ready
        }
        Some(Err(_)) | None if join_deadline.is_some() && !snapshot_started => {
            crate::gameplay_transport::operator_event(&format!(
                "event=join_preparation_refused reason_code={} cause=house_{stage}",
                FoundationProtocolError::SessionJoinUnavailable.code(),
            ));
            // A player whose access ended while they were away cannot join this House again.
            // The exit frees the tile now, and the next connection starts at the entrance.
            if authority.house_access(admitted).await == HouseResidentAccess::Lost
                && let HouseEviction::Left { next, .. } =
                    Box::pin(authority.evict_from_house(admitted)).await
            {
                admitted = *next;
                crate::gameplay_transport::listener::transport_owner(admitted);
            }
            return Err(Box::new(
                join_unavailable_by(stream, admitted, generation, join_deadline).await,
            ));
        }
        Some(Err(end)) => return Err(Box::new(end.finish(admitted))),
        None => {
            return Err(Box::new(
                command::house_disconnected("house_transfer.join.stage_timeout", "none")
                    .finish(admitted),
            ));
        }
    };
    if npc_active {
        super::setup::recovered_npc_reply(stream, authority, &mut admitted, join_deadline, policy)
            .await
            .map_err(|end| Box::new(end.finish(admitted)))?;
    }
    let mut commands = crate::gameplay_transport::session_ingress::SessionCommandStream::open(
        authority.session_commands(),
        &admitted,
    )
    .ok_or_else(|| {
        Box::new(
            command::house_disconnected("house_transfer.join.command_stream", "none")
                .finish(admitted),
        )
    })?;
    let mut podium = None::<PodiumWalk>;
    let (frames, mut cadence) = repaired_io.unwrap_or_else(|| {
        let mut cadence = tokio::time::interval_at(
            tokio::time::Instant::now() + policy.interval,
            policy.interval,
        );
        cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        (FrameReader::default(), cadence)
    });
    let mut queue = house_hireling::step::Queue::with_frames(frames)
        .bound_to(admitted, require_session_binding);
    let mut evicted = false;
    let run = async {
        let mut service_cadence = tokio::time::interval_at(
            tokio::time::Instant::now() + std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(1),
        );
        service_cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut next_staff_refresh = tokio::time::Instant::now() + VISIBILITY_REFRESH;
        let mut deferred_timer = None;
        let mut final_podium_reply = None;
        // Zero, so a change between the entry and this loop is noticed as well.
        let mut seen_access_changes = Some(0);
        let mut next_access_read = Instant::now();
        let mut leaving = false;
        loop {
            let settling_podium = final_podium_reply.is_some();
            let finish_podium = || house_hireling::step::Event::PodiumWalk(ParkWake::Paced);
            let timer_was_deferred = deferred_timer.is_some();
            if settling_podium {
                // A continuously ready input poll still shares the task budget.
                tokio::task::consume_budget().await;
            }
            let event = if final_podium_reply
                .as_ref()
                .is_some_and(|(_, drain_until)| Instant::now() >= *drain_until)
            {
                Ok(finish_podium())
            } else if let Some(timer) = deferred_timer.take() {
                Ok(timer)
            } else {
                if !settling_podium {
                    let mut sequence = admitted.continuity.server_sequence;
                    tokio::time::timeout(policy.interval,
                        zones_nologout_transport::drain(stream, authority, &mut admitted, &mut sequence),
                    ).await.map_err(|_| {
                        crate::gameplay_transport::tcp_tls::record_write_timeout();
                        ServeEnd::ControlLost("server_message_timeout")
                    })?
                    .ok_or_else(|| command::house_disconnected("house_transfer.serve.server_messages_drain", "none"))?;
                }
                let mut input = std::pin::pin!(queue.next(
                    stream,
                    generation,
                    &mut cadence,
                    &mut service_cadence,
                    authority.item_move_holder_root(),
                    podium.as_ref().and_then(|walk| walk.waiter.as_ref()),
                ));
                let mut notices = std::pin::pin!(authority.server_messages_changed(admitted));
                let poll_input = std::future::poll_fn(|cx| {
                    if let std::task::Poll::Ready(event) = input.as_mut().poll(cx) {
                        return std::task::Poll::Ready(Some(event));
                    }
                    if settling_podium {
                        return std::task::Poll::Ready(Some(Ok(finish_podium())));
                    }
                    notices.as_mut().poll(cx).map(|()| None)
                });
                let ready = if settling_podium {
                    // Check socket readiness independently of Tokio's cooperative budget.
                    tokio::task::unconstrained(poll_input).await
                } else {
                    poll_input.await
                };
                match ready {
                    Some(event) => event,
                    None => continue,
                }
            };
            let mut end_after_podium = None;
            let event = match event {
                Ok(event) => event,
                Err(end) if settling_podium => {
                    end_after_podium = Some(end);
                    finish_podium()
                }
                Err(end) => return Err(end),
            };
            let mut priority_reply = None;
            let mut successor_before_walk = false;
            let podium_due = matches!(event, house_hireling::step::Event::PodiumWalk(_));
            let event = if !settling_podium && !timer_was_deferred
                && !matches!(event, house_hireling::step::Event::Input(_))
                && let Some(input) = queue.ready_input(stream, generation, podium_due).await
            {
                if matches!(
                    command_session_matches(&input.frame, admitted, require_session_binding),
                    Ok(true)
                ) && let Ok(command) = decode_wire_envelope(&input.frame)
                    .and_then(|envelope| envelope.client_command(generation))
                    && command.command_id == commands.next_command_id()
                    && matches!(
                        super::command::selected_for_controller(authority, admitted, command).await,
                        Ok(true)
                    )
                {
                    successor_before_walk = podium_due
                        && podium.as_ref().is_some_and(|walk| {
                            walk.command_id.checked_add(1) == Some(command.command_id)
                        });
                    if crate::durability::command_replay::ReceiptKey::covers(command.command_type) {
                        priority_reply = Some(super::command::probe_receipt(authority, &admitted, command).await)
                            .filter(|probe| successor_before_walk || !matches!(probe.outcome, Ok(ReceiptOutcome::NotIssued)));
                    }
                }
                if priority_reply.is_some() || successor_before_walk {
                    // Periodic ticks were already consumed by the queue. A walk stays
                    // scheduled there until it runs or a successor command cancels it.
                    if matches!(
                        event,
                        house_hireling::step::Event::Probe | house_hireling::step::Event::Services
                    ) {
                        deferred_timer = Some(event);
                    }
                    house_hireling::step::Event::Input(input.dispatch())
                } else {
                    queue.return_input(input);
                    event
                }
            } else {
                event
            };
            if matches!(event, house_hireling::step::Event::Probe)
                || (!settling_podium && matches!(event, house_hireling::step::Event::PodiumWalk(_)))
            {
                refresh_staff_if_due(authority, admitted, &mut next_staff_refresh).await?;
            }
            let access_changes = authority.house_access_changes(admitted);
            if !leaving
                && !settling_podium
                && seen_access_changes != Some(access_changes)
                && Instant::now() >= next_access_read
            {
                match authority.house_access(admitted).await {
                    HouseResidentAccess::Keeps => seen_access_changes = Some(access_changes),
                    HouseResidentAccess::Lost => leaving = true,
                    HouseResidentAccess::Unknown => {
                        next_access_read = Instant::now() + EVICTION_RETRY;
                    }
                }
            }
            // Until the answer is known and until the exit, this resident writes nothing.
            let access_in_doubt = leaving || seen_access_changes != Some(access_changes);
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
            } = match event {
                house_hireling::step::Event::Services if access_in_doubt => {
                    // The periodic reads need House access, so they wait for the exit.
                    if leaving
                        && podium.is_none()
                        && final_podium_reply.is_none()
                        && queue.is_quiet()
                    {
                        if Box::pin(evict(stream, authority, &mut admitted, generation)).await? {
                            evicted = true;
                            return Ok(admitted);
                        }
                        // Ask again before the next attempt: the owner may have let them back in.
                        leaving = false;
                        seen_access_changes = None;
                        next_access_read = Instant::now() + EVICTION_RETRY;
                    }
                    house_hireling::step::services_completed(&mut service_cadence);
                    continue;
                }
                house_hireling::step::Event::Services => {
                    authority.retry_house_login_awards(admitted).await;
                    if let Err(end) = services.tick(stream, authority, &mut admitted).await {
                        // A list can change without a mark in this process, for example through
                        // a guild or from another Channel.
                        if authority.house_access(admitted).await != HouseResidentAccess::Lost {
                            return Err(end);
                        }
                        leaving = true;
                    }
                    house_hireling::step::services_completed(&mut service_cadence);
                    continue;
                }
                house_hireling::step::Event::Probe => {
                    if tokio::time::timeout(
                        crate::durability::DB_PASS_DEADLINE,
                        authority.account_closure_check(admitted),
                    )
                    .await
                    .map_err(|_| {
                        command::house_disconnected("house_transfer.serve.idle_expiry_error", "elapsed")
                    })? {
                        return Err(command::house_disconnected(
                            "house_transfer.serve.idle_expired",
                            "expired",
                        ));
                    }
                    let probe = liveness
                        .tick()
                        .map_err(|_| ServeEnd::ControlLost("house_transfer"))?;
                    let frame = encode_liveness_probe(generation, probe)
                        .map_err(|_| command::house_disconnected("house_transfer.serve.encode_probe", "none"))?;
                    write_frame(stream, &frame)
                        .await
                        .map_err(|_| command::house_disconnected("house_transfer.serve.write_probe", "none"))?;
                    if selected.contains(CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1) {
                        tokio::time::timeout(
                            policy.interval,
                            emit_party_notices(stream, authority, &mut admitted),
                        )
                        .await
                        .map_err(|_| ServeEnd::ControlLost("updates_timeout"))??;
                    }
                    continue;
                }
                house_hireling::step::Event::PodiumWalk(wake) => {
                    let walk = podium.as_mut().ok_or_else(|| command::house_disconnected("house_transfer.serve.podium_walk", "none"))?;
                    let turn = if let Some((dispatch, _)) = final_podium_reply.take() {
                        PodiumTurn::Finish(dispatch)
                    } else if wake == ParkWake::Expired {
                        PodiumTurn::Finish(walk.refusal(&admitted)?)
                    } else {
                        match walk.advance(stream, authority, &mut services, &mut admitted).await {
                            Ok(turn) => turn,
                            Err(end) => {
                                let refusal = walk.refusal(&admitted)?;
                                walk.retain_result(&mut admitted, &mut commands, refusal)?;
                                podium = None;
                                return Err(end);
                            }
                        }
                    };
                    match turn {
                        PodiumTurn::Wait(due) => {
                            if let Some(deadline) = walk.busy_deadline {
                                queue.set_podium_park(due, deadline);
                            } else {
                                queue.set_podium_due(Some(due));
                            }
                        }
                        PodiumTurn::Park { earliest, deadline } => {
                            queue.set_podium_park(earliest, deadline);
                        }
                        PodiumTurn::ReadComplete(dispatch) => {
                            // Classify ready retries while this query is pending and its
                            // predecessor's result is still retained. Keep the successor held
                            // and give the entire drain one command window.
                            let drain_until = Instant::now() + crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
                            queue.set_podium_due(Some(drain_until));
                            final_podium_reply = Some((dispatch, drain_until));
                        }
                        PodiumTurn::Finish(dispatch) => {
                            integrity.observe(&dispatch);
                            walk.finish(stream, &mut admitted, &mut commands, dispatch)
                                .await?;
                            podium = None;
                            queue.set_podium_due(None);
                            if let Some(end) = end_after_podium {
                                return Err(end);
                            }
                        }
                    }
                    continue;
                }
                house_hireling::step::Event::Input(input) => input,
            };
            let envelope = decode_wire_envelope(&frame).map_err(ServeEnd::Closed)?;
            if liveness.answers_previous_scope(&envelope) {
                continue;
            }
            if envelope.connection_generation() != generation {
                return Err(ServeEnd::Closed(
                    FoundationProtocolError::StaleConnectionGeneration,
                ));
            }
            if envelope.message_type() == MessageType::LivenessAck {
                liveness
                    .ack_applied(
                        authority,
                        &admitted,
                        envelope
                            .liveness_ack(generation)
                            .map_err(ServeEnd::Closed)?,
                    )
                    .map_err(ServeEnd::Closed)?;
                continue;
            }
            if !command_session_matches(&frame, admitted, require_session_binding)
                .map_err(ServeEnd::Closed)?
            {
                continue;
            }
            let command = envelope
                .client_command(generation)
                .map_err(ServeEnd::Closed)?;
            if let Some(successor) = podium.as_ref().and_then(|walk| walk.command_id.checked_add(1))
                && ((settling_podium && command.command_id >= successor)
                    || (command.command_id == successor && !admitted.continuity.selected_capabilities.command_selected(command.command_type)))
            {
                // Keep the successor in wire order until the walk settles its reservation.
                queue.hold_for_podium(frame, arrived_while_buffered, received_at, successor);
                continue;
            }
            let admission = admission.map(|admission| *admission).or_else(|| {
                queue.admit_due_step_retry(authority, command.command_id, |cutoff| {
                    integrity.reserve_if_delayed_past(cutoff)
                })
            });
            let mut admission = super::command::admit_frame(
                authority, integrity, admission, priority_reply.as_ref(),
            ).await;
            admission.holder_turned |= park == Some(ParkWake::Turn);
            // The ordinary refusal answers everything else than a way out.
            let mut limited = admission.limited
                || (access_in_doubt
                    && !matches!(
                        command.command_type,
                        COMMAND_TYPE_LOGOUT_INTENT | COMMAND_TYPE_HOUSE_TRANSFER
                    ));
            let command_selected =
                super::command::selected_for_controller(authority, admitted, command)
                    .await
                    .inspect_err(|_| {
                        if buffered_original {
                            super::command::retain_store_read_refusal(&mut commands, &admitted, command, write);
                        }
                    })?;
            // A selected successor cancels a reserved automatic action before dispatch.
            // Retransmissions stay attached to the original reservation.
            if command_selected
                && let Some(walk) = podium.as_ref()
                && walk.command_id.checked_add(1) == Some(command.command_id)
            {
                let refusal = walk.refusal(&admitted)?;
                walk.finish(stream, &mut admitted, &mut commands, refusal)
                    .await?;
                podium = None;
                queue.set_podium_due(None);
            }
            let new_command = command.command_id == commands.next_command_id();
            let retry_receipt = park == Some(ParkWake::Turn) && admission.receipt_pending;
            let recovering = buffered_original && write.has_issued_write();
            let recovery_deadline = admission.recovery_turn(park);
            let replayed = if !command_selected {
                None
            } else if recovering {
                if let Some(deadline) = recovery_deadline {
                    Some(super::stash_recovery::probe_issued(authority, &admitted, command, deadline).await)
                } else {
                    None
                }
            } else if priority_reply.is_some() || successor_before_walk {
                priority_reply.map(|probe| probe.outcome)
                    .filter(|receipt| !matches!(receipt, Ok(ReceiptOutcome::NotIssued)))
            } else if (new_command || retry_receipt) && park != Some(ParkWake::Expired) {
                let receipt = routing::receipt::replay(authority, &admitted, command, admission.receipt_deadline)
                    .await;
                Some(receipt).filter(|receipt| !matches!(receipt, Ok(ReceiptOutcome::NotIssued)))
            } else {
                None
            };
            if park.is_none()
                && !super::command::fresh_read_refusal(command.command_type)
                && matches!(replayed, Some(Ok(ReceiptOutcome::ReceiptReadFailed(_))))
                && !super::command::terminal_use_on_read_failure(
                    authority,
                    selected,
                    command,
                    services.items.as_ref(),
                    services.containers.as_ref(),
                    services.world_map.as_ref(),
                ).await
            {
                return Err(command::house_disconnected("house_transfer.serve.replay_check", "none"));
            }
            let refreshed = new_command && command_selected && replayed.is_none()
                && refresh_staff_if_due(authority, admitted, &mut next_staff_refresh).await?;
            match commands
                .begin_command(
                    command,
                    &admitted,
                    admitted.continuity.server_sequence,
                    buffered_original,
                )
                .map_err(|(e, _)| ServeEnd::Closed(e))?
            {
                crate::gameplay_transport::session_ingress::CommandAction::Pending => continue,
                crate::gameplay_transport::session_ingress::CommandAction::Replay(frame, binding) => {
                    Box::pin(super::outbound::replay(
                        stream, authority, &mut admitted, command, frame, &binding,
                        routing::item_look::LookViews { items: services.items.as_ref(), visibility: None },
                    )).await?;
                    continue;
                }
                crate::gameplay_transport::session_ingress::CommandAction::ReplayControl(frame) => {
                    write_frame(stream, &frame)
                        .await
                        .map_err(|_| command::house_disconnected("house_transfer.serve.write_replay", "none"))?;
                    continue;
                }
                crate::gameplay_transport::session_ingress::CommandAction::Execute => {}
            }
            let replayed = match replayed {
                Some(Ok(receipt)) => receipt.route_if_not_issued(&mut write),
                Some(Err(busy)) => {
                    admission.receipt_pending |= !recovering;
                    if write.is_not_issued() {
                        commands.buffer_guard(command);
                    }
                    queue.park(super::command::park_retry(
                        &mut commands,
                        frame,
                        generation,
                        received_at,
                        deadline,
                        admission,
                        holder_waiter,
                        write,
                        authority.item_move_holder_root(),
                        busy,
                    )?);
                    continue;
                }
                None => None,
            };
            admission.receipt_pending = false;
            if !command_selected {
                super::command::refuse_unselected(stream, &mut admitted, &mut commands, command)
                    .await?;
                continue;
            }
            #[cfg(test)]
            let replayed =
                super::wake_exit_matrix::probe(authority, &admitted, command).or(replayed);
            let expired = park == Some(ParkWake::Expired);
            limited |= expired;
            // A successful staff refresh rebases the fresh attempt's execution window.
            // If it has to buffer or park, the original retry cutoff still applies.
            let retry_until = deadline;
            let dispatched_at = if refreshed && park.is_none() {
                Instant::now()
            } else {
                dispatched_at
            };
            let deadline = if retry_receipt {
                admission.receipt_deadline
            } else if matches!(park, Some(ParkWake::Turn | ParkWake::Expired)) {
                admission.execution_deadline.unwrap_or(retry_until).min(retry_until)
            } else {
                dispatched_at
                    + if command.command_type == COMMAND_TYPE_LOGOUT_INTENT {
                        crate::durability::ROOT_RECOVERY_WINDOW
                    } else {
                        crate::gameplay_transport::COMMAND_HOLDER_WINDOW
                    }
            };
            admission.execution_deadline = Some(deadline);
            // Only the input guard of a House transfer outlasts the ordinary window: it waits with
            // the shared input permit alone. A later step can hold the spell lane while it waits.
            let is_transfer = command.command_type == COMMAND_TYPE_HOUSE_TRANSFER && park.is_none();
            let guard_deadline = if is_transfer {
                dispatched_at + crate::durability::ROOT_RECOVERY_WINDOW
            } else {
                deadline
            };
            let receipt_result = replayed.is_some();
            if !new_command {
                refresh_staff_if_due(authority, admitted, &mut next_staff_refresh).await.inspect_err(|_| {
                    super::command::retain_store_read_refusal(&mut commands, &admitted, command, write);
                })?;
            }
            let issued_item = command_selected && recovery_deadline.is_some() && super::command::item_receipt(command.command_type);
            let permit_deadline = recovery_deadline.unwrap_or(deadline);
            let podium_query = command_selected && command.command_type == COMMAND_QUERY;
            let podium_read = podium_query || (command_selected &&
                command.command_type == oteryn_protocol_oteryn::house_podium::COMMAND_PROJECTION);
            let is_item_move = command.command_type == COMMAND_TYPE_ITEM_MOVE_INTENT;
            let negotiated_house_move = is_item_move
                && selected.contains(CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1);
            let is_forge = crate::gameplay_transport::item_forge::is_command(command.command_type);
            let is_proficiency_receipt = command.command_type == COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT;
            let packed_trade = routing::npc_trade::packed_command(&selected, command);
            let store_command = super::command::store_prewrite_command(command.command_type);
            use super::command::GuardOutcome;
            let (mut permit, mut guard) = if ((limited || recovering) && !issued_item) || receipt_result {
                (None, GuardOutcome::Ready)
            } else {
                match crate::gameplay_transport::within_operation(
                    permit_deadline,
                    Box::pin(authority.enter_input(admitted.game_session_id)),
                )
                .await
                {
                    Ok(permit) if Instant::now() < permit_deadline => (permit, GuardOutcome::Ready),
                    Ok(_) | Err(_) if packed_trade || podium_read => (None, GuardOutcome::Deadline),
                    Ok(_) => (None, GuardOutcome::Ready),
                    Err(_) if negotiated_house_move || is_forge || is_proficiency_receipt || store_command || park.is_some() => {
                        (None, GuardOutcome::Ready)
                    }
                    Err(_) => return Err(command::house_disconnected("house_transfer.serve.input_permit", "none")),
                }
            };
            let replay = if permit.is_some()
                && (!limited || issued_item)
                && buffered_original
                && command_selected
                && super::command::item_receipt(command.command_type)
            {
                let (replayed, replay_write) = with_issued_command(
                    write,
                    admitted.game_session_id,
                    command,
                    crate::gameplay_transport::SQL_RETRY_UNTIL.scope(
                        permit_deadline,
                        crate::gameplay_transport::within_operation(
                            permit_deadline,
                            crate::gameplay_transport::detect_parked_command(Box::pin(
                                services.replay_item(authority, &mut admitted, command),
                            )),
                        ),
                    ),
                )
                .await;
                write = replay_write;
                match replayed {
                    Ok(Ok(replay)) => replay.route_if_not_issued(&mut write).or_else(|| {
                        issued_item.then_some(Dispatch::Interrupted(write))
                    }),
                    Err(_) => Some(Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                        ReceiptReadFailure::Deadline,
                    ))),
                    Ok(Err(busy)) => {
                        queue.park(super::command::park_retry(
                            &mut commands,
                            frame,
                            generation,
                            received_at,
                            retry_until,
                            admission,
                            holder_waiter,
                            write,
                            authority.item_move_holder_root(),
                            busy,
                        )?);
                        continue;
                    }
                }
            } else {
                None
            };
            if replay.is_none() && replayed.is_none() && buffered_original
                && write.is_not_issued() && commands.requires_receipt(command.command_id)
            {
                return Err(ServeEnd::CommandRecovery("command_receipt_unresolved"));
            }
            if replay.is_none() && permit.is_some() {
                let guards = Box::pin(crate::gameplay_transport::detect_parked_command(
                    super::command::guards(authority, &mut admitted, command, park.is_some(), None),
                ));
                let owner_classifies_commit = packed_trade || is_forge;
                let guarded = if owner_classifies_commit {
                    Ok(crate::durability::with_holder_deadline(deadline, guards).await)
                } else {
                    crate::gameplay_transport::within_operation(guard_deadline, guards).await
                };
                guard = match guarded
                {
                    Ok(Ok(result)) => {
                        let result = result.map_err(|end| {
                            super::command::retain_guard_refusal(&mut commands, &admitted, command, write, end)
                        })?;
                        // A busy holder that used the whole window keeps its busy refusal, as on a
                        // Channel; only item moves and podium reads still treat it as expired.
                        let holder_busy = matches!(result, GuardOutcome::HolderBusy)
                            && !is_item_move
                            && !podium_read;
                        if !owner_classifies_commit && !holder_busy && Instant::now() >= guard_deadline {
                            GuardOutcome::Deadline
                        } else {
                            result
                        }
                    }
                    Ok(Err(busy)) if Instant::now() < deadline => {
                        let guarded = write.is_not_issued()
                            && command.command_type != COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                            && commands.buffer_guard(command);
                        let mut buffered = super::command::park_retry(
                            &mut commands,
                            frame,
                            generation,
                            received_at,
                            retry_until,
                            admission,
                            holder_waiter,
                            write,
                            authority.item_move_holder_root(),
                            busy,
                        )?;
                        buffered.eof_recovery |= guarded;
                        queue.park(buffered);
                        continue;
                    }
                    Ok(_) => GuardOutcome::Deadline,
                    Err(_) if negotiated_house_move || is_proficiency_receipt || podium_read || store_command || park.is_some() => GuardOutcome::Deadline,
                    Err(_) => return Err(command::house_disconnected("house_transfer.serve.guard", "none")),
                }
            }
            let guard_deferred = !matches!(guard, GuardOutcome::Ready);
            let move_guard_busy = is_item_move
                && selected.command_selected(command.command_type)
                && matches!(guard, GuardOutcome::HolderBusy);
            let busy_payload = if matches!(guard, GuardOutcome::HolderBusy) && !move_guard_busy && !podium_read {
                super::command::busy_refusal(selected, command.command_type)
            } else {
                None
            };
            if guard_deferred {
                drop(permit.take());
            }
            if (guard_deferred || expired) && busy_payload.is_none() && replayed.is_none() && podium_read && write.is_not_issued() {
                commands.cancel_undispatched(
                    command.command_id, generation, admitted.continuity.server_sequence, true, &[],
                ).ok_or_else(|| command::house_disconnected("house_transfer.serve.podium_cancel", "none"))?;
                if podium_query && decode_item(command.payload).is_none() {
                    return Err(close(stream, admitted, FoundationProtocolError::MalformedEnvelope).await);
                }
                return Err(command::house_disconnected("house_transfer.serve.podium_deferred", "none"));
            }
            let training_deadline = if is_transfer {
                deadline.max(Instant::now() + crate::gameplay_transport::COMMAND_HOLDER_WINDOW)
            } else {
                deadline
            };
            if replay.is_none() && permit.is_some() && !crate::gameplay_transport::within_operation(
                training_deadline,
                Box::pin(super::command::training_ready(authority, admitted, command)),
            ).await.unwrap_or(false) {
                drop(permit.take());
            }
            let gameplay_activity = permit.is_some()
                && selected.command_selected(command.command_type)
                && matches!(
                    command.command_type,
                    COMMAND_TYPE_HOUSE_TRANSFER
                        | oteryn_protocol_oteryn::house_wrap::COMMAND_WRAP
                        | oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
                        | oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
                )
                && super::super::gameplay_idle::meaningful(command, &selected);
            if recovering && replayed.is_none() && replay.is_none() {
                drop(permit.take());
            }
            // An original that entered its route keeps the recovery binding (the
            // unissued Move receipt below) instead of a discardable guard.
            let mut dispatch_entered = false;
            #[cfg(feature = "qualification-clock")]
            let mut logout_release = None;
            let mut effects = None;
            let mut replayed_stash = None;
            let mut second_logout = false;
            let mut lost_while_logging_out = false;
            if !recovering && replayed.is_none() && replay.is_none() && permit.is_some() && !podium_query {
                // The wake probe is read-only. Retain the guard marker until a
                // parked original can enter its route with a recovery binding.
                if commands.has_buffered_guard(command.command_id, command.command_type)
                    && (is_item_move || command.command_type == oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP)
                    && selected.command_selected(command.command_type)
                    && !routing::item_move::bind_recovery(authority, &admitted, command)
                {
                    return Err(command::house_disconnected("house_transfer.serve.bind_recovery", "none"));
                }
                commands.mark_dispatch_entered(command.command_id);
                dispatch_entered = true;
            }
            if replayed.is_none() && write.is_not_issued() && (busy_payload.is_some() || permit.is_none()) {
                super::command::note_unserved_logout(
                    command,
                    if expired {
                        "parked_expired"
                    } else if limited {
                        "command_rate"
                    } else if guard_deferred {
                        "input_guard"
                    } else {
                        "input_permit"
                    },
                );
            }
            let (next, payload, status) = if let Some(dispatch) = replayed {
                let dispatch = super::wake_exit::finish(
                    &admitted,
                    command,
                    dispatch,
                    write,
                    services.items.as_mut(),
                    Some(&commands),
                )?;
                let (status, payload) = house_hireling::result(selected, &dispatch)?;
                if let Dispatch::Stash(reply) = dispatch {
                    replayed_stash = Some(reply);
                }
                (None, payload, status)
            } else if let Some(payload) = busy_payload {
                (None, payload, CommandStatus::Rejected)
            } else if permit.is_none() && !move_guard_busy && !(guard_deferred && podium_query) {
                let dispatch = if negotiated_house_move && write.is_not_issued() {
                    Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None)
                } else {
                    super::wake_exit::resolve(
                    &admitted,
                    command,
                    write,
                    false,
                    services.items.as_mut(),
                )?
                };
                let dispatch = if expired {
                    super::command::busy_after_expiry(selected, command, write, dispatch)
                } else {
                    dispatch
                };
                let (status, payload) = house_hireling::result(selected, &dispatch)?;
                (None, payload, status)
            } else if command.command_type == COMMAND_TYPE_HOUSE_TRANSFER
                && admitted
                    .continuity
                    .selected_capabilities
                    .command_selected(command.command_type)
            {
                let (transfer, transfer_write) = with_issued_command(
                    write,
                    admitted.game_session_id,
                    command,
                    authority.house_transfer(admitted, command.command_id, command.payload),
                )
                .await;
                write = transfer_write;
                match transfer.into_result() {
                    Ok((next, payload)) => {
                        let status = if next.is_some() {
                            CommandStatus::Accepted
                        } else {
                            CommandStatus::Rejected
                        };
                        (next, payload, status)
                    }
                    Err(exit) => {
                        let write = write.observe(exit);
                        if matches!(write, WriteState::ReceiptReadFailed(_)) {
                            return Err(command::house_disconnected("house_transfer.serve.transfer_receipt", "none"));
                        }
                        let dispatch = super::wake_exit::resolve(
                            &admitted,
                            command,
                            write,
                            false,
                            services.items.as_mut(),
                        )?;
                        let (status, payload) = house_hireling::result(selected, &dispatch)?;
                        (None, payload, status)
                    }
                }
            } else if permit.is_some()
                && command.command_type == oteryn_protocol_oteryn::house_wrap::COMMAND_WRAP
                && selected.command_selected(command.command_type)
            {
                let (reply, wrap_state) = with_issued_command(
                    write,
                    admitted.game_session_id,
                    command,
                    crate::durability::with_pass_issuance_deadline(
                        deadline,
                        crate::gameplay_transport::SQL_RETRY_UNTIL.scope(
                            deadline,
                            routing::house_wrap::route(
                                authority,
                                &admitted,
                                command,
                                services.item_handles(),
                            ),
                        ),
                    ),
                )
                .await;
                let dispatch = match reply {
                    Ok(dispatch) => dispatch,
                    Err(exit) => {
                        let state = wrap_state.observe(exit);
                        if matches!(state, WriteState::ReceiptReadFailed(_))
                            && oteryn_protocol_oteryn::house_wrap::decode_catalogue_query(
                                command.payload,
                            )
                            .is_none()
                        {
                            return Err(command::house_disconnected("house_transfer.serve.wrap_reply", "none"));
                        }
                        Dispatch::Interrupted(state)
                    }
                };
                let dispatch = super::wake_exit::finish(
                    &admitted,
                    command,
                    dispatch,
                    wrap_state,
                    services.items.as_mut(),
                    Some(&commands),
                )?;
                let (status, payload) = house_hireling::result(selected, &dispatch)?;
                (None, payload, status)
            } else {
                let dispatch = if let Some(replay) = replay {
                    replay
                } else if move_guard_busy {
                    Dispatch::Retry(crate::gameplay_transport::HolderBusy::deadline())
                } else if command.command_type == COMMAND_TYPE_LOGOUT_INTENT
                    && selected.command_selected(command.command_type)
                {
                    if decode_logout_intent(command.payload).is_ok()
                        && let Some(original) =
                            PendingCommand::from_wire(admitted.game_session_id, command)
                    {
                        let (outcome, logout_write) = with_issued_command(
                            write,
                            admitted.game_session_id,
                            command,
                            crate::durability::with_pass_issuance_deadline(
                                deadline,
                                Box::pin(queue.logout(stream, authority, original, command.command_id, route::WaitingCommands { admitted: &mut admitted, commands: &mut commands, integrity, look_views: routing::item_look::LookViews { items: services.items.as_ref(), visibility: None }, require_session_binding, interval: policy.interval })),
                            ),
                        )
                        .await;
                        write = logout_write;
                        #[cfg(feature = "qualification-clock")]
                        {
                            logout_release = outcome.release;
                        }
                        second_logout = outcome.second;
                        lost_while_logging_out = outcome.lost;
                        outcome.dispatch
                    } else {
                        Dispatch::Unregistered
                    }
                } else if command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                    && selected.command_selected(command.command_type)
                {
                    match crate::durability::with_holder_deadline(
                        deadline,
                        Box::pin(services.step(
                            authority,
                            &admitted,
                            command,
                            arrived_while_buffered,
                        )),
                    )
                    .await
                    {
                        route::StepAction::Wait(due) => {
                            commands.buffer_step(command).ok_or_else(|| {
                                command::house_disconnected("house_transfer.serve.buffer_step", "none")
                            })?;
                            integrity.observe(&Dispatch::Step(StepOutcome::too_early(), 0));
                            // The reserved original runs once when due. Release the input
                            // permit while the bounded queue keeps later frames in order.
                            queue.buffer(frame, due, received_at, retry_until, admission);
                            continue;
                        }
                        route::StepAction::HolderBusy(busy) => {
                            queue.park(super::command::park_retry(
                                &mut commands,
                                frame,
                                generation,
                                received_at,
                                retry_until,
                                admission,
                                holder_waiter,
                                write,
                                authority.item_move_holder_root(),
                                busy,
                            )?);
                            continue;
                        }
                        route::StepAction::Dispatch(Dispatch::Step(
                            StepOutcome {
                                disposition: StepDisposition::Rejected,
                                ..
                            },
                            _,
                        )) if Instant::now() >= deadline => Dispatch::Interrupted(
                            crate::gameplay_transport::WriteState::not_issued(),
                        ),
                        route::StepAction::Dispatch(dispatch) => dispatch,
                    }
                } else if podium_query {
                    let Some(item) = decode_item(command.payload) else {
                        drop(permit.take());
                        commands.cancel_undispatched(
                            command.command_id, generation, admitted.continuity.server_sequence, true, &[],
                        ).ok_or_else(|| command::house_disconnected("house_transfer.serve.podium_query_cancel", "none"))?;
                        return Err(close(
                            stream,
                            admitted,
                            FoundationProtocolError::MalformedEnvelope,
                        )
                        .await);
                    };
                    let approach = if guard_deferred {
                        Ok(Approach::Unavailable)
                    } else {
                        crate::gameplay_transport::within_operation(
                            deadline,
                            authority.house_podium_approach(admitted, item),
                        )
                        .await
                    };
                    match approach {
                        Ok(Approach::Ready) => {
                            commands.mark_dispatch_entered(command.command_id);
                            dispatch_entered = true;
                            match crate::gameplay_transport::within_operation(
                                deadline,
                                Box::pin(services.route(authority, &mut admitted, command)),
                            )
                            .await
                            {
                                Ok(dispatch) => dispatch?,
                                Err(_deadline) => Dispatch::Interrupted(
                                    WriteState::ReceiptReadFailed(ReceiptReadFailure::Deadline),
                                ),
                            }
                        }
                        Ok(Approach::Walk(steps)) => {
                            podium = Some(PodiumWalk {
                                command_id: command.command_id,
                                item,
                                steps: steps.into(),
                                waiter: None,
                                busy_deadline: None,
                            });
                            queue.set_podium_due(Some(services.step_due()));
                            continue;
                        }
                        Ok(Approach::NoPath) => {
                            Dispatch::Reply(CommandStatus::Rejected, Vec::new())
                        }
                        Ok(Approach::Unavailable) => Dispatch::Interrupted(
                            WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable),
                        ),
                        Err(_deadline) => Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                            ReceiptReadFailure::Deadline,
                        )),
                    }
                } else {
                    // These routes may issue a durable mutation. Bound checkout and waits,
                    // then let an issued pass classify COMMIT under its own deadline.
                    let session_id = admitted.game_session_id;
                    if packed_trade {
                        routing::npc_trade::retain_packed_trade(authority, &admitted, command)
                            .ok_or_else(|| command::house_disconnected("house_transfer.serve.packed_trade", "none"))?;
                    }
                    let route = Box::pin(routing::receipt::after_probe(
                        session_id,
                        command,
                        Box::pin(async {
                            let route = services.route(authority, &mut admitted, command);
                            // The owner of an NPC talk asks why a talk has no result.
                            if command.command_type
                                == oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT
                            {
                                crate::durability::track_holder_use(route).await
                            } else {
                                route.await
                            }
                        }),
                    ));
                    let (dispatch, routed_write) = with_issued_command(
                        write,
                        session_id,
                        command,
                        crate::gameplay_transport::SQL_RETRY_UNTIL.scope(
                            deadline,
                            crate::durability::with_holder_deadline(
                                deadline,
                                crate::durability::with_pass_issuance_deadline(
                                    deadline,
                                    crate::durability::observe_house_command_commit(
                                        crate::gameplay_transport::command_write::record_house_commit_issue,
                                        async {
                                            if packed_trade || is_item_move {
                                                Ok(route.await)
                                            } else {
                                                crate::gameplay_transport::detect_parked_command(route).await
                                            }
                                        },
                                    ),
                                ),
                            ),
                        ),
                    )
                    .await;
                    write = routed_write;
                    match dispatch {
                        Ok(Err(ServeEnd::Disconnected)) if super::stash_recovery::covers(command.command_type) => {
                            super::stash_recovery::finish(authority, None, &admitted, &commands, command).await?
                        }
                        Ok(Err(ServeEnd::Closed(FoundationProtocolError::StateRevisionMismatch)))
                            if write.is_not_issued() =>
                        {
                            let (status, rejected) = house_hireling::result(
                                selected,
                                &Dispatch::Use(UseOutcome::rejected()),
                            )?;
                            commands.cancel_undispatched(
                                command.command_id, generation, admitted.continuity.server_sequence,
                                status == CommandStatus::Rejected, &rejected,
                            ).ok_or_else(|| command::house_disconnected("house_transfer.serve.revision_cancel", "none"))?;
                            admitted.continuity.next_command_id = commands.next_command_id();
                            drop(permit.take());
                            let error = FoundationProtocolError::StateRevisionMismatch;
                            let frame = encode_command_protocol_error(error, generation, command.command_id, 0)
                                .map_err(|_| command::house_disconnected("house_transfer.serve.encode_protocol_error", "none"))?;
                            let _ = write_frame(stream, &frame).await;
                            return Err(ServeEnd::Closed(error));
                        }
                        Ok(dispatch) => dispatch?,
                        Err(busy) => {
                            queue.park(super::command::park_retry(
                                &mut commands,
                                frame,
                                generation,
                                received_at,
                                retry_until,
                                admission,
                                holder_waiter,
                                write,
                                authority.item_move_holder_root(),
                                busy,
                            )?);
                            continue;
                        }
                    }
                };
                if let Dispatch::Retry(busy) = dispatch {
                    if is_item_move && dispatch_entered && write.is_not_issued()
                        && let Some(ledger) = authority.session_commands()
                    {
                        use crate::gameplay_transport::session_ingress::{ItemMutationReceipt, UseReceipt};
                        let ordinal = crate::foundation::CommandId::new(command.command_id)
                            .map_err(|_| command::house_disconnected("house_transfer.serve.command_number", "none"))?;
                        ledger.bind_item_move(&admitted, command).ok_or_else(|| command::house_disconnected("house_transfer.serve.bind_item_move", "none"))?;
                        ledger.set_use_receipt(
                            crate::foundation::CommandRef::new(admitted.game_session_id, ordinal),
                            Some(UseReceipt::ItemMutation(std::sync::Arc::new(ItemMutationReceipt::UnissuedMove))),
                        );
                    }
                    let buffered = super::command::park_retry(
                        &mut commands, frame, generation, received_at, retry_until,
                        admission,
                        holder_waiter, write, authority.item_move_holder_root(), busy,
                    )?;
                    queue.park(buffered);
                    continue;
                }
                let dispatch = super::wake_exit::finish(
                    &admitted,
                    command,
                    dispatch,
                    write,
                    services.items.as_mut(),
                    Some(&commands),
                )?;
                integrity.observe(&dispatch);
                let (status, payload) = house_hireling::result(selected, &dispatch)?;
                effects = Some(dispatch);
                (None, payload, status)
            };
            drop(permit);
            if !(recovering && receipt_result) {
                super::command::check_pending_use_receipt(
                    authority,
                    admitted.game_session_id,
                    command,
                )?;
            }
            let cooldown_frames = if next.is_none() && !receipt_result {
                super::cooldowns::frames(
                    authority,
                    services.cooldowns.as_ref(),
                    &mut admitted.continuity,
                    None,
                )?
            } else {
                Vec::new()
            };
            let sequence = admitted
                .continuity
                .server_sequence
                .checked_add(1)
                .ok_or_else(|| {
                    command::house_disconnected("house_transfer.serve.result_sequence", "none")
                })?;
            let fallback = refusal_payload(
                command.command_type,
                selected.command_selected(command.command_type),
                status,
                &payload,
            );
            let reply = fallback
                .as_ref()
                .map_or(payload.as_slice(), |bytes| bytes.as_slice());
            let result =
                encode_command_result(generation, sequence, command.command_id, status, reply)
                    .map_err(|error| {
                        command::house_disconnected(
                            "house_transfer.serve.encode_result",
                            format_args!("{error:?}"),
                        )
                    })?;
            commands
                .terminalize_with(command.command_id, &result, || {})
                .ok_or_else(|| command::house_disconnected("house_transfer.serve.terminalize", "none"))?;
            admitted.continuity.server_sequence = sequence;
            admitted.continuity.next_command_id = commands.next_command_id();
            if let Some(next) = next {
                admitted = next;
                crate::gameplay_transport::listener::transport_owner(admitted);
            }
            if gameplay_activity {
                admission.record_activity(&mut admitted.continuity);
            }
            authority.observe_gameplay_idle(admitted);
            #[cfg(feature = "qualification-clock")]
            if matches!(effects, Some(Dispatch::Logout(LogoutResult::Accepted))) {
                step_clock_trace::logout_released(admitted, command.command_id, logout_release, sequence);
            }
            if matches!(
                effects,
                Some(
                    Dispatch::Logout(LogoutResult::Accepted)
                        | Dispatch::ServerModal(
                            crate::gameplay_transport::server_modal::ServerModalOutcome::LoggedOut(
                                _
                            )
                        )
                )
            ) {
                // The native release already committed. A failed final write
                // remains a logout, never a second control-loss transition.
                if super::cooldowns::write_batch(stream, &cooldown_frames, Some(&result))
                    .await
                    .is_ok()
                    && (!second_logout
                        || send_error(
                            stream,
                            FoundationProtocolError::TooManyOutstandingCommands,
                            generation,
                        )
                        .await
                        .is_ok())
                {
                    let _ = tokio::time::timeout(
                        policy.interval,
                        tokio::io::AsyncWriteExt::shutdown(stream),
                    )
                    .await;
                }
                return Err(ServeEnd::LoggedOut);
            }
            super::cooldowns::write_batch(stream, &cooldown_frames, Some(&result)).await?;
            if let Some(reply) = replayed_stash {
                services
                    .replayed_stash(stream, &mut admitted, &reply)
                    .await?;
            }
            if second_logout {
                return Err(close(
                    stream,
                    admitted,
                    FoundationProtocolError::TooManyOutstandingCommands,
                )
                .await);
            }
            if lost_while_logging_out {
                return Err(command::house_disconnected(
                    "house_transfer.serve.logout_peer",
                    "peer_lost",
                ));
            }
            if routing::store::is_committed_claim(command.command_type, status, &payload) {
                services.invalidate_capacity();
                services
                    .refresh_inventory(stream, authority, &mut admitted)
                    .await?;
            } else if command.command_type == oteryn_protocol_oteryn::house_wrap::COMMAND_WRAP
                && matches!(
                    oteryn_protocol_oteryn::house_wrap::Reply::decode(&payload),
                    Some(oteryn_protocol_oteryn::house_wrap::Reply::Committed(_))
                )
            {
                services.invalidate_capacity();
                services.inventory(stream, authority, &mut admitted).await?;
            } else if command.command_type
                == u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL)
                && payload == [oteryn_protocol_oteryn::mail::MailOutcome::TextWritten as u8]
            {
                services.inventory(stream, authority, &mut admitted).await?;
            }
            // House Store replies use the claim-specific inventory refresh above.
            if let Some(effects) =
                effects.filter(|_| !routing::store::handles_command(command.command_type))
            {
                services
                    .effects(stream, authority, &mut admitted, effects)
                    .await?;
            }
            if next.is_some() {
                return Ok(admitted);
            }
        }
    }
    .await;
    if evicted {
        *leftover = Some(queue.take_frames());
    }
    if run.is_err() {
        queue.cancel_buffered_guard(&mut commands, admitted);
    }
    if run.is_err()
        && let Some(walk) = podium
    {
        // The query is read-only. Settle its reservation even when the socket
        // cannot carry a result, using the last sequence issued on this stream.
        let _ = commands.cancel_undispatched(
            walk.command_id,
            generation,
            admitted.continuity.server_sequence,
            true,
            &[],
        );
    }
    run.map_err(|end| Box::new(end.finish(admitted)))
}

async fn refresh_staff_if_due(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    next: &mut tokio::time::Instant,
) -> Result<bool, ServeEnd> {
    if Instant::now() < *next {
        return Ok(false);
    }
    if !authority.staff_refresh(admitted).await {
        return Err(command::house_disconnected(
            "house_transfer.staff_refresh.refused",
            "none",
        ));
    }
    *next = Instant::now() + VISIBILITY_REFRESH;
    Ok(true)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "house_transfer_authority_tests.rs"]
mod authority_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "house_login_tests.rs"]
mod login_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "house_transfer_raid_tests.rs"]
mod raid_tests;

// Crystal game.cpp:4609-4625 and player.cpp:6190-6192 retry after walking finishes.
const PODIUM_RETRY_DELAY: Duration = Duration::from_millis(400);

struct PodiumWalk {
    command_id: u64,
    item: [u8; 16],
    steps: VecDeque<StepDirection>,
    waiter: Option<crate::durability::HolderWaiter>,
    busy_deadline: Option<Instant>,
}

enum PodiumTurn {
    Wait(Instant),
    Park {
        earliest: Instant,
        deadline: Instant,
    },
    Finish(Dispatch),
    ReadComplete(Dispatch),
}

/// `with_command_write` boxes the command, so a caller holds a pointer to it.
fn with_issued_command<F: std::future::Future>(
    write: WriteState,
    session: GameSessionId,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    future: F,
) -> impl Future<Output = (F::Output, WriteState)> {
    crate::gameplay_transport::with_wire_identity(
        session,
        command,
        crate::gameplay_transport::with_command_write(write, future),
    )
}

impl PodiumWalk {
    fn command(&self) -> oteryn_protocol_oteryn::ClientCommandView<'_> {
        oteryn_protocol_oteryn::ClientCommandView {
            command_id: self.command_id,
            command_type: COMMAND_QUERY,
            payload: &self.item,
        }
    }

    fn refusal(&self, admitted: &AdmittedSession) -> Result<Dispatch, ServeEnd> {
        super::wake_exit::resolve(
            admitted,
            self.command(),
            crate::gameplay_transport::WriteState::not_issued(),
            false,
            None,
        )
    }

    async fn advance<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
        &mut self,
        stream: &mut S,
        authority: &A,
        services: &mut house_hireling::State,
        admitted: &mut AdmittedSession,
    ) -> Result<PodiumTurn, ServeEnd> {
        // The original podium query already passed capability selection at ingress.
        if !Box::pin(authority.command_controller_current(*admitted)).await {
            return Err(ServeEnd::ControlLost("command_controller_stale"));
        }
        let now = Instant::now();
        let budget = crate::durability::ROOT_RECOVERY_WINDOW;
        let deadline = self.busy_deadline.unwrap_or(now + budget);
        let limit = deadline - PARK_RESERVE;
        if now >= limit {
            self.waiter = None;
            self.busy_deadline = None;
            return Ok(PodiumTurn::Finish(self.refusal(admitted)?));
        }
        let Ok(permit) = crate::gameplay_transport::within_operation(
            limit,
            Box::pin(authority.enter_input(admitted.game_session_id)),
        )
        .await
        else {
            return Ok(PodiumTurn::Finish(self.refusal(admitted)?));
        };
        let Some(permit) = permit else {
            return Ok(PodiumTurn::Finish(self.refusal(admitted)?));
        };
        if Instant::now() >= limit {
            drop(permit);
            return Ok(PodiumTurn::Finish(self.refusal(admitted)?));
        }
        let Some(&direction) = self.steps.front() else {
            let command = self.command();
            let dispatch = match crate::gameplay_transport::within_operation(
                limit,
                authority.house_podium_approach(*admitted, self.item),
            )
            .await
            {
                Ok(Approach::Ready) => {
                    match crate::gameplay_transport::within_operation(
                        limit,
                        services.route(authority, admitted, command),
                    )
                    .await
                    {
                        Ok(dispatch) => dispatch?,
                        Err(_deadline) => Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                            ReceiptReadFailure::Deadline,
                        )),
                    }
                }
                Ok(Approach::Walk(_) | Approach::NoPath) => self.refusal(admitted)?,
                Ok(Approach::Unavailable) => Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                    ReceiptReadFailure::Unavailable,
                )),
                Err(_deadline) => Dispatch::Interrupted(WriteState::ReceiptReadFailed(
                    ReceiptReadFailure::Deadline,
                )),
            };
            return Ok(PodiumTurn::ReadComplete(super::wake_exit::finish(
                admitted,
                command,
                dispatch,
                WriteState::not_issued(),
                None,
                None,
            )?));
        };
        let payload = oteryn_protocol_oteryn::world_spatial::encode_step_intent(direction);
        let command = oteryn_protocol_oteryn::ClientCommandView {
            command_id: self.command_id,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &payload,
        };
        // The limit gates issuance. An issued STEP retains its own completion budget.
        let step = services.step(authority, admitted, command, false);
        let outcome = crate::gameplay_transport::SQL_RETRY_UNTIL
            .scope(limit, crate::durability::with_holder_deadline(limit, step))
            .await;
        drop(permit);
        match outcome {
            route::StepAction::Wait(due) => {
                self.waiter = None;
                Ok(PodiumTurn::Wait(due))
            }
            route::StepAction::HolderBusy(_) => {
                let now = tokio::time::Instant::now();
                if now >= deadline - PARK_RESERVE {
                    return Ok(PodiumTurn::Finish(self.refusal(admitted)?));
                }
                if self.waiter.is_none() {
                    self.waiter = authority
                        .item_move_holder_root()
                        .and_then(|root| root.holder_waiter_by(deadline - PARK_RESERVE));
                }
                self.busy_deadline = Some(deadline);
                Ok(PodiumTurn::Park {
                    earliest: now + crate::gameplay_transport::HOLDER_RETRY_FLOOR,
                    deadline,
                })
            }
            route::StepAction::Dispatch(
                dispatch @ Dispatch::Step(
                    StepOutcome {
                        disposition: StepDisposition::Moved,
                        ..
                    },
                    _,
                ),
            ) => {
                self.waiter = None;
                self.busy_deadline = None;
                self.steps.pop_front();
                services
                    .effects(stream, authority, admitted, dispatch)
                    .await?;
                let due = services.step_due();
                Ok(PodiumTurn::Wait(if self.steps.is_empty() {
                    due + PODIUM_RETRY_DELAY
                } else {
                    due
                }))
            }
            route::StepAction::Dispatch(_) => {
                self.waiter = None;
                self.busy_deadline = None;
                Ok(PodiumTurn::Finish(self.refusal(admitted)?))
            }
        }
    }

    async fn finish(
        &self,
        stream: &mut (impl AsyncWrite + Unpin),
        admitted: &mut AdmittedSession,
        commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
        dispatch: Dispatch,
    ) -> Result<(), ServeEnd> {
        let frame = self.retain_result(admitted, commands, dispatch)?;
        write_frame(stream, &frame)
            .await
            .map_err(|_| command::house_disconnected("house_transfer.podium.write_result", "none"))
    }

    fn retain_result(
        &self,
        admitted: &mut AdmittedSession,
        commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
        dispatch: Dispatch,
    ) -> Result<Vec<u8>, ServeEnd> {
        let (status, payload) =
            house_hireling::result(admitted.continuity.selected_capabilities, &dispatch)?;
        let sequence = admitted
            .continuity
            .server_sequence
            .checked_add(1)
            .ok_or_else(|| command::house_disconnected("house_transfer.finish.sequence", "none"))?;
        let frame = encode_command_result(
            admitted.continuity.connection_generation,
            sequence,
            self.command_id,
            status,
            &payload,
        )
        .map_err(|error| {
            command::house_disconnected(
                "house_transfer.finish.encode_result",
                format_args!("{error:?}"),
            )
        })?;
        commands
            .terminalize_with(self.command_id, &frame, || {})
            .ok_or_else(|| {
                command::house_disconnected("house_transfer.finish.terminalize", "none")
            })?;
        admitted.continuity.server_sequence = sequence;
        admitted.continuity.next_command_id = commands.next_command_id();
        Ok(frame)
    }
}
