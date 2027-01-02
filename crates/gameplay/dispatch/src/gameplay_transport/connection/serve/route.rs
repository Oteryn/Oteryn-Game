//! Execute command routing after ingress, input and capability gates.

use super::*;
use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};

#[must_use]
pub(super) enum StepAction {
    Wait(tokio::time::Instant),
    HolderBusy(crate::gameplay_transport::HolderBusy),
    Dispatch(Dispatch),
}

// Only a step already waiting on this deadline can recover commit latency.
// Keep at least half the interval after a long stall to prevent bursts.
fn remaining_step_interval(
    buffered_at: Option<tokio::time::Instant>,
    previous_due: Option<tokio::time::Instant>,
    committed_at: tokio::time::Instant,
    duration: std::time::Duration,
) -> std::time::Duration {
    match (buffered_at, previous_due) {
        (Some(arrival), Some(due)) if arrival < due && due <= committed_at => {
            duration - committed_at.duration_since(due).min(duration / 2)
        }
        _ => duration,
    }
}

pub(super) async fn step<A: FreshAdmissionAuthority>(
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    arrived_while_buffered: bool,
    buffered_at: Option<tokio::time::Instant>,
) -> StepAction {
    StepAction::Dispatch(
        // SPEED-1 (CONDITIONS-0 §4.3): every player step is paced. An early step waits in the
        // one-step buffer, without a result yet; one that arrived while the buffer was full is
        // refused and nothing moves.
        match decode_step_intent_selected(&session.selected_capabilities.to_vec(), command.payload)
        {
            Err(_) => Dispatch::Step(StepOutcome::rejected(), 0),
            Ok(direction)
                if direction.is_diagonal()
                    && !session.selected_capabilities.contains(
                        oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
                    ) =>
            {
                Dispatch::Step(StepOutcome::rejected(), 0)
            }
            // STEP-PACE-WIRE-1: the receipt is the time left until the pacing clock is due,
            // after the buffered step ran; none when that step did not move.
            Ok(_) if arrived_while_buffered => {
                let now = tokio::time::Instant::now();
                let left = session
                    .pacer
                    .wait_until(now)
                    .map(|due| due.duration_since(now));
                Dispatch::Step(StepOutcome::too_early(), too_early_step_wait_ms(left))
            }
            Ok(direction) => {
                // CHASE-1: client intent wins; the pending chase step and its route drop.
                session.chase_due = None;
                session.chase_yielded = false;
                let deadline = crate::gameplay_transport::operation_deadline(
                    crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                );
                let Ok(wait) = crate::gameplay_transport::within_operation(deadline, async {
                    authority
                        .yield_chase_to_client(session.actor, session.admitted.game_session_id)
                        .await;
                    match session.pacer.wait_until(tokio::time::Instant::now()) {
                        Some(due) => Some(due),
                        None => {
                            begin_actor_step(
                                &mut session.pacer,
                                authority,
                                session.actor,
                                &session.step_holder,
                            )
                            .await
                        }
                    }
                })
                .await
                else {
                    return StepAction::Dispatch(Dispatch::Interrupted(
                        crate::gameplay_transport::WriteState::not_issued(),
                    ));
                };
                if let Some(due) = wait {
                    return StepAction::Wait(due);
                }
                let (outcome, duration) =
                    match crate::gameplay_transport::detect_parked_command(authority.paced_step(
                        session.actor,
                        session.admitted.game_session_id,
                        direction,
                    ))
                    .await
                    {
                        Ok(outcome) => outcome,
                        Err(busy) => {
                            record_actor_step(
                                &mut session.pacer,
                                authority,
                                session.actor,
                                &session.step_holder,
                                None,
                            )
                            .await;
                            return StepAction::HolderBusy(busy);
                        }
                    };
                // The command still terminalizes its committed STEP if
                // owner notification used up the remaining publication time.
                let deadline = crate::gameplay_transport::operation_deadline(
                    crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                );
                let _ = crate::gameplay_transport::within_operation(deadline, async {
                    let remaining = duration.map(|interval| {
                        remaining_step_interval(
                            buffered_at,
                            session.pacer.next_due(),
                            tokio::time::Instant::now(),
                            interval,
                        )
                    });
                    let _moved_at = record_actor_step(
                        &mut session.pacer,
                        authority,
                        session.actor,
                        &session.step_holder,
                        remaining,
                    )
                    .await;
                    if outcome.disposition == StepDisposition::Moved {
                        #[cfg(feature = "qualification-clock")]
                        if let Some(duration) = duration {
                            step_clock_trace::moved(
                                session,
                                command.command_id,
                                _moved_at,
                                duration,
                            );
                        }
                        authority
                            .committed_paced_movement(session.admitted, outcome.moved_to)
                            .await;
                    }
                })
                .await;
                // STEP-PACE-WIRE-1: a moved step's receipt is the duration just recorded.
                let wait = if outcome.disposition == StepDisposition::Moved {
                    moved_step_wait_ms(duration)
                } else {
                    0
                };
                Dispatch::Step(outcome, wait)
            }
        },
    )
}

fn waiting_command(
    frame: &[u8],
    admitted: AdmittedSession,
    require_session_binding: bool,
) -> Option<oteryn_protocol_oteryn::ClientCommandView<'_>> {
    let command = decode_wire_envelope(frame)
        .and_then(|envelope| envelope.client_command(admitted.continuity.connection_generation))
        .ok()?;
    matches!(
        command_session_matches(frame, admitted, require_session_binding),
        Ok(true)
    )
    .then_some(command)
}

pub(super) fn second_logout(
    frame: &[u8],
    admitted: AdmittedSession,
    require_session_binding: bool,
    next_command_id: u64,
) -> bool {
    is_logout_command(frame, admitted.continuity.connection_generation)
        && waiting_command(frame, admitted, require_session_binding)
            .is_some_and(|command| command.command_id >= next_command_id)
}

/// One decision for an input that arrives (or was held) while a logout runs.
pub(super) enum LogoutInput {
    /// Stale or unbound-required session bytes: no reply, no integrity charge,
    /// no held slot.
    Drop,
    /// A pending or retained retry, consumed through the command stream.
    Consumed,
    /// Hold for after the logout result; `second` flags a distinct logout.
    Hold { second: bool },
}

pub(super) struct WaitingCommands<'a> {
    pub(super) admitted: &'a mut AdmittedSession,
    pub(super) commands: &'a mut SessionCommandStream,
    pub(super) integrity: &'a mut integrity::Integrity,
    pub(super) look_views: routing::item_look::LookViews<'a>,
    pub(super) require_session_binding: bool,
    pub(super) interval: std::time::Duration,
}

impl WaitingCommands<'_> {
    /// L2: the single eligibility decision shared by the Channel and House
    /// logout waiters, for live reads and the preheld scan alike.
    pub(super) async fn classify_logout_input(
        &mut self,
        stream: &mut (impl AsyncWrite + Unpin),
        authority: &impl FreshAdmissionAuthority,
        frame: &[u8],
    ) -> Result<LogoutInput, ServeEnd> {
        // Malformed envelopes and wrong generations keep their protocol path.
        if matches!(
            command_session_matches(frame, *self.admitted, self.require_session_binding),
            Ok(false)
        ) {
            return Ok(LogoutInput::Drop);
        }
        if self.consume_duplicate(stream, authority, frame).await? {
            return Ok(LogoutInput::Consumed);
        }
        Ok(LogoutInput::Hold {
            second: second_logout(
                frame,
                *self.admitted,
                self.require_session_binding,
                self.commands.next_command_id(),
            ),
        })
    }

    /// Consume a retry while the ledger still holds its outcome or pending reservation.
    pub(super) async fn consume_duplicate(
        &mut self,
        stream: &mut (impl AsyncWrite + Unpin),
        authority: &impl FreshAdmissionAuthority,
        frame: &[u8],
    ) -> Result<bool, ServeEnd> {
        let Some(command) = waiting_command(frame, *self.admitted, self.require_session_binding)
        else {
            return Ok(false);
        };
        if command.command_id >= self.commands.next_command_id() {
            return Ok(false);
        }
        tokio::time::timeout(
            self.interval,
            super::command::selected_for_controller(authority, *self.admitted, command),
        )
        .await
        .map_err(|_| ServeEnd::Disconnected)??;
        let sequence = self.admitted.continuity.server_sequence;
        let replay = match self
            .commands
            .begin_command(command, self.admitted, sequence, false)
        {
            Ok(CommandAction::Pending) => None,
            Ok(CommandAction::Replay(reply, binding)) => Some((reply, binding)),
            // Preserve the ordinary protocol-error path for expired or invalid input.
            Ok(CommandAction::Execute | CommandAction::ReplayControl(_)) | Err(_) => {
                return Ok(false);
            }
        };
        self.integrity.admit().await;
        if let Some((reply, binding)) = replay {
            tokio::time::timeout(
                self.interval,
                Box::pin(outbound::replay(
                    stream,
                    authority,
                    self.admitted,
                    command,
                    reply,
                    &binding,
                    self.look_views,
                )),
            )
            .await
            .map_err(|_| {
                crate::gameplay_transport::tcp_tls::record_transport_timeout("replay");
                ServeEnd::Disconnected
            })??;
        }
        Ok(true)
    }
}

async fn classify_waiting_logout(
    stream: &mut (impl AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    frame: &[u8],
) -> Result<LogoutInput, ServeEnd> {
    session.admitted.continuity.server_sequence = session.sequence;
    let outcome = WaitingCommands {
        admitted: &mut session.admitted,
        commands: &mut session.commands,
        integrity: &mut session.integrity,
        look_views: routing::item_look::LookViews {
            items: session.item_view.as_ref(),
            visibility: session.visibility.as_ref(),
        },
        require_session_binding: session.require_session_binding,
        interval: session.policy.interval,
    }
    .classify_logout_input(stream, authority, frame)
    .await;
    session.sequence = session.admitted.continuity.server_sequence;
    outcome
}

pub(super) async fn consume_waiting_duplicate(
    stream: &mut (impl AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    frame: &[u8],
) -> Result<bool, ServeEnd> {
    session.admitted.continuity.server_sequence = session.sequence;
    let outcome = WaitingCommands {
        admitted: &mut session.admitted,
        commands: &mut session.commands,
        integrity: &mut session.integrity,
        look_views: routing::item_look::LookViews {
            items: session.item_view.as_ref(),
            visibility: session.visibility.as_ref(),
        },
        require_session_binding: session.require_session_binding,
        interval: session.policy.interval,
    }
    .consume_duplicate(stream, authority, frame)
    .await;
    session.sequence = session.admitted.continuity.server_sequence;
    outcome
}

async fn hold_logout_input(
    stream: &mut (impl AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    input: (Vec<u8>, bool, tokio::time::Instant),
    outcome: &mut CommandOutcome,
) {
    match classify_waiting_logout(stream, authority, session, &input.0).await {
        Ok(LogoutInput::Drop | LogoutInput::Consumed) => {}
        Ok(LogoutInput::Hold { second }) => {
            outcome.second_logout |= second;
            session.held.push_back(input);
        }
        // As with EOF, keep polling the logout owner through its settlement.
        Err(_) => outcome.lost_while_logging_out = true,
    }
}

async fn logout<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    outcome: &mut CommandOutcome,
) -> Result<Dispatch, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Ok(
        // LOGOUT-WIRE-1 (§1.6): a non-empty intent is REJECTED with an empty payload before
        // any authority call. While the logout runs, new commands are held in order for
        // after its result (LOGOUT-RL-01): another logout among them is a protocol error.
        if decode_logout_intent(command.payload).is_err() {
            Dispatch::Unregistered
        } else {
            let Some(original) = crate::gameplay_transport::PendingCommand::from_wire(
                session.admitted.game_session_id,
                command,
            ) else {
                return Ok(Dispatch::Unregistered);
            };
            // A paced step can already have held the frames that follow this logout.
            for _ in 0..session.held.len() {
                let Some(input) = session.held.pop_front() else {
                    break;
                };
                Box::pin(hold_logout_input(
                    stream, authority, session, input, outcome,
                ))
                .await;
                if outcome.lost_while_logging_out {
                    break;
                }
            }
            let logout = super::super::super::logout::with_logout_command(
                session.generation,
                command.command_id,
                super::super::super::logout::settled_logout_reply(
                    authority.logout_command(session.admitted, command.command_id),
                ),
            );
            #[cfg(feature = "qualification-clock")]
            let logout = step_clock_trace::observe_logout(logout);
            let mut logout = std::pin::pin!(logout);
            let reply = loop {
                let reading = !outcome.lost_while_logging_out
                    && session.held.len() < MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP;
                let next = {
                    let mut read = std::pin::pin!(session.frames.next(stream));
                    std::future::poll_fn(|context| {
                        if let std::task::Poll::Ready(reply) = logout.as_mut().poll(context) {
                            return std::task::Poll::Ready(Ok(reply));
                        }
                        if reading && let std::task::Poll::Ready(read) = read.as_mut().poll(context)
                        {
                            return std::task::Poll::Ready(Err(read));
                        }
                        std::task::Poll::Pending
                    })
                    .await
                };
                match next {
                    Ok(reply) => break reply,
                    Err(Ok(frame)) => {
                        Box::pin(hold_logout_input(
                            stream,
                            authority,
                            session,
                            (frame, false, tokio::time::Instant::now()),
                            outcome,
                        ))
                        .await;
                    }
                    Err(Err(_)) => outcome.lost_while_logging_out = true,
                }
            };
            #[cfg(feature = "qualification-clock")]
            let (reply, release) = reply;
            #[cfg(feature = "qualification-clock")]
            {
                outcome.logout_release = release;
            }
            Dispatch::logout(reply, original)
        },
    )
}

async fn training(
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Dispatch, ServeEnd> {
    let result = crate::gameplay_transport::loop_training::wire::dispatch(
        authority,
        session.admitted,
        UseCommand {
            game_session_id: session.admitted.game_session_id,
            command_id: command.command_id,
            item_fence: session.admitted.item_fence,
        },
        command.command_type,
        command.payload,
        session.item_view.as_ref(),
    )
    .await
    .ok_or(ServeEnd::ControlLost("loop_training"))?;
    Ok(Dispatch::Training(result))
}

// Build the selected handler future without reserving its storage in the router poll frame.
#[inline(never)]
fn start_registered<F: Future>(make: impl FnOnce() -> F) -> std::pin::Pin<Box<F>> {
    Box::pin(make())
}

include!(concat!(env!("OUT_DIR"), "/mechanic_routes.rs"));

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "registry_tests.rs"]
mod registry_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::gameplay_transport::{
        ReceiptOutcome,
        capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        item_view::{InventoryItems, ViewItem},
        session_ingress::SessionCommands,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue,
        container_tree::CAPABILITY_CONTAINER_TREE_V1,
        decode_command_result, encode_client_command,
        hotkey_equip::{CAPABILITY_HOTKEY_EQUIP_V1, COMMAND_TYPE_HOTKEY_EQUIP, Request},
        item_view::{
            CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1, EquipmentSlot,
            ItemMoveOutcome,
        },
        logout::{self, LogoutResult},
        world_spatial::encode_step_intent,
    };
    use std::{cell::RefCell, error::Error, time::Duration};

    #[derive(Default)]
    struct Owner {
        commands: SessionCommands,
        equips: RefCell<Vec<u64>>,
    }

    impl FreshAdmissionAuthority for Owner {
        fn session_commands(&self) -> Option<&SessionCommands> {
            Some(&self.commands)
        }

        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(super::super::poll::tests::observation())
        }

        async fn observe_character_inventory(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
        ) -> Option<InventoryItems> {
            Some(InventoryItems::default())
        }

        async fn observe_character_equipment(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
        ) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
            Some(Vec::new())
        }

        async fn hotkey_equip_wait(
            &self,
            _: ExactActorRef,
            command: UseCommand,
            _: Request,
            _: Duration,
        ) -> Option<Duration> {
            Some(if command.command_id == 2 {
                Duration::from_millis(200)
            } else {
                Duration::ZERO
            })
        }

        async fn hotkey_equip(
            &self,
            _: ExactActorRef,
            command: UseCommand,
            _: Request,
        ) -> Result<ReceiptOutcome<ItemMoveOutcome>, crate::durability::HolderBusy> {
            self.equips.borrow_mut().push(command.command_id);
            Ok(ReceiptOutcome::Committed(ItemMoveOutcome::Moved))
        }

        async fn logout(&self, _: AdmittedSession) -> LogoutReply {
            tokio::time::sleep(Duration::from_millis(200)).await;
            LogoutReply::Result(LogoutResult::Busy)
        }
    }

    #[test]
    fn buffered_step_recovers_bounded_commit_latency() {
        let start = tokio::time::Instant::now();
        let interval = Duration::from_millis(550);
        let mut due = start + interval;
        for step in 1..=4 {
            let arrival = due - Duration::from_millis(30);
            let commit = due + Duration::from_millis(120);
            let wait = remaining_step_interval(Some(arrival), Some(due), commit, interval);
            due = commit + wait;
            assert_eq!(due, start + interval * (step + 1));
        }
        let late = due + Duration::from_millis(10);
        let commit = due + interval;
        assert_eq!(
            remaining_step_interval(Some(late), Some(due), commit, interval),
            interval
        );
        assert_eq!(
            remaining_step_interval(Some(start), Some(due), commit, interval),
            interval / 2
        );
    }

    #[test]
    fn retained_retry_does_not_hide_hotkey_replacement() -> Result<(), Box<dyn Error>> {
        run_connection_test(|| retry_during_wait(false))
    }

    #[test]
    fn retained_retry_does_not_drop_successor_after_refused_logout() -> Result<(), Box<dyn Error>> {
        run_connection_test(|| retry_during_wait(true))
    }

    async fn retry_during_wait(logging_out: bool) -> Result<(), Box<dyn Error>> {
        tokio::time::pause();
        let authority = Owner::default();
        let mut admitted =
            super::super::poll::tests::admitted().map_err(|error| error.to_string())?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_ITEM_EQUIP_DROP_V1,
                CAPABILITY_CONTAINER_TREE_V1,
                logout::CAPABILITY_LOGOUT_V1,
                CAPABILITY_HOTKEY_EQUIP_V1,
            ],
        )
        .ok_or("wait fixture capabilities")?;
        let generation = admitted.continuity.connection_generation;
        let frame = |command_id, command_type, payload: &[u8]| {
            encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id,
                    command_type,
                    payload,
                },
            )
        };
        let prior = frame(
            1,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &encode_step_intent(StepDirection::East),
        )?;
        let pending = if logging_out {
            frame(
                2,
                logout::COMMAND_TYPE_LOGOUT_INTENT,
                &logout::encode_logout_intent(),
            )?
        } else {
            frame(2, COMMAND_TYPE_HOTKEY_EQUIP, &1_u32.to_be_bytes())?
        };
        let successor = frame(3, COMMAND_TYPE_HOTKEY_EQUIP, &2_u32.to_be_bytes())?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            super::super::super::serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS)
                .await
        };
        let peer = async {
            for input in [&prior, &pending, &prior, &successor] {
                write_frame(&mut client, input).await?;
            }
            let mut reader = FrameReader::default();
            let mut results = Vec::new();
            loop {
                let response = reader.next(&mut client).await?;
                let envelope = decode_wire_envelope(&response)?;
                assert_ne!(
                    envelope.message_type(),
                    MessageType::ProtocolError,
                    "retry closed the connection: {:?}",
                    oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                );
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload())?;
                    results.push((
                        result.command_id,
                        result.status,
                        result.payload.to_vec(),
                        envelope.server_sequence(),
                    ));
                    if result.command_id == 3 {
                        break;
                    }
                }
            }
            tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
            Ok::<_, Box<dyn Error>>(results)
        };
        let (end, results) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(serving, peer)
        })
        .await?;
        let results = results?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        assert_eq!(
            results.iter().map(|result| result.0).collect::<Vec<_>>(),
            [1, 1, 2, 3]
        );
        assert_eq!(results[1].1, CommandStatus::DuplicateReplay);
        assert_eq!(results[1].2, results[0].2);
        assert!(results.windows(2).all(|pair| pair[0].3 < pair[1].3));
        if logging_out {
            assert_eq!(results[2].1, CommandStatus::Rejected);
            assert_eq!(
                logout::decode_logout_result(&results[2].2)
                    .map_err(|error| format!("{error:?}"))?,
                LogoutResult::Busy
            );
        } else {
            assert_eq!(results[2].1, CommandStatus::Accepted);
            assert_eq!(
                oteryn_protocol_oteryn::hotkey_equip::decode_reply(&results[2].2)
                    .map_err(|error| format!("{error:?}"))?,
                ItemMoveOutcome::Rejected
            );
        }
        assert_eq!(results[3].1, CommandStatus::Accepted);
        assert_eq!(
            oteryn_protocol_oteryn::hotkey_equip::decode_reply(&results[3].2)
                .map_err(|error| format!("{error:?}"))?,
            ItemMoveOutcome::Moved
        );
        assert_eq!(*authority.equips.borrow(), [3]);
        Ok(())
    }
}
