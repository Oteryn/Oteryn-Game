use super::*;

#[test]
fn correlated_result_survives_gate_activation() -> Result<(), WireError> {
    wire_test(async {
        let (session, peer) = wire_admission(1, &[6, 21, 147], None).await?;
        let mut session = session?;
        let gate = oteryn_session::LogoutGateOwner::default();
        session.set_logout_gate(gate.fence().clone());
        let mut peer = Peer(peer);
        let (result, wire) = tokio::join!(
            session.gated_command(147, exiva::COMMAND_TYPE_EXIVA_SETTINGS, &[0, 1]),
            async {
                let (id, _) = peer.request(exiva::COMMAND_TYPE_EXIVA_SETTINGS).await?;
                gate.activate_logout_fence(std::time::Instant::now());
                peer.reply(id, CommandStatus::Accepted, &[1]).await?;
                Ok::<_, WireError>(id)
            }
        );
        let id = wire?;
        assert!(
            matches!(result, Ok(ref reply) if reply.command_id == id && reply.payload == [1]),
            "correlated reply should reach its owner: {result:?}"
        );
        Ok(())
    })
}

#[test]
fn legacy_command_drain_cannot_reopen_a_new_logout() {
    let (link, mut commands, outbox) = play_channel();
    outbox.reset_unbound_scope();
    link.request_logout();
    let _ = outbox.death_command(&mut commands);
    assert!(
        outbox.logout_pending(),
        "legacy drain reopened a new Logout"
    );
}

use crate::play::mailbox::Mailbox;
use crate::play::mailbox::logout::{
    ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeRequest, Release,
    TerminalDisposition, WireExchange,
};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
enum Row {
    A0,
    A1,
    A2,
    F,
    E,
    H1,
    H0,
}

#[derive(Clone, Copy)]
enum ScopeRoute {
    Unbound,
    Bound,
    Pushed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WireState {
    Unsent,
    Sent,
    Held,
}

#[derive(Debug, Default)]
struct Projection {
    pending: Option<ExchangeId>,
    latch: bool,
    confirmed: u8,
    outcomes: Vec<ExchangeOutcome>,
    sent: Vec<bool>,
}

#[derive(Debug)]
struct Owner {
    projection: Arc<Mutex<Projection>>,
    terminal: Option<TerminalDisposition>,
}

fn projection_lock(projection: &Mutex<Projection>) -> std::sync::MutexGuard<'_, Projection> {
    projection
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl ExchangeProjection for Owner {
    fn reserve(&mut self, _mailbox: &mut Mailbox, id: ExchangeId) -> bool {
        let mut projection = projection_lock(&self.projection);
        projection.pending = Some(id);
        projection.latch = true;
        true
    }

    fn current(&self, _mailbox: &Mailbox, id: ExchangeId) -> bool {
        projection_lock(&self.projection).pending == Some(id)
    }

    fn revoke_action(&mut self, _mailbox: &mut Mailbox, _id: ExchangeId) {
        projection_lock(&self.projection).latch = false;
    }

    fn apply(
        &mut self,
        _mailbox: &mut Mailbox,
        reply: GatedCommandResult,
        _current: bool,
    ) -> Option<TerminalDisposition> {
        if let Some(&confirmed) = reply.payload.first() {
            projection_lock(&self.projection).confirmed = confirmed;
        }
        self.terminal.map(|committed| {
            if reply.status == CommandStatus::Accepted {
                committed
            } else {
                TerminalDisposition::Refused
            }
        })
    }

    fn resolved(
        &mut self,
        _mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        let mut projection = projection_lock(&self.projection);
        assert_eq!(projection.pending, Some(id));
        projection.pending = match outcome {
            ExchangeOutcome::Rearmed(next) | ExchangeOutcome::Transferred(next) => Some(next),
            _ => None,
        };
        projection.latch = projection.pending.is_some();
        projection.outcomes.push(outcome);
        projection.sent.push(sent);
    }
}

fn commands(kind: ExchangeKind) -> &'static [(u32, u32)] {
    use ExchangeKind::*;
    match kind {
        Read => &[(147, 170)],
        Mutation => &[(195, 378)],
        ReceiptLookup => &[(736, 6476)],
        Terminal => &[(54, 66), (512, 6248), (604, 6370)],
        ReadContinuation => &[(195, 641)],
        ActionContinuation => &[(195, 379)],
        AdmissionRead => &[(500, 6241)],
        Support => &[(462, 6144)],
    }
}

async fn reply_to_attempt(
    session: &mut oteryn_session::Session<DuplexStream>,
    peer: &mut Peer,
    exchange: &WireExchange,
    generation: u64,
    status: CommandStatus,
    after_first_write: impl FnOnce(),
) -> Result<GatedCommandResult, WireError> {
    let (result, wire) = tokio::join!(
        session.feature_exchange(&exchange.command, exchange.stamp, &exchange.progress),
        async {
            let frame = oteryn_session::read_frame(&mut peer.0).await?;
            let request = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
            assert_eq!(request.command_type, exchange.command.kind);
            assert_eq!(request.payload, exchange.command.payload);
            assert_eq!(exchange.progress.command_id(), Some(request.command_id));
            after_first_write();
            let reply = wire::encode_command_result(
                generation,
                request.command_id + 34,
                request.command_id,
                status,
                &[2],
            )?;
            oteryn_session::write_frame(&mut peer.0, &reply).await?;
            Ok::<_, WireError>(request.command_id)
        },
    );
    let reply = result?;
    assert_eq!(reply.command_id, wire?);
    Ok(reply)
}

async fn check(
    row: Row,
    kind: ExchangeKind,
    command: FeatureCommand,
    wire: WireState,
    scope_route: ScopeRoute,
) -> Result<(), WireError> {
    use ExchangeKind::*;
    let held = wire == WireState::Held;
    let sent = wire != WireState::Unsent;
    let handoff = matches!(row, Row::H1 | Row::H0);
    let capabilities = match command.capability {
        54 => vec![4, 6, 18, 21, 54],
        195 => vec![4, 6, 21, 195, 448, 736],
        604 => vec![4, 6, 18, 21, 54, 604],
        736 => vec![4, 6, 21, 195, 448, 736],
        capability => vec![6, 21, capability],
    };
    let (session, peer) = wire_admission(1, &capabilities, None).await?;
    let mut session = session?;
    let mut peer = Peer(peer);
    let mut generation = 1;
    let (link, _commands, outbox) = play_channel();
    session.set_legacy_logout_gate(lock(&outbox.0).logout_gate());
    assert!(!outbox.scope_publish(&mut session));
    let projection = Arc::new(Mutex::new(Projection {
        confirmed: 1,
        ..Projection::default()
    }));
    let recovery = (kind == Mutation).then_some(FeatureCommand {
        capability: 736,
        kind: 6476,
        payload: vec![7; 41],
    });
    let id = link
        .register_exchange(ExchangeRequest {
            kind,
            command: command.clone(),
            stamp: None,
            recovery: recovery.clone(),
            projection: Box::new(Owner {
                projection: Arc::clone(&projection),
                terminal: (kind == Terminal).then_some(if handoff {
                    TerminalDisposition::Handoff
                } else {
                    TerminalDisposition::Ended
                }),
            }),
        })
        .ok_or("the mailbox must register the pending owner")?;
    let action = kind == ActionContinuation;
    let read = matches!(kind, Read | ReadContinuation | AdmissionRead);
    let retry = read || kind == Support;

    if matches!(row, Row::A0) {
        link.request_logout();
        assert!(outbox.next_exchange().is_none());
        let state = projection_lock(&projection);
        assert_eq!(state.pending, retry.then_some(id));
        assert_eq!(state.latch, retry);
        assert_eq!(state.confirmed, 1);
        if retry {
            assert!(state.outcomes.is_empty());
        } else {
            assert_eq!(
                state.outcomes,
                [ExchangeOutcome::Released(Release::Revoked)]
            );
        }
        return Ok(());
    }

    if sent {
        let exchange = outbox.next_exchange().ok_or("registered wire attempt")?;
        assert_eq!(exchange.id, id);
        assert_eq!(exchange.progress.command_id(), None);
        let status = if handoff && kind == Terminal {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        };
        let result = reply_to_attempt(
            &mut session,
            &mut peer,
            &exchange,
            generation,
            status,
            || {
                if matches!(row, Row::A1) {
                    link.request_logout();
                    let state = projection_lock(&projection);
                    assert_eq!(state.pending, Some(id));
                    assert_eq!(state.latch, !action);
                    assert_eq!(state.confirmed, 1);
                }
            },
        )
        .await?;
        if held {
            outbox.hold_exchange_reply(id, Ok(result))?;
        }
    }

    if matches!(row, Row::A2 | Row::F | Row::E | Row::H1) {
        link.request_logout();
    }
    if matches!(row, Row::A1 | Row::A2) {
        assert!(!outbox.publish_exchange_reply(id));
        let state = projection_lock(&projection);
        assert_eq!(state.pending, (kind != Terminal).then_some(id));
        assert_eq!(state.latch, kind != Terminal && !action);
        assert_eq!(state.confirmed, if kind == Terminal { 2 } else { 1 });
        let outcomes = if kind == Terminal {
            &[ExchangeOutcome::Terminal(TerminalDisposition::Refused)][..]
        } else {
            &[]
        };
        assert_eq!(state.outcomes, outcomes);
        return Ok(());
    }

    match row {
        Row::F => outbox.logout_refused(None),
        Row::E => outbox.accepted_logout_request(),
        Row::H1 | Row::H0 => {
            if matches!(scope_route, ScopeRoute::Unbound) {
                outbox.reset_unbound_scope();
                assert!(outbox.next_exchange().is_none());
                link.unbound_scope_presented();
                assert!(outbox.next_exchange().is_none());
                outbox.scope_initialized();
            } else {
                let source = *session.join_snapshot().game_session_id.as_bytes();
                generation = 2;
                let (destination, destination_peer) =
                    wire_admission(generation, &capabilities, None).await?;
                session = destination?;
                peer = Peer(destination_peer);
                session.set_legacy_logout_gate(lock(&outbox.0).logout_gate());
                let session_id = *session.join_snapshot().game_session_id.as_bytes();
                if matches!(scope_route, ScopeRoute::Bound) {
                    assert!(outbox.scope_publish(&mut session));
                } else {
                    push_scope_receipt(&outbox, source, session_id, &capabilities)?;
                }
                assert!(outbox.next_exchange().is_none());
                link.scope_presented(session_id);
                assert!(outbox.next_exchange().is_none());
                outbox.scope_initialized();
            }
        }
        _ => return Err("unexpected transition".into()),
    }
    let applied = held && (kind == Terminal || matches!(row, Row::F) || !read);
    let recovering_receipt =
        !held && sent && kind == Mutation && (handoff || matches!(row, Row::F));
    let transferring = recovering_receipt
        || (!held && (handoff && kind == Support || matches!(row, Row::F) && retry));

    {
        let state = projection_lock(&projection);
        assert_eq!(state.confirmed, if applied { 2 } else { 1 });
        assert_eq!(state.latch, transferring);
    }
    if transferring {
        let next = {
            let state = projection_lock(&projection);
            let next = state
                .pending
                .ok_or("resumed request must have a live owner")?;
            assert_ne!(next, id);
            let outcome = if handoff {
                ExchangeOutcome::Transferred(next)
            } else {
                ExchangeOutcome::Rearmed(next)
            };
            assert_eq!(state.outcomes, [outcome]);
            next
        };
        let exchange = outbox.next_exchange().ok_or("resumed wire attempt")?;
        assert_eq!(exchange.id, next);
        let expected = if recovering_receipt {
            recovery.ok_or("retained lookup request")?
        } else {
            command
        };
        assert_eq!(exchange.command, expected);
        let reply = reply_to_attempt(
            &mut session,
            &mut peer,
            &exchange,
            generation,
            CommandStatus::Accepted,
            || {},
        )
        .await?;
        outbox.hold_exchange_reply(next, Ok(reply))?;
        assert!(!outbox.publish_exchange_reply(next));
        assert_eq!(projection_lock(&projection).confirmed, 2);
    } else {
        let state = projection_lock(&projection);
        assert_eq!(state.pending, None);
        let outcome = if applied && kind == Terminal {
            ExchangeOutcome::Terminal(if handoff {
                TerminalDisposition::Handoff
            } else {
                TerminalDisposition::Refused
            })
        } else if applied {
            ExchangeOutcome::Applied
        } else if sent && !retry {
            ExchangeOutcome::Released(Release::Uncertain)
        } else if !held && !retry && matches!(row, Row::F | Row::E | Row::H1) {
            ExchangeOutcome::Released(Release::Revoked)
        } else {
            ExchangeOutcome::Released(Release::Retired)
        };
        assert_eq!(state.outcomes, [outcome]);
        drop(state);
        assert!(outbox.next_exchange().is_none());
    }
    assert!(!outbox.publish_exchange_reply(id));
    Ok(())
}

fn push_scope_receipt(
    outbox: &Outbox,
    source: [u8; 16],
    destination: [u8; 16],
    caps: &[u32],
) -> Result<(), WireError> {
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };
    let mut selection = caps.to_vec();
    selection.push(117);
    selection.sort_unstable();
    let payload = encode_activity_scope(&ActivityScopeSnapshot {
        handoff: destination,
        source_session: source,
        session: destination,
        scope: ActivityScope::Channel {
            world: source,
            channel: destination,
        },
        scope_generation: 2,
        connection_generation: 2,
        lease_generation: 2,
        selection,
        requires_ack: false,
    })
    .map_err(|error| format!("{error:?}"))?;
    outbox.push(vec![SessionEvent::GatedSnapshotReplaced(
        oteryn_session::AppliedDelta {
            server_sequence: 41,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::GatedSnapshot {
                domain_id: 99,
                snapshot_type: 1,
                revision: 1,
                payload,
            },
        },
    )]);
    Ok(())
}

fn matrix(row: Row, kinds: &[ExchangeKind]) -> Result<(), WireError> {
    let kinds = kinds.to_vec();
    wire_test(async move {
        let scopes = if matches!(row, Row::H1 | Row::H0) {
            &[ScopeRoute::Unbound, ScopeRoute::Bound, ScopeRoute::Pushed][..]
        } else {
            &[ScopeRoute::Unbound]
        };
        for kind in kinds {
            for &(capability, kind_number) in commands(kind) {
                let command = FeatureCommand {
                    capability,
                    kind: kind_number,
                    payload: vec![1, 4, 9],
                };
                for &scope in scopes {
                    if matches!(row, Row::A0 | Row::F | Row::E | Row::H1 | Row::H0) {
                        check(row, kind, command.clone(), WireState::Unsent, scope).await?;
                    }
                    if !matches!(row, Row::A0) {
                        check(row, kind, command.clone(), WireState::Held, scope).await?;
                    }
                    if kind == ExchangeKind::Mutation
                        && matches!(row, Row::F | Row::E | Row::H1 | Row::H0)
                    {
                        check(row, kind, command.clone(), WireState::Sent, scope).await?;
                    }
                }
            }
        }
        Ok(())
    })
}

macro_rules! exchange_cases {
    ($($row:ident { $($name:ident => $($kind:ident)|+),+ $(,)? })+) => {
        $(
            $(
                #[test]
                fn $name() -> Result<(), WireError> {
                    matrix(Row::$row, &[$(ExchangeKind::$kind),+])
                }
            )+
        )+
    };
}

exchange_cases! {
    A0 {
        activation_parks_unsent_read => Read,
        activation_releases_unsent_mutation => Mutation,
        activation_releases_unsent_terminal => Terminal,
        activation_parks_read_and_revokes_action_continuations => ReadContinuation | ActionContinuation,
        activation_parks_unsent_admission_stage => AdmissionRead,
        activation_parks_unsent_support => Support,
    }
    A1 {
        activation_drains_sent_read => Read,
        activation_drains_sent_mutation => Mutation,
        activation_routes_sent_terminal_reply => Terminal,
        activation_drains_sent_step_and_revokes_later_writes => ReadContinuation | ActionContinuation,
        activation_drains_sent_admission_stage => AdmissionRead,
        activation_drains_sent_support => Support,
    }
    A2 {
        activation_holds_decoded_read => Read,
        activation_holds_decoded_mutation => Mutation,
        activation_routes_decoded_terminal => Terminal,
        activation_holds_decoded_continuation => ReadContinuation | ActionContinuation,
        activation_holds_decoded_admission_stage => AdmissionRead,
        activation_holds_decoded_support_ack => Support,
    }
    F {
        refusal_applies_reissues_or_releases_read => Read,
        refusal_settles_receipt_without_repeating_mutation => Mutation,
        refusal_respects_terminal_disposition => Terminal,
        refusal_resumes_read_and_releases_action_continuation => ReadContinuation | ActionContinuation,
        refusal_finishes_only_missing_admission_stages => AdmissionRead,
        refusal_settles_or_requeues_support => Support,
    }
    E {
        acceptance_retires_read_projection => Read,
        acceptance_settles_or_retains_mutation_receipt => Mutation,
        acceptance_preserves_terminal_routing => Terminal,
        acceptance_retires_continuation => ReadContinuation | ActionContinuation,
        acceptance_retires_admission_batch => AdmissionRead,
        acceptance_preserves_unacknowledged_support_file => Support,
    }
    H1 {
        pending_logout_handoff_retires_source_read => Read,
        pending_logout_handoff_transfers_receipt_recovery => Mutation,
        pending_logout_handoff_routes_committed_terminal => Terminal,
        pending_logout_handoff_retires_source_continuation => ReadContinuation | ActionContinuation,
        pending_logout_handoff_initializes_destination_reads => AdmissionRead,
        pending_logout_handoff_delivers_approved_report => Support,
    }
    H0 {
        open_gate_handoff_retires_source_read => Read,
        open_gate_handoff_transfers_receipt_recovery => Mutation,
        open_gate_handoff_routes_committed_terminal => Terminal,
        open_gate_handoff_rebuilds_destination_continuation => ReadContinuation | ActionContinuation,
        open_gate_handoff_initializes_destination_reads => AdmissionRead,
        open_gate_handoff_delivers_approved_report => Support,
    }
}

#[test]
fn exchange_registry_is_the_only_logout_fence_writer() -> Result<(), WireError> {
    fn scan(path: &std::path::Path) -> Result<(), WireError> {
        for entry in std::fs::read_dir(path)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(std::ffi::OsStr::to_str) else {
                continue;
            };
            if name == "tests"
                || name.starts_with("tests_")
                || name.ends_with("_tests.rs")
                || name.ends_with("_test.rs")
            {
                continue;
            }
            if path.is_dir() {
                scan(&path)?;
            } else if name.ends_with(".rs")
                && !path.ends_with("crates/client-play/src/play/mailbox/logout.rs")
            {
                let source = std::fs::read_to_string(&path)?;
                for member in [
                    "activate_logout_fence",
                    "reopen_logout_fence",
                    "finish_logout_fence",
                ] {
                    assert!(
                        !source.contains(&format!(".{member}"))
                            && !source.contains(&format!("::{member}")),
                        "{} can change the logout fence",
                        path.display()
                    );
                }
            }
        }
        Ok(())
    }

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    scan(&root.join("apps/client/src"))?;
    scan(&root.join("crates"))?;
    Ok(())
}

#[test]
fn worker_rearms_the_same_read_after_the_real_logout_refusal() -> Result<(), WireError> {
    wire_test(async {
        let (session, peer) = wire_admission(1, &[6, 21, 147], None).await?;
        let (link, commands, outbox) = play_channel();
        let projection = Arc::new(Mutex::new(Projection::default()));
        let id = link
            .register_exchange(ExchangeRequest {
                kind: ExchangeKind::Read,
                command: FeatureCommand {
                    capability: 147,
                    kind: 170,
                    payload: vec![0, 1],
                },
                stamp: None,
                recovery: None,
                projection: Box::new(Owner {
                    projection: Arc::clone(&projection),
                    terminal: None,
                }),
            })
            .ok_or("missing registered read")?;
        link.request_logout();
        let worker = tokio::spawn(run_session(session?, commands, outbox));
        let mut peer = Peer(peer);
        peer.refuse_logout().await?;
        let (command_id, payload) = peer.request(170).await?;
        assert_eq!(payload, [0, 1]);
        peer.reply(command_id, CommandStatus::Accepted, &[2])
            .await?;
        refusal(&link).await;
        loop {
            {
                let state = projection_lock(&projection);
                if state.pending.is_none() {
                    let [ExchangeOutcome::Rearmed(next), ExchangeOutcome::Applied] =
                        state.outcomes[..]
                    else {
                        return Err("expected one rearm followed by one application".into());
                    };
                    assert_ne!(next, id);
                    assert!(!state.latch);
                    assert_eq!(state.confirmed, 2);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        worker.abort();
        Ok(())
    })
}

#[test]
fn worker_terminal_commit_supersedes_queued_logout() -> Result<(), WireError> {
    wire_test(async {
        let (session, peer) = wire_admission(1, &[6, 21, 512], None).await?;
        let (link, commands, outbox) = play_channel();
        let projection = Arc::new(Mutex::new(Projection::default()));
        link.register_exchange(ExchangeRequest {
            kind: ExchangeKind::Terminal,
            command: FeatureCommand {
                capability: 512,
                kind: 6248,
                payload: vec![1, 2],
            },
            stamp: None,
            recovery: None,
            projection: Box::new(Owner {
                projection: Arc::clone(&projection),
                terminal: Some(TerminalDisposition::Ended),
            }),
        })
        .ok_or("missing registered terminal")?;
        let worker = tokio::spawn(run_session(session?, commands, outbox));
        let mut peer = Peer(peer);
        let (id, _) = peer.request(6248).await?;
        link.request_logout();
        peer.reply(id, CommandStatus::Accepted, &[2]).await?;
        worker.await?;
        assert!(
            std::iter::from_fn(|| link.poll()).any(|event| matches!(event, PlayEvent::LoggedOut))
        );
        assert_eq!(
            projection_lock(&projection).outcomes,
            [ExchangeOutcome::Terminal(TerminalDisposition::Ended)]
        );
        assert!(matches!(
            oteryn_session::read_frame(&mut peer.0).await,
            Err(oteryn_session::SessionError::Io(ref error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof
        ));
        Ok(())
    })
}

#[test]
fn claimed_delta_survives_activation_after_the_correlated_result() -> Result<(), WireError> {
    use std::{
        future::{Future, poll_fn},
        pin::pin,
        task::Poll,
    };
    wire_test(async {
        let (session, peer) = wire_admission(1, &[6, 21], None).await?;
        let mut session = session?;
        let gate = oteryn_session::LogoutGateOwner::default();
        session.set_logout_gate(gate.fence().clone());
        let mut peer = Peer(peer);
        let step = pin!(session.step(StepDirection::East));
        let mut step = step;
        let (id, _) = tokio::select! {
            result = &mut step => return Err(format!("step completed early: {result:?}").into()),
            request = peer.request(1) => request?,
        };
        let payload =
            wire::world_spatial::encode_step_result(wire::world_spatial::StepDisposition::Moved);
        peer.reply(id, CommandStatus::Accepted, &payload).await?;
        assert!(
            poll_fn(|cx| Poll::Ready(step.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        gate.activate_logout_fence(std::time::Instant::now());
        let spatial = wire::world_spatial_entities::encode_world_spatial_entities_delta(
            &wire::world_spatial_entities::WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: ActorPosition {
                    x: 101,
                    y: 200,
                    floor: 7,
                },
                enter: Vec::new(),
                update: Vec::new(),
                leave: Vec::new(),
            },
        )
        .map_err(SessionError::WorldSpatial)?;
        let delta = wire::encode_state_delta(1, id + 35, 1, 1, 2, 2, &spatial)?;
        oteryn_session::write_frame(&mut peer.0, &delta).await?;
        assert!(step.await?.world_spatial_delta.is_some());
        Ok(())
    })
}

#[path = "consumer_api.rs"]
mod consumer_api;
