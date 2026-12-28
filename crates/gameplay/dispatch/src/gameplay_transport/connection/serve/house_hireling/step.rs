//! Existing SPEED-1 pacing and bounded ingress while the actual House owns the actor.
use super::*;
#[path = "logout.rs"]
mod logout;
#[cfg(test)]
#[allow(
    dead_code,
    reason = "the auto-mounted podium matrix runs on only one PostgreSQL shard"
)]
#[path = "../../../postgres_tests/house_podium_eof/queue.rs"]
mod podium_eof_tests;

// The original House podium input grace also applies to buffered STEP turns.
const DUE_INPUT_GRACE: std::time::Duration = std::time::Duration::from_millis(50);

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

    #[tokio::test(start_paused = true)]
    async fn house_podium_held_projection_gets_a_full_budget_at_dequeue()
    -> Result<(), Box<dyn std::error::Error>> {
        let frame = |id, command_type| {
            encode_client_command(
                1,
                &ClientCommandValue {
                    command_id: id,
                    command_type,
                    payload: &[],
                },
            )
        };
        let arrival = tokio::time::Instant::now();
        let budget = crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
        let due = arrival + budget * 2;
        let (mut server, mut client) = tokio::io::duplex(4096);
        let mut queue = Queue::default();
        queue.set_podium_due(Some(due));
        let lookup = frame(
            2,
            oteryn_protocol_oteryn::weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
        )?;
        queue.hold_for_podium(lookup.clone(), false, arrival, 2);
        let projection = frame(3, oteryn_protocol_oteryn::house_podium::COMMAND_PROJECTION)?;
        write_frame(&mut client, &projection).await?;
        let mut cadence = tokio::time::interval_at(due + budget, budget);
        let mut services = tokio::time::interval_at(due + budget, budget);
        assert!(matches!(
            queue
                .next(&mut server, 1, &mut cadence, &mut services, None, None)
                .await
                .map_err(|_| "House podium wake")?,
            Event::PodiumWalk(ParkWake::Paced)
        ));
        queue.set_podium_due(None);
        for frame in [lookup, projection] {
            let Event::Input(input) = queue
                .next(&mut server, 1, &mut cadence, &mut services, None, None)
                .await
                .map_err(|_| "House podium successor")?
            else {
                return Err("expected the podium successors in wire order".into());
            };
            assert_eq!(input.frame, frame);
            assert_eq!(input.received_at, arrival);
            assert_eq!(input.dispatched_at, tokio::time::Instant::now());
            assert!(input.dispatched_at >= due);
            assert_eq!(input.deadline, input.dispatched_at + budget);
        }
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn house_lookahead_does_not_publish_a_held_envelope_failure()
    -> Result<(), Box<dyn std::error::Error>> {
        let now = tokio::time::Instant::now();
        let period = std::time::Duration::from_secs(1);
        let due = now + period;
        let mut cadence = tokio::time::interval_at(due + period, period);
        let mut services = tokio::time::interval_at(due + period, period);
        let (mut server, mut client) = tokio::io::duplex(4096);
        let mut queue = Queue::default();
        let house = b"oteryn:content.house.lookahead";
        let mut exit = vec![8, 2, 18, u8::try_from(house.len())?];
        exit.extend_from_slice(house);
        let original = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: 1,
                command_type: oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
                payload: &exit,
            },
        )?;
        queue.buffer(
            original.clone(),
            due,
            now,
            due + period,
            FrameAdmission::new(now, now, false),
        );
        let malformed = vec![0xff];
        write_frame(&mut client, &malformed).await?;
        let (event, failure) = crate::gameplay_transport::listener::capture_transport_failure(
            queue.next(&mut server, 1, &mut cadence, &mut services, None, None),
        )
        .await;
        assert!(matches!(event, Ok(Event::Input(input)) if input.frame == original));
        assert!(
            failure.is_none(),
            "a held envelope cannot publish loss during the transfer turn"
        );
        let event = queue
            .next(&mut server, 1, &mut cadence, &mut services, None, None)
            .await;
        assert!(matches!(event, Ok(Event::Input(input)) if input.frame == malformed));
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn paced_house_step_has_execution_time_when_it_wakes() -> Result<(), &'static str> {
        let now = tokio::time::Instant::now();
        let due = now + std::time::Duration::from_millis(50);
        let (mut server, _client) = tokio::io::duplex(4096);
        let mut queue = Queue::default();
        queue.buffer(
            vec![1],
            due,
            now,
            now + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
            FrameAdmission::new(now, now, false),
        );
        let period = std::time::Duration::from_secs(1);
        let mut cadence = tokio::time::interval_at(due + period, period);
        let mut services = tokio::time::interval_at(due + period, period);
        let Event::Input(input) = queue
            .next(&mut server, 1, &mut cadence, &mut services, None, None)
            .await
            .map_err(|_| "House ingress")?
        else {
            return Err("expected paced input");
        };
        assert_eq!(tokio::time::Instant::now(), due);
        assert!(
            tokio::time::timeout_at(input.deadline, tokio::time::sleep(period / 100))
                .await
                .is_ok(),
            "a yielding input acquisition must fit after the pacing wake"
        );
        Ok(())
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
                let received_at = tokio::time::Instant::now();
                queue.buffer(
                    original.clone(),
                    due,
                    received_at,
                    received_at + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                    FrameAdmission::new(received_at, received_at, false),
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
    podium_successor: Option<u64>,
    due_input: Option<DueInput>,
    held: std::collections::VecDeque<HeldFrame>,
    /// L2: the House session and its binding requirement. A frame of another
    /// session never takes a held slot.
    session: Option<(AdmittedSession, bool)>,
}

pub(in crate::gameplay_transport::connection::serve) struct HeldFrame {
    pub(in crate::gameplay_transport::connection::serve) frame: Vec<u8>,
    arrived_while_buffered: bool,
    received_at: tokio::time::Instant,
}

fn command_id(frame: &[u8], generation: u64) -> Option<u64> {
    decode_wire_envelope(frame)
        .and_then(|envelope| envelope.client_command(generation))
        .ok()
        .map(|command| command.command_id)
}

impl HeldFrame {
    fn precedes(&self, generation: u64, next: u64) -> bool {
        command_id(&self.frame, generation).is_some_and(|id| id < next)
    }

    pub(in crate::gameplay_transport::connection::serve) fn dispatch(self) -> inbound::Input {
        let dispatched_at = tokio::time::Instant::now();
        inbound::Input {
            frame: self.frame,
            arrived_while_buffered: self.arrived_while_buffered,
            received_at: self.received_at,
            buffered_original: false,
            admission: None,
            dispatched_at,
            deadline: dispatched_at + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
            holder_waiter: None,
            park: None,
            write: crate::gameplay_transport::WriteState::not_issued(),
        }
    }
}

struct DueInput {
    until: tokio::time::Instant,
    holder_step: Option<u64>,
    took_boundary_command: bool,
}

impl DueInput {
    fn allows(&mut self, frame: &[u8], generation: u64, buffered: Option<u64>) -> bool {
        if tokio::time::Instant::now() < self.until {
            return true;
        }
        if self.took_boundary_command {
            return false;
        }
        // A dispatched ACK, retry or replay can use up the grace. Check the frame
        // already at the head of the stream for a cancellation or retained replay.
        let decisive = command_id(frame, generation)
            .is_some_and(|id| buffered.is_none_or(|original| id.checked_add(1) == Some(original)));
        self.took_boundary_command = decisive;
        decisive
    }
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

    pub(in crate::gameplay_transport::connection::serve) fn bound_to(
        mut self,
        admitted: AdmittedSession,
        require_session_binding: bool,
    ) -> Self {
        self.session = Some((admitted, require_session_binding));
        self
    }

    pub(in crate::gameplay_transport::connection::serve) fn set_podium_due(
        &mut self,
        due: Option<tokio::time::Instant>,
    ) {
        self.due_input = None;
        self.podium = due.map(PodiumDue::Paced);
        if due.is_none() {
            self.podium_successor = None;
        }
    }

    /// No command waits here for its result.
    pub(in crate::gameplay_transport::connection::serve) fn is_quiet(&self) -> bool {
        self.buffered.is_none() && self.podium.is_none() && self.held.is_empty()
    }

    /// The unread input of the socket, for the scope that follows.
    pub(in crate::gameplay_transport::connection::serve) fn take_frames(&mut self) -> FrameReader {
        std::mem::take(&mut self.frames)
    }

    pub(in crate::gameplay_transport::connection::serve) fn set_podium_park(
        &mut self,
        earliest: tokio::time::Instant,
        deadline: tokio::time::Instant,
    ) {
        self.due_input = None;
        self.podium = Some(PodiumDue::Holder { earliest, deadline });
    }

    pub(in crate::gameplay_transport::connection::serve) fn buffer(
        &mut self,
        frame: Vec<u8>,
        due: tokio::time::Instant,
        received_at: tokio::time::Instant,
        deadline: tokio::time::Instant,
        admission: FrameAdmission,
    ) {
        self.park(BufferedStep {
            frame,
            due,
            received_at,
            deadline,
            holder_waiter: None,
            write: crate::gameplay_transport::WriteState::not_issued(),
            admission: Box::new(admission),
            paced: true,
            eof_recovery: true,
        });
    }

    pub(in crate::gameplay_transport::connection::serve) async fn ready_input(
        &mut self,
        stream: &mut (impl AsyncRead + Unpin),
        generation: u64,
        podium_due: bool,
    ) -> Option<HeldFrame> {
        // Due podium turns already arbitrate readable input in `next`.
        if podium_due || self.buffered.is_some() || self.podium_successor.is_some() {
            return None;
        }
        if let Some(held) = self.held.front() {
            if !super::super::poll::is_receipt_input(&held.frame, generation) {
                return None;
            }
            return self.held.pop_front();
        }
        let frame =
            super::super::poll::ready_receipt_input(stream, &mut self.frames, generation).await?;
        Some(HeldFrame {
            frame,
            arrived_while_buffered: false,
            received_at: tokio::time::Instant::now(),
        })
    }

    pub(in crate::gameplay_transport::connection::serve) fn return_input(
        &mut self,
        input: HeldFrame,
    ) {
        self.held.push_front(input);
    }

    pub(in crate::gameplay_transport::connection::serve) fn hold_for_podium(
        &mut self,
        frame: Vec<u8>,
        arrived_while_buffered: bool,
        received_at: tokio::time::Instant,
        command_id: u64,
    ) {
        self.held.push_front(HeldFrame {
            frame,
            arrived_while_buffered,
            received_at,
        });
        self.podium_successor = Some(command_id);
    }

    pub(in crate::gameplay_transport::connection::serve) fn park(&mut self, step: BufferedStep) {
        self.due_input = None;
        self.buffered = Some(step);
    }

    pub(in crate::gameplay_transport::connection::serve) fn cancel_buffered_guard(
        &self,
        commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
        admitted: AdmittedSession,
    ) {
        if let Some(buffered) = &self.buffered {
            buffered.retain_store_read_refusal(commands, &admitted);
            if buffered.eof_recovery {
                let _ = commands.cancel_buffered_guard(
                    &buffered.frame,
                    admitted.continuity.connection_generation,
                    admitted.continuity.server_sequence,
                );
            }
        }
    }

    pub(in crate::gameplay_transport::connection::serve) fn admit_due_step_retry(
        &mut self,
        authority: &impl FreshAdmissionAuthority,
        command_id: u64,
        reserve_limited: impl FnOnce(tokio::time::Instant) -> bool,
    ) -> Option<FrameAdmission> {
        let scan = self.due_input.as_mut()?;
        let original = scan.holder_step?;
        let cutoff = scan.until;
        if !(command_id == original || command_id.checked_add(1) == Some(original))
            || !reserve_limited(cutoff)
        {
            return None;
        }
        // Pending retries and retained replays both use ingress before any new dispatch.
        // End the grace so this retry's deferred charge cannot extend the ready holder turn.
        scan.until = tokio::time::Instant::now();
        Some(FrameAdmission::new(
            authority.gameplay_idle_now(),
            cutoff,
            true,
        ))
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
            Due(ParkWake, Option<Vec<u8>>),
            Held(usize),
            Probe,
            Services,
            PodiumWalk(ParkWake, Option<Vec<u8>>),
        }
        loop {
            // The due socket poll bypasses Tokio's budget to distinguish it from I/O readiness.
            tokio::task::consume_budget().await;
            let mut due = self.buffered.as_ref().map(|step| Box::pin(step.wait(root)));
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
            let buffered_command = self.buffered.as_ref().and_then(|step| {
                decode_wire_envelope(&step.frame)
                    .and_then(|envelope| envelope.client_command(generation))
                    .ok()
            });
            let buffered_id = buffered_command.map(|command| command.command_id);
            let retry_before = buffered_id
                .and_then(|id| id.checked_add(1))
                .or(self.podium_successor);
            let held_ready = if let Some(next) = retry_before {
                // Keep the original reservation or retained outcome available to ingress.
                self.held
                    .iter()
                    .position(|held| held.precedes(generation, next))
            } else {
                (self.buffered.is_none() && !self.held.is_empty()).then_some(0)
            };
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
                    let step = if let Some(step) = self.buffered.as_ref().filter(|_| {
                        self.due_input
                            .as_ref()
                            .is_some_and(|scan| scan.holder_step.is_some())
                    }) {
                        // The holder already gave the STEP a turn. Keep its execution cutoff
                        // even if the lookahead has run into the reserved execution time.
                        let deadline = step
                            .admission
                            .execution_deadline
                            .unwrap_or(step.deadline)
                            .min(step.deadline);
                        Some(if tokio::time::Instant::now() < deadline {
                            ParkWake::Turn
                        } else {
                            ParkWake::Expired
                        })
                    } else {
                        due.as_mut().and_then(|due| match due.as_mut().poll(cx) {
                            std::task::Poll::Ready(wake) => Some(wake),
                            std::task::Poll::Pending => None,
                        })
                    };
                    let walk = podium.as_mut().and_then(|due| match due.as_mut().poll(cx) {
                        std::task::Poll::Ready(wake) => Some(wake),
                        std::task::Poll::Pending => None,
                    });
                    let turn_due = step.is_some() || walk.is_some();
                    let podium_wins = step.is_none() && walk.is_some();
                    let mut scan = turn_due.then(|| {
                        self.due_input.get_or_insert_with(|| {
                            let mut until = tokio::time::Instant::now() + DUE_INPUT_GRACE;
                            let holder_step = if step == Some(ParkWake::Turn)
                                && let Some((buffered, command)) =
                                    self.buffered.as_ref().zip(buffered_command)
                                && command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                            {
                                let cutoff = buffered
                                    .admission
                                    .parked_receipt_deadline()
                                    .unwrap_or(buffered.deadline - PARK_RESERVE);
                                until = until.min(cutoff);
                                Some(command.command_id)
                            } else {
                                None
                            };
                            DueInput {
                                until,
                                holder_step,
                                took_boundary_command: false,
                            }
                        })
                    });
                    if let Some(index) = held_ready
                        && scan.as_deref_mut().is_none_or(|scan| {
                            scan.allows(&self.held[index].frame, generation, buffered_id)
                        })
                    {
                        #[cfg(test)]
                        if podium_wins {
                            podium_eof_tests::held_admitted();
                        }
                        return std::task::Poll::Ready(Ready::Held(index));
                    }
                    let declined_podium_candidate = podium_wins && held_ready.is_some();
                    #[cfg(test)]
                    if reading && declined_podium_candidate {
                        podium_eof_tests::held_declined();
                    }
                    let mut deferred_frame = None;
                    if reading && (held_ready.is_none() || declined_podium_candidate) {
                        let frame = if turn_due {
                            // Check socket readiness even when Tokio's task budget is spent.
                            let mut read =
                                std::pin::pin!(tokio::task::unconstrained(read.as_mut()));
                            match read.as_mut().poll(cx) {
                                std::task::Poll::Pending => read.as_mut().poll(cx),
                                frame => frame,
                            }
                        } else {
                            read.as_mut().poll(cx)
                        };
                        if let std::task::Poll::Ready(frame) = frame {
                            // A declined held candidate stays in place. Defer the wire
                            // frame without another ingress decision in that case.
                            // Always propagate a socket error before advancing a due turn.
                            match frame {
                                Ok(frame)
                                    if declined_podium_candidate
                                        || (walk.is_some() && self.podium_successor.is_some())
                                        || scan.is_some_and(|scan| {
                                            !scan.allows(&frame, generation, buffered_id)
                                        }) =>
                                {
                                    deferred_frame = Some(frame);
                                }
                                frame => {
                                    return std::task::Poll::Ready(Ready::Frame(
                                        frame.map_err(|_| ServeEnd::Disconnected),
                                    ));
                                }
                            }
                        }
                    }
                    if let Some(wake) = step {
                        std::task::Poll::Ready(Ready::Due(wake, deferred_frame))
                    } else if let Some(wake) = walk {
                        std::task::Poll::Ready(Ready::PodiumWalk(wake, deferred_frame))
                    } else {
                        std::task::Poll::Pending
                    }
                })
                .await
            };
            drop(due);
            drop(podium);
            let input = match ready {
                Ready::Probe => return Ok(Event::Probe),
                Ready::Services => return Ok(Event::Services),
                Ready::PodiumWalk(wake, frame) => {
                    #[cfg(test)]
                    podium_eof_tests::podium_granted(wake);
                    if let Some(frame) = frame {
                        self.frames.put_back(Ok(frame));
                    }
                    return Ok(Event::PodiumWalk(wake));
                }
                Ready::Due(wake, frame) => {
                    if let Some(frame) = frame {
                        self.frames.put_back(Ok(frame));
                    }
                    self.due_input = None;
                    let step = self.buffered.take().ok_or(ServeEnd::Disconnected)?;
                    let (dispatched_at, deadline) = wake.command_timing(
                        step.received_at,
                        step.deadline,
                        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                    );
                    inbound::Input {
                        frame: step.frame,
                        arrived_while_buffered: false,
                        buffered_original: true,
                        admission: Some(step.admission),
                        received_at: step.received_at,
                        dispatched_at,
                        deadline,
                        holder_waiter: step.holder_waiter,
                        park: Some(wake),
                        write: step.write,
                    }
                }
                Ready::Held(index) => self
                    .held
                    .remove(index)
                    .ok_or(ServeEnd::Disconnected)?
                    .dispatch(),
                Ready::Frame(frame) => {
                    let mut held = HeldFrame {
                        frame: frame?,
                        arrived_while_buffered: false,
                        received_at: tokio::time::Instant::now(),
                    };
                    // Stale or unbound-required bytes are dropped before they
                    // can occupy held capacity; ingress would drop them anyway.
                    if self.session.is_some_and(|(admitted, required)| {
                        matches!(
                            command_session_matches(&held.frame, admitted, required),
                            Ok(false)
                        )
                    }) {
                        continue;
                    }
                    if self.buffered.is_some() || self.podium_successor.is_some() {
                        let retry =
                            retry_before.is_some_and(|next| held.precedes(generation, next));
                        // A held frame can cross a committed House transfer.
                        // Inspect it here without publishing a terminal failure.
                        let ack = matches!(decode_wire_envelope(&held.frame),
                            Ok(envelope) if envelope.connection_generation() == generation
                                && envelope.message_type() == MessageType::LivenessAck);
                        if !retry && !ack {
                            held.arrived_while_buffered =
                                self.buffered.as_ref().is_some_and(|step| step.paced);
                            self.held.push_back(held);
                            continue;
                        }
                    }
                    held.dispatch()
                }
            };
            return Ok(Event::Input(input));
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
            &admitted.continuity.selected_capabilities.to_vec(),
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
                let prepare = async {
                    authority
                        .yield_chase_to_client(self.actor, admitted.game_session_id)
                        .await;
                    match self.pacer.wait_until(tokio::time::Instant::now()) {
                        Some(due) => Some(due),
                        None => {
                            begin_actor_step(
                                &mut self.pacer,
                                authority,
                                self.actor,
                                &self.step_holder,
                            )
                            .await
                        }
                    }
                };
                let wait = match crate::durability::holder_deadline() {
                    Some(deadline) => match tokio::time::timeout_at(deadline, prepare).await {
                        Ok(wait) => wait,
                        Err(_) => {
                            return route::StepAction::Dispatch(Dispatch::Step(
                                StepOutcome::rejected(),
                                0,
                            ));
                        }
                    },
                    None => prepare.await,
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
