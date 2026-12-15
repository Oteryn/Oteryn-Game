//! The real connection must not read lock-bearing channel metadata after an ordinary line.
use super::*;
use oteryn_gameplay_social_rules::spam::{BUCKET_LINES, ChatLimiter, ChatRefusal};
use oteryn_protocol_oteryn::chat::{
    self, ChatDisposition, ChatIntent, ChatIntentResult, ChatRoom, private_channel::ChatChannelList,
};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::{future::Future, time::Duration};
use tokio::time::Instant;

struct BurstOwner {
    start: Instant,
    limiter: RefCell<ChatLimiter>,
    gates: RefCell<Vec<Instant>>,
    background: Cell<bool>,
}

impl FreshAdmissionAuthority for BurstOwner {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn background_operation<F: Future>(&self, future: F) -> F::Output {
        self.background.set(true);
        let result = future.await;
        self.background.set(false);
        result
    }

    async fn public_chat_preflight(
        &self,
        _: AdmittedSession,
        _: u64,
        intent: &ChatIntent,
    ) -> Option<Option<ChatIntentResult>> {
        assert!(matches!(
            intent,
            ChatIntent::Room {
                room: ChatRoom::World,
                ..
            }
        ));
        let previous = self.gates.borrow().len();
        if previous + 1 == usize::from(BUCKET_LINES) {
            // Normal elapsed time elsewhere in the burst, still well inside the refill window.
            tokio::time::sleep(Duration::from_millis(474)).await;
        }
        let now = Instant::now();
        self.gates.borrow_mut().push(now);
        let elapsed = u64::try_from((now - self.start).as_micros()).ok()?;
        let (disposition, wait_seconds) = match self
            .limiter
            .borrow_mut()
            .pre_gate_relay(false, SemanticTimeMicros::from_micros(elapsed))
        {
            Ok(()) => (ChatDisposition::Ok, 0),
            Err(ChatRefusal::Muted { seconds }) => (ChatDisposition::Muted, seconds),
            Err(_) => return Some(None),
        };
        Some(Some(ChatIntentResult {
            disposition,
            wait_seconds,
        }))
    }

    async fn chat_channel_list_bound(&self, _: AdmittedSession) -> Option<ChatChannelList> {
        if !self.background.get() && self.gates.borrow().len() == usize::from(BUCKET_LINES) {
            // Model a contended World lock on the private list read after the fourth reply.
            tokio::time::sleep(Duration::from_millis(2_046)).await;
        }
        None
    }
}

fn burst(check: fn(Duration, &[ChatIntentResult])) -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async {
                tokio::time::pause();
                let owner = BurstOwner {
                    start: Instant::now(),
                    limiter: RefCell::new(ChatLimiter::new(SemanticTimeMicros::from_micros(0))),
                    gates: RefCell::new(Vec::new()),
                    background: Cell::new(false),
                };
                let mut admitted = positioned()?;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[6, 7, 80, 259],
                )
                .ok_or("public and private chat capabilities")?;
                let generation = admitted.continuity.connection_generation;
                let first = admitted.continuity.next_command_id;
                let frames = (first..=first + u64::from(BUCKET_LINES))
                    .map(|command_id| {
                        let payload = chat::encode_chat_intent(&ChatIntent::Room {
                            room: ChatRoom::World,
                            text: format!("Burst line {command_id}"),
                        })
                        .map_err(|err| format!("{err:?}"))?;
                        Ok(oteryn_protocol_oteryn::encode_client_command(
                            generation,
                            &oteryn_protocol_oteryn::ClientCommandValue {
                                command_id,
                                command_type: chat::COMMAND_TYPE_CHAT_INTENT,
                                payload: &payload,
                            },
                        )?)
                    })
                    .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
                let (end, frames) = drive_session(&owner, admitted, &frames).await?;
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                    "{end:?}"
                );
                let mut replies = Vec::new();
                for frame in frames {
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply =
                            oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                        assert_eq!(reply.command_id, first + u64::try_from(replies.len())?);
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        replies.push(
                            chat::decode_chat_intent_result(reply.payload)
                                .map_err(|err| format!("{err:?}"))?,
                        );
                    }
                }
                let gates = owner.gates.borrow();
                let lines = usize::from(BUCKET_LINES);
                assert_eq!(gates.len(), lines + 1);
                assert_eq!(replies.len(), lines + 1);
                check(gates[lines] - gates[lines - 1], &replies);
                Ok(())
            })
            .map_err(|err| err.to_string())
        })?
        .join()
        .map_err(|_| "chat burst connection test panicked")?
        .map_err(Into::into)
}

#[test]
fn chat_burst_has_no_connection_phase_stall() -> Result<(), Box<dyn Error>> {
    burst(|gap, _| assert_eq!(gap, Duration::ZERO, "gap from fourth to fifth World gate"))
}

#[test]
fn chat_burst_reaches_mute_threshold() -> Result<(), Box<dyn Error>> {
    burst(|_, replies| {
        let (accepted, last) = replies.split_at(usize::from(BUCKET_LINES));
        assert!(
            accepted
                .iter()
                .all(|reply| reply.disposition == ChatDisposition::Ok)
        );
        assert_eq!(
            last[0],
            ChatIntentResult {
                disposition: ChatDisposition::Muted,
                wait_seconds: 5
            }
        );
    })
}
