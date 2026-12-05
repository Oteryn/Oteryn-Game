//! Existing SPEED-1 pacing and bounded ingress while the actual House owns the actor.
use super::*;
#[path = "logout.rs"]
mod logout;

pub(in crate::gameplay_transport::connection::serve) enum Event {
    Input(inbound::Input),
    Probe,
    Services,
    PodiumWalk(ParkWake),
}

/// A completed service pass may have consumed its entire period while its
/// appearance read was busy. Keep the next turn one existing period ahead so
/// a queued ACK or command is serviced; probe and STEP deadlines are untouched.
pub(in crate::gameplay_transport::connection::serve) fn services_completed(
    cadence: &mut tokio::time::Interval,
) {
    cadence.reset();
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};

    /// #3760 r1 item 3: a paced STEP buffered inside the pacing window wakes at `due` with an
    /// execution deadline one holder window after `due`, so a session read that yields when
    /// the STEP runs is not already past its deadline.
    #[test]
    fn buffered_paced_step_wakes_at_due_with_a_deadline_after_it()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .start_paused(true)
                    .build()?
                    .block_on(async {
                        let idle = std::time::Duration::from_secs(60);
                        let started = tokio::time::Instant::now();
                        let (mut server, _client) = tokio::io::duplex(4096);
                        let mut queue = Queue::default();
                        let mut cadence = tokio::time::interval_at(started + idle, idle);
                        let mut services = tokio::time::interval_at(started + idle, idle);
                        let due = started + std::time::Duration::from_millis(400);
                        // The frame's own deadline (arrival plus one window) is earlier than
                        // a full window after `due`.
                        let arrival_deadline =
                            started + crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
                        queue.buffer_paced(vec![1, 2, 3], due, started, arrival_deadline);
                        let Event::Input(input) = queue
                            .next(&mut server, 1, &mut cadence, &mut services, None, None)
                            .await
                            .map_err(|_| "buffered STEP event")?
                        else {
                            return Err("the buffered STEP did not wake as input".into());
                        };
                        let woke = tokio::time::Instant::now();
                        assert_eq!(woke, due);
                        assert_eq!(input.park, Some(ParkWake::Paced));
                        assert!(input.buffered_original);
                        assert_eq!(input.received_at, started);
                        assert_eq!(
                            input.deadline,
                            due + crate::gameplay_transport::COMMAND_HOLDER_WINDOW
                        );
                        assert!(input.deadline > woke);
                        Ok(())
                    })
            })?
            .join()
            .map_err(|_| "buffered STEP test thread panicked")?
    }

    #[test]
    fn house_busy_service_turns_dispatch_ready_acks_before_another_service_pass()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .start_paused(true)
                    .build()?
                    .block_on(async {
                        let period = std::time::Duration::from_secs(1);
                        let started = tokio::time::Instant::now();
                        let (mut server, mut client) = tokio::io::duplex(4096);
                        let mut queue = Queue::default();
                        let mut cadence = tokio::time::interval_at(
                            started + IDLE_LIVENESS.interval,
                            IDLE_LIVENESS.interval,
                        );
                        cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        let mut services = tokio::time::interval_at(started + period, period);
                        services.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        for probe_id in 1..=2 {
                            assert!(matches!(
                                queue
                                    .next(&mut server, 1, &mut cadence, &mut services, None, None)
                                    .await
                                    .map_err(|_| "House service event")?,
                                Event::Services
                            ));
                            // Model two complete existing holder windows in the
                            // actual House queue, each ending in a deferred refresh.
                            let entered = tokio::time::Instant::now();
                            tokio::time::sleep(crate::gameplay_transport::COMMAND_HOLDER_WINDOW)
                                .await;
                            assert_eq!(entered.elapsed(), period);
                            let ack = oteryn_protocol_oteryn::encode_liveness_ack(1, probe_id, 0)?;
                            write_frame(&mut client, &ack).await?;
                            services_completed(&mut services);
                            let completed = tokio::time::Instant::now();
                            let Event::Input(input) = queue
                                .next(&mut server, 1, &mut cadence, &mut services, None, None)
                                .await
                                .map_err(|_| "House ACK event")?
                            else {
                                return Err("due service overtook a ready ACK".into());
                            };
                            assert_eq!(input.frame, ack);
                            assert!(!input.buffered_original);
                            assert!(!input.arrived_while_buffered);
                            assert_eq!(tokio::time::Instant::now(), completed);
                        }
                        // Completion resets no probe deadline: at the five-second
                        // tie the original probe priority still wins.
                        assert!(matches!(
                            queue
                                .next(&mut server, 1, &mut cadence, &mut services, None, None)
                                .await
                                .map_err(|_| "House probe event")?,
                            Event::Probe
                        ));
                        assert_eq!(
                            tokio::time::Instant::now(),
                            started + IDLE_LIVENESS.interval
                        );
                        Ok(())
                    })
            })?
            .join()
            .map_err(|_| "House service queue test thread panicked")?
    }

    #[test]
    fn hireling_house_step_buffer_keeps_original_and_bounds_later_wire_frames()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?
            .block_on(async {
                let frame = |id| {
                    encode_client_command(
                        1,
                        &ClientCommandValue {
                            command_id: id,
                            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                            payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                                StepDirection::East,
                            ),
                        },
                    )
                };
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let mut queue = Queue::default();
                let due = tokio::time::Instant::now() + std::time::Duration::from_millis(50);
                let original = frame(1)?;
                queue.buffer(
                    original.clone(),
                    due,
                    tokio::time::Instant::now(),
                    tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
                    true,
                );
                for id in 2..=65 {
                    write_frame(&mut client, &frame(id)?).await?;
                }
                let mut cadence = tokio::time::interval_at(
                    due + std::time::Duration::from_secs(1),
                    std::time::Duration::from_secs(1),
                );
                let mut services = tokio::time::interval_at(
                    due + std::time::Duration::from_secs(1),
                    std::time::Duration::from_secs(1),
                );
                let Event::Input(input) = queue
                    .next(&mut server, 1, &mut cadence, &mut services, None, None)
                    .await
                    .map_err(|_| "House ingress")?
                else {
                    return Err("buffered step must run before cadence".into());
                };
                assert_eq!(input.frame, original);
                assert!(input.buffered_original);
                assert!(!input.arrived_while_buffered);
                assert_eq!(tokio::time::Instant::now(), due);
                assert_eq!(queue.held.len(), MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP);
                for id in 2..=65 {
                    let Event::Input(input) = queue
                        .next(&mut server, 1, &mut cadence, &mut services, None, None)
                        .await
                        .map_err(|_| "House held ingress")?
                    else {
                        return Err("held command must retain order".into());
                    };
                    assert_eq!(input.frame, frame(id)?);
                    assert!(input.arrived_while_buffered);
                    assert!(!input.buffered_original);
                }
                Ok(())
            })
    }
}

#[derive(Default)]
pub(in crate::gameplay_transport::connection::serve) struct Queue {
    frames: FrameReader,
    buffered: Option<BufferedStep>,
    podium: Option<PodiumDue>,
    held: std::collections::VecDeque<(Vec<u8>, bool, tokio::time::Instant)>,
}

enum PodiumDue {
    Paced(tokio::time::Instant),
    Holder {
        earliest: tokio::time::Instant,
        deadline: tokio::time::Instant,
    },
}

impl Queue {
    pub(in crate::gameplay_transport::connection::serve) fn with_frames(
        frames: FrameReader,
    ) -> Self {
        Self {
            frames,
            ..Self::default()
        }
    }

    pub(in crate::gameplay_transport::connection::serve) fn set_podium_due(
        &mut self,
        due: Option<tokio::time::Instant>,
    ) {
        self.podium = due.map(PodiumDue::Paced);
    }

    pub(in crate::gameplay_transport::connection::serve) fn set_podium_park(
        &mut self,
        earliest: tokio::time::Instant,
        deadline: tokio::time::Instant,
    ) {
        self.podium = Some(PodiumDue::Holder { earliest, deadline });
    }

    pub(in crate::gameplay_transport::connection::serve) fn buffer(
        &mut self,
        frame: Vec<u8>,
        due: tokio::time::Instant,
        received_at: tokio::time::Instant,
        deadline: tokio::time::Instant,
        paced: bool,
    ) {
        self.buffered = Some(BufferedStep {
            frame,
            due,
            received_at,
            deadline,
            holder_waiter: None,
            write: crate::gameplay_transport::WriteState::Absent,
            paced,
            eof_recovery: paced,
        });
    }

    /// Buffers a paced STEP for `due`. Its execution deadline counts from `due`, not from the
    /// frame's arrival, and keeps a later deadline the frame already carried, so the wake
    /// time is never an already-elapsed execution deadline (#3760 r1 item 3).
    pub(in crate::gameplay_transport::connection::serve) fn buffer_paced(
        &mut self,
        frame: Vec<u8>,
        due: tokio::time::Instant,
        received_at: tokio::time::Instant,
        deadline: tokio::time::Instant,
    ) {
        let deadline = (due + crate::gameplay_transport::COMMAND_HOLDER_WINDOW).max(deadline);
        self.buffer(frame, due, received_at, deadline, true);
    }

    pub(in crate::gameplay_transport::connection::serve) fn park(&mut self, step: BufferedStep) {
        self.buffered = Some(step);
    }

    pub(in crate::gameplay_transport::connection::serve) async fn next<S: AsyncRead + Unpin>(
        &mut self,
        stream: &mut S,
        generation: u64,
        cadence: &mut tokio::time::Interval,
        services: &mut tokio::time::Interval,
        root: Option<&crate::durability::DurabilityRoot>,
        podium_waiter: Option<&crate::durability::HolderWaiter>,
    ) -> Result<Event, ServeEnd> {
        enum Ready {
            Frame(Result<Vec<u8>, ServeEnd>),
            Due(ParkWake),
            Held,
            Probe,
            Services,
            PodiumWalk(ParkWake),
        }
        loop {
            let mut due = self.buffered.as_ref().map(|step| {
                Box::pin(async move {
                    if step.paced {
                        tokio::time::sleep_until(step.due).await;
                        ParkWake::Paced
                    } else {
                        wait_parked(root, step.holder_waiter.as_ref(), step.due, step.deadline)
                            .await
                    }
                })
            });
            let mut podium = self.podium.as_ref().map(|due| {
                Box::pin(async move {
                    match due {
                        PodiumDue::Paced(at) => {
                            tokio::time::sleep_until(*at).await;
                            ParkWake::Paced
                        }
                        PodiumDue::Holder { earliest, deadline } => {
                            wait_parked(root, podium_waiter, *earliest, *deadline).await
                        }
                    }
                })
            });
            let held_ready = self.buffered.is_none() && !self.held.is_empty();
            let reading = self.held.len() < MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP;
            let ready = {
                let mut read = std::pin::pin!(self.frames.next(stream));
                std::future::poll_fn(|cx| {
                    if cadence.poll_tick(cx).is_ready() {
                        return std::task::Poll::Ready(Ready::Probe);
                    }
                    if services.poll_tick(cx).is_ready() {
                        return std::task::Poll::Ready(Ready::Services);
                    }
                    if let Some(due) = due.as_mut()
                        && let std::task::Poll::Ready(wake) = due.as_mut().poll(cx)
                    {
                        return std::task::Poll::Ready(Ready::Due(wake));
                    }
                    if held_ready {
                        return std::task::Poll::Ready(Ready::Held);
                    }
                    if reading && let std::task::Poll::Ready(frame) = read.as_mut().poll(cx) {
                        return std::task::Poll::Ready(Ready::Frame(
                            frame.map_err(|_| ServeEnd::Disconnected),
                        ));
                    }
                    if let Some(due) = podium.as_mut()
                        && let std::task::Poll::Ready(wake) = due.as_mut().poll(cx)
                    {
                        return std::task::Poll::Ready(Ready::PodiumWalk(wake));
                    }
                    std::task::Poll::Pending
                })
                .await
            };
            drop(due);
            drop(podium);
            let (
                frame,
                arrived_while_buffered,
                buffered_original,
                received_at,
                deadline,
                holder_waiter,
                park,
                write,
            ) = match ready {
                Ready::Probe => return Ok(Event::Probe),
                Ready::Services => return Ok(Event::Services),
                Ready::PodiumWalk(wake) => {
                    self.podium = None;
                    return Ok(Event::PodiumWalk(wake));
                }
                Ready::Due(wake) => {
                    let step = self.buffered.take().ok_or(ServeEnd::Disconnected)?;
                    (
                        step.frame,
                        false,
                        true,
                        step.received_at,
                        step.deadline,
                        step.holder_waiter,
                        Some(wake),
                        step.write,
                    )
                }
                Ready::Held => {
                    let (frame, behind, received_at) =
                        self.held.pop_front().ok_or(ServeEnd::Disconnected)?;
                    (
                        frame,
                        behind,
                        false,
                        received_at,
                        received_at + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                        None,
                        None,
                        crate::gameplay_transport::WriteState::Absent,
                    )
                }
                Ready::Frame(frame) => {
                    let frame = frame?;
                    if let Some(buffered) = &self.buffered
                        && !matches!(decode_wire_envelope(&frame),
                        Ok(envelope) if envelope.connection_generation() == generation
                            && envelope.message_type() == MessageType::LivenessAck)
                    {
                        self.held
                            .push_back((frame, buffered.paced, tokio::time::Instant::now()));
                        continue;
                    }
                    let received_at = tokio::time::Instant::now();
                    (
                        frame,
                        false,
                        false,
                        received_at,
                        received_at + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                        None,
                        None,
                        crate::gameplay_transport::WriteState::Absent,
                    )
                }
            };
            return Ok(Event::Input(inbound::Input {
                frame,
                arrived_while_buffered,
                buffered_original,
                received_at,
                deadline,
                holder_waiter,
                park,
                write,
            }));
        }
    }
}

impl State {
    pub(in crate::gameplay_transport::connection::serve) fn step_due(
        &self,
    ) -> tokio::time::Instant {
        let now = tokio::time::Instant::now();
        self.pacer.wait_until(now).unwrap_or(now)
    }

    pub(in crate::gameplay_transport::connection::serve) async fn step<
        A: FreshAdmissionAuthority,
    >(
        &mut self,
        authority: &A,
        admitted: &AdmittedSession,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
        arrived_while_buffered: bool,
    ) -> route::StepAction {
        let dispatch = match decode_step_intent_selected(
            admitted.continuity.selected_capabilities.as_slice(),
            command.payload,
        ) {
            Err(_) => Dispatch::Step(StepOutcome::rejected(), 0),
            Ok(_) if arrived_while_buffered => {
                let now = tokio::time::Instant::now();
                let left = self
                    .pacer
                    .wait_until(now)
                    .map(|due| due.duration_since(now));
                Dispatch::Step(
                    StepOutcome::too_early(),
                    if self.step_wait_receipts {
                        too_early_step_wait_ms(left)
                    } else {
                        0
                    },
                )
            }
            Ok(direction) => {
                authority
                    .yield_chase_to_client(self.actor, admitted.game_session_id)
                    .await;
                let wait = match self.pacer.wait_until(tokio::time::Instant::now()) {
                    Some(due) => Some(due),
                    None => {
                        begin_actor_step(&mut self.pacer, authority, self.actor, &self.step_holder)
                            .await
                    }
                };
                if let Some(due) = wait {
                    return route::StepAction::Wait(due);
                }
                let (outcome, duration) = match crate::gameplay_transport::detect_parked_command(
                    authority.paced_step(self.actor, admitted.game_session_id, direction),
                )
                .await
                {
                    Ok(outcome) => outcome,
                    Err(busy) => {
                        record_actor_step(
                            &mut self.pacer,
                            authority,
                            self.actor,
                            &self.step_holder,
                            None,
                        )
                        .await;
                        return route::StepAction::HolderBusy(busy);
                    }
                };
                record_actor_step(
                    &mut self.pacer,
                    authority,
                    self.actor,
                    &self.step_holder,
                    duration,
                )
                .await;
                let wait =
                    if self.step_wait_receipts && outcome.disposition == StepDisposition::Moved {
                        moved_step_wait_ms(duration)
                    } else {
                        0
                    };
                Dispatch::Step(outcome, wait)
            }
        };
        route::StepAction::Dispatch(dispatch)
    }
}
