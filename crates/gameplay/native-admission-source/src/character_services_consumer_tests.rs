//! End-to-end consumer loop against a peer that rejects overlapping exchanges.
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::Notify;
const UNSUPPORTED_RENAME_RECEIPT: &[u8] = concat!(
    r#"{"contract_version":2,"operation":"PublishCharacterCommandReceiptV2","#,
    r#""source_authority":"oteryn:character-authority:primary","command":"RenameCharacter","#,
    r#""operation_id":"0192a000-0000-7000-8000-000000000003","outcome":"REJECTED","#,
    r#""result_code":"CHAR_CMD_UNSUPPORTED","recovery_generation":"1","decided_at":"1790000202"}"#,
)
.as_bytes();

#[derive(Clone, Default)]
struct Clock(Arc<AtomicU64>);
impl ReportClock for Clock {
    fn elapsed(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::SeqCst))
    }
    fn unix_now(&self) -> i64 {
        1790000202
    }
    async fn sleep(&self, duration: Duration) {
        self.0.fetch_add(
            duration.as_millis().try_into().unwrap_or(u64::MAX),
            Ordering::SeqCst,
        );
        tokio::task::yield_now().await;
    }
}
#[derive(Default)]
struct State {
    operations: Vec<Operation>,
    active: usize,
    maximum: usize,
    published: bool,
}
struct Peer {
    state: Arc<Mutex<State>>,
    done: Arc<Notify>,
}
impl CommandSource for Peer {
    async fn exchange(&mut self, operation: Operation, body: &str) -> Result<Vec<u8>, Failure> {
        {
            let mut s = self.state.lock().map_err(|_| Failure::Unavailable)?;
            s.active += 1;
            s.maximum = s.maximum.max(s.active);
            assert_eq!(s.active, 1, "one exchange per consumer");
            s.operations.push(operation);
        }
        tokio::task::yield_now().await;
        let reply = match operation {
            Operation::ListPendingCharacterCommandsV1 => {
                br#"{"contract_version":1,"pending":[]}"#.to_vec()
            }
            Operation::ListPendingCharacterCommandsV2 => {
                crate::character_services_v2::ListPendingCharacterCommandsV2::decode(
                    body.as_bytes(),
                )
                .map_err(|_| Failure::InvalidResponse)?;
                br#"{"contract_version":2,"pending":[{"command":"RenameCharacter","operation_id":"0192a000-0000-7000-8000-000000000003","source_revision":"19"}]}"#.to_vec()
            }
            Operation::ReadCharacterCommandIntentV2 => {
                crate::character_services_v2::ReadCharacterCommandIntentV2::decode(body.as_bytes())
                    .map_err(|_| Failure::InvalidResponse)?;
                include_bytes!(
                    "../../../../docs/contracts/fixtures/character-services-v2/rename.json"
                )
                .to_vec()
            }
            Operation::PublishCharacterCommandReceiptV2 => {
                assert_eq!(body.as_bytes(), UNSUPPORTED_RENAME_RECEIPT);
                self.state
                    .lock()
                    .map_err(|_| Failure::Unavailable)?
                    .published = true;
                br#"{"contract_version":2,"result":"accepted"}"#.to_vec()
            }
            _ => {
                self.state.lock().map_err(|_| Failure::Unavailable)?.active -= 1;
                return Err(Failure::InvalidResponse);
            }
        };
        let finish = {
            let mut s = self.state.lock().map_err(|_| Failure::Unavailable)?;
            s.active -= 1;
            s.published
                || s.operations
                    .iter()
                    .filter(|&&op| op == Operation::ListPendingCharacterCommandsV1)
                    .count()
                    >= 2
        };
        if finish {
            self.done.notify_one();
        }
        Ok(reply)
    }
}
struct FixedDecider;
impl Decider for FixedDecider {
    async fn decide(&mut self, _command: &str, _operation: &str, _input: Input<'_>) -> Decision {
        Decision::Transient
    }
    async fn decide_services(
        &mut self,
        command: &str,
        operation: &str,
        source_revision: u64,
        input: Input<'_>,
    ) -> Decision {
        assert_eq!(command, "RenameCharacter");
        assert_eq!(operation, "0192a000-0000-7000-8000-000000000003");
        assert_eq!(source_revision, 19);
        assert_eq!(
            input,
            Input::Intent(include_bytes!(
                "../../../../docs/contracts/fixtures/character-services-v2/rename.json"
            ))
        );
        Decision::Publish {
            receipt: UNSUPPORTED_RENAME_RECEIPT.to_vec(),
            result_code: "CHAR_CMD_UNSUPPORTED".into(),
        }
    }
}
fn scenario(enabled: bool) -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let state = Arc::new(Mutex::new(State::default()));
            let done = Arc::new(Notify::new());
            let consumer = Consumer::new(
                Clock::default(),
                Peer {
                    state: state.clone(),
                    done: done.clone(),
                },
                FixedDecider,
                "oteryn:character-authority:primary".into(),
                |_| {},
            )
            .with_services(enabled);
            let mut running = std::pin::pin!(consumer.run());
            let mut completed = std::pin::pin!(done.notified());
            std::future::poll_fn(|cx| {
                if completed.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(Ok::<(), Box<dyn std::error::Error>>(()));
                }
                if running.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(Err("configured consumer ended".into()));
                }
                std::task::Poll::Pending
            })
            .await?;
            let state = state.lock().map_err(|_| "peer state poisoned")?;
            assert_eq!(state.maximum, 1);
            assert_eq!(state.active, 0);
            assert_eq!(state.published, enabled);
            assert_eq!(
                state
                    .operations
                    .contains(&Operation::ReadCharacterCommandIntentV2),
                enabled
            );
            assert_eq!(
                state
                    .operations
                    .contains(&Operation::ListPendingCharacterCommandsV2),
                enabled
            );
            assert!(
                state
                    .operations
                    .contains(&Operation::ListPendingCharacterCommandsV1)
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        })?;
    Ok(())
}
#[test]
fn character_services_v2_consumer_interleaves_versions_and_never_overlaps_exchanges()
-> Result<(), Box<dyn std::error::Error>> {
    scenario(true)
}
#[test]
fn character_services_v2_consumer_off_keeps_v1_requests_unchanged()
-> Result<(), Box<dyn std::error::Error>> {
    scenario(false)
}

#[test]
fn world_transfer_receipt_publication_is_off_by_default() -> Result<(), Box<dyn std::error::Error>>
{
    struct Peer;
    impl CommandSource for Peer {
        async fn exchange(&mut self, _: Operation, _: &str) -> Result<Vec<u8>, Failure> {
            Err(Failure::RateLimited)
        }
    }

    let mut consumer = Consumer::new(
        Clock::default(),
        Peer,
        FixedDecider,
        "oteryn:character-authority:primary".into(),
        |_| {},
    )
    .with_services(true);
    consumer.services_wire = true;
    let key = PendingEntry {
        command: "TransferCharacterWorld".into(),
        key: Key {
            operation_id: "0192a000-0000-7000-8000-000000000005".into(),
            source_revision: 21,
        },
    };
    run_world_transfer_case(async move {
        assert!(matches!(
            consumer.process(&key).await,
            Step::Settled(Settle::Done)
        ));
    })
}

fn run_world_transfer_case(
    case: impl Future<Output = ()> + Send + 'static,
) -> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(case);
            Ok::<(), std::io::Error>(())
        })?
        .join()
        .map_err(|_| "transfer receipt assertion failed")??;
    Ok(())
}

#[test]
fn character_services_v2_backoff_never_delays_v1_and_grows_independently()
-> Result<(), Box<dyn std::error::Error>> {
    struct ThrottledPeer {
        clock: Clock,
        seen: Arc<Mutex<Vec<(Operation, Duration)>>>,
        done: Arc<Notify>,
    }
    impl CommandSource for ThrottledPeer {
        async fn exchange(&mut self, op: Operation, _: &str) -> Result<Vec<u8>, Failure> {
            self.seen
                .lock()
                .map_err(|_| Failure::Unavailable)?
                .push((op, self.clock.elapsed()));
            tokio::task::yield_now().await;
            if op == Operation::ListPendingCharacterCommandsV2 {
                return Err(Failure::RateLimited);
            }
            if self.clock.elapsed() >= Duration::from_secs(8) {
                self.done.notify_one();
            }
            Ok(br#"{"contract_version":1,"pending":[]}"#.to_vec())
        }
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let clock = Clock::default();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let done = Arc::new(Notify::new());
            let consumer = Consumer::new(
                clock.clone(),
                ThrottledPeer {
                    clock,
                    seen: seen.clone(),
                    done: done.clone(),
                },
                FixedDecider,
                "oteryn:character-authority:primary".into(),
                |_| {},
            )
            .with_services(true);
            let mut running = std::pin::pin!(consumer.run());
            let mut completed = std::pin::pin!(done.notified());
            std::future::poll_fn(|cx| {
                if completed.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(Ok::<(), Box<dyn std::error::Error>>(()));
                }
                if running.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(Err("consumer ended".into()));
                }
                std::task::Poll::Pending
            })
            .await?;
            let seen = seen.lock().map_err(|_| "seen")?;
            let v1: Vec<_> = seen
                .iter()
                .filter(|(op, _)| *op == Operation::ListPendingCharacterCommandsV1)
                .map(|(_, t)| *t)
                .collect();
            let v2: Vec<_> = seen
                .iter()
                .filter(|(op, _)| *op == Operation::ListPendingCharacterCommandsV2)
                .map(|(_, t)| *t)
                .collect();
            assert!(v1.len() >= 8);
            assert!(v1.windows(2).all(|w| w[1] - w[0] <= POLL));
            assert!(v2.len() >= 3);
            assert!(v2[1] - v2[0] >= Duration::from_secs(2));
            assert!(v2[2] - v2[1] >= Duration::from_secs(4));
            Ok::<(), Box<dyn std::error::Error>>(())
        })
}

/// Lists `script` pages of rename commands in order, then stays empty.
struct ScriptedPeer {
    script: std::vec::IntoIter<Result<usize, Failure>>,
    next: usize,
    log: Arc<Mutex<Vec<String>>>,
    done: Arc<Notify>,
}
impl CommandSource for ScriptedPeer {
    async fn exchange(&mut self, op: Operation, _: &str) -> Result<Vec<u8>, Failure> {
        tokio::task::yield_now().await;
        match op {
            Operation::ListPendingCharacterCommandsV1 => {
                Ok(br#"{"contract_version":1,"pending":[]}"#.to_vec())
            }
            Operation::ListPendingCharacterCommandsV2 => {
                let page = match self.script.next() {
                    Some(page) => page,
                    None => {
                        self.done.notify_one();
                        Ok(0)
                    }
                };
                let mut log = self.log.lock().map_err(|_| Failure::Unavailable)?;
                let count = match page {
                    Ok(count) => count,
                    Err(failure) => {
                        log.push("failed".into());
                        return Err(failure);
                    }
                };
                log.push(format!("listed {count}"));
                let pending: Vec<_> = (self.next..self.next + count)
                    .map(|n| {
                        serde_json::json!({
                            "command": "RenameCharacter",
                            "operation_id": format!("0192a000-0000-7000-8000-{n:012x}"),
                            "source_revision": n.to_string(),
                        })
                    })
                    .collect();
                self.next += count;
                serde_json::to_vec(&serde_json::json!({"contract_version": 2, "pending": pending}))
                    .map_err(|_| Failure::InvalidResponse)
            }
            _ => Ok(b"{}".to_vec()),
        }
    }
}
struct LoggingDecider(Arc<Mutex<Vec<String>>>);
impl LoggingDecider {
    fn push(&self, line: &str) {
        if let Ok(mut log) = self.0.lock()
            && log.last().map(String::as_str) != Some(line)
        {
            log.push(line.into());
        }
    }
}
impl Decider for LoggingDecider {
    async fn decide(&mut self, _: &str, _: &str, _: Input<'_>) -> Decision {
        Decision::Transient
    }
    async fn decide_services(&mut self, _: &str, _: &str, _: u64, _: Input<'_>) -> Decision {
        self.push("decided");
        Decision::Transient
    }
    async fn maintain_services(&mut self) {
        self.push("maintained");
    }
}
fn maintenance_log(
    script: Vec<Result<usize, Failure>>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let log = Arc::new(Mutex::new(Vec::new()));
            let done = Arc::new(Notify::new());
            let consumer = Consumer::new(
                Clock::default(),
                ScriptedPeer {
                    script: script.into_iter(),
                    next: 1,
                    log: log.clone(),
                    done: done.clone(),
                },
                LoggingDecider(log.clone()),
                "oteryn:character-authority:primary".into(),
                |_| {},
            )
            .with_services(true);
            tokio::select! {
                biased;
                () = done.notified() => {}
                () = consumer.run() => return Err("consumer ended".into()),
            }
            let log = log.lock().map_err(|_| "log poisoned")?;
            Ok(log.clone())
        })
}

#[test]
fn deletion_finalization_waits_for_the_listed_commands() -> Result<(), Box<dyn std::error::Error>> {
    let log = maintenance_log(vec![Ok(1)])?;
    assert_eq!(log[..3], ["listed 1", "decided", "maintained"]);
    Ok(())
}

#[test]
fn deletion_finalization_waits_again_after_a_failed_listing()
-> Result<(), Box<dyn std::error::Error>> {
    let full = MAX_ENTRIES;
    let mut script = vec![Ok(0), Err(Failure::RateLimited)];
    script.extend((0..SERVICES_CATCH_UP_PAGES).map(|_| Ok(full)));
    let log = maintenance_log(script)?;
    let maintained: Vec<_> = log
        .iter()
        .enumerate()
        .filter(|(_, line)| *line == "maintained")
        .map(|(at, _)| {
            log[..at]
                .iter()
                .filter(|line| line.starts_with("listed"))
                .count()
        })
        .collect();
    // Once after the empty page, then only when the catch-up allowance is used.
    assert_eq!(maintained[..2], [1, 1 + SERVICES_CATCH_UP_PAGES]);
    Ok(())
}

mod paid_world_receipts {
    use super::*;
    use crate::character_services_v2::PublishCharacterCommandReceiptV2;
    use crate::transfer_placement::{
        WORLD_TRANSFER_COMMAND, WorldTransferReceiptEvidence as Evidence,
    };

    const INTENT: &[u8] = include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-b/world-receipt-lookup.json"
    );
    const READ: &[u8] = include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-b/world-receipt-read-request.json"
    );
    const COMMITTED: &[u8] = include_bytes!(
        "../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-b/world-committed.json"
    );
    macro_rules! refused {
        ($name:literal) => {
            include_bytes!(concat!(
                "../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-b/world-rejected-",
                $name,
                ".json"
            ))
            .as_slice()
        };
    }

    #[derive(Default)]
    struct Peer {
        publications: Vec<Vec<u8>>,
        recovery_ack: Option<&'static [u8]>,
    }

    impl CommandSource for Peer {
        async fn exchange(&mut self, operation: Operation, body: &str) -> Result<Vec<u8>, Failure> {
            match operation {
                Operation::ReadCharacterCommandIntentV2 => {
                    assert_eq!(body.as_bytes(), READ);
                    Ok(INTENT.to_vec())
                }
                Operation::PublishCharacterCommandReceiptV2 => {
                    self.publications.push(body.as_bytes().to_vec());
                    Ok(br#"{"contract_version":2,"result":"accepted"}"#.to_vec())
                }
                Operation::PublishWorldTransferRecoveryEvidenceV1 => {
                    self.publications.push(body.as_bytes().to_vec());
                    self.recovery_ack
                        .map(<[u8]>::to_vec)
                        .ok_or(Failure::InvalidResponse)
                }
                _ => Err(Failure::InvalidResponse),
            }
        }
    }

    struct Reconciler(Option<Evidence>, bool);

    impl Decider for Reconciler {
        async fn decide(&mut self, _: &str, _: &str, _: Input<'_>) -> Decision {
            unreachable!("World receipt reconciliation must not call the legacy mutation path")
        }

        async fn decide_services(&mut self, _: &str, _: &str, _: u64, _: Input<'_>) -> Decision {
            unreachable!("World receipt reconciliation must not execute a move")
        }

        async fn reconcile_paid_world_transfer_receipt(
            &mut self,
            key: &Key,
            input: Input<'_>,
            recover: bool,
        ) -> Evidence {
            assert_eq!(key, &entry().key);
            assert_eq!(input, Input::Intent(INTENT));
            assert_eq!(recover, self.1);
            self.0.take().unwrap_or(Evidence::ReadFailed)
        }
    }

    fn entry() -> PendingEntry {
        PendingEntry {
            command: WORLD_TRANSFER_COMMAND.into(),
            key: Key {
                operation_id: "0192a000-0000-7000-8000-000000000005".into(),
                source_revision: 21,
            },
        }
    }

    async fn process(evidence: Evidence, expected: Option<&[u8]>, settle: Settle) {
        let mut consumer = Consumer::new(
            Clock::default(),
            Peer::default(),
            Reconciler(Some(evidence), false),
            "oteryn:character-authority:primary".into(),
            |_| {},
        )
        .with_services(true)
        .with_world_transfer_receipts(true);
        assert!(
            matches!(consumer.process(&entry()).await, Step::Settled(result) if result == settle)
        );
        assert!(consumer.decider.0.is_none());
        assert_eq!(
            consumer.source.publications,
            expected.into_iter().map(<[u8]>::to_vec).collect::<Vec<_>>(),
        );
    }

    #[test]
    fn world_transfer_receipt_reconciliation_publishes_only_original_terminal_bytes()
    -> Result<(), Box<dyn std::error::Error>> {
        let committed = PublishCharacterCommandReceiptV2::decode(COMMITTED)?;
        assert_eq!(
            committed.field("outcome"),
            Some(&serde_json::json!("COMMITTED"))
        );
        let rejected = [
            refused!("account-not-eligible"),
            refused!("character-in-session"),
            refused!("character-not-found"),
            refused!("character-not-transferable"),
            refused!("housing-not-prepared"),
            refused!("intent-expired"),
            refused!("lifecycle-conflict"),
            refused!("owner-mismatch"),
            refused!("stale-precondition"),
            refused!("world-not-accepted"),
        ]
        .into_iter()
        .map(|raw| {
            let receipt = PublishCharacterCommandReceiptV2::decode(raw)?;
            assert_eq!(
                receipt.field("outcome"),
                Some(&serde_json::json!("REJECTED"))
            );
            let code = receipt
                .field("result_code")
                .and_then(serde_json::Value::as_str)
                .ok_or(SourceError::InvalidInput)?;
            Ok::<_, SourceError>((raw, code.to_owned()))
        })
        .collect::<Result<Vec<_>, _>>()?;
        run_world_transfer_case(async move {
            process(
                Evidence::Committed(COMMITTED.to_vec()),
                Some(COMMITTED),
                Settle::Done,
            )
            .await;
            for (receipt, result_code) in rejected {
                process(
                    Evidence::Rejected {
                        receipt: receipt.to_vec(),
                        result_code,
                    },
                    Some(receipt),
                    Settle::Done,
                )
                .await;
            }
        })
    }

    #[test]
    fn world_transfer_receipt_reconciliation_keeps_uncertain_reservations_held()
    -> Result<(), Box<dyn std::error::Error>> {
        run_world_transfer_case(async {
            for evidence in [
                Evidence::NotIssued,
                Evidence::ReadFailed,
                Evidence::IssuedUnknown,
            ] {
                process(evidence, None, Settle::Retry).await;
            }
            process(Evidence::Conflict, None, Settle::Done).await;
        })
    }

    #[test]
    fn world_transfer_receipt_recovery_preserves_original_bytes_and_binds_acknowledgement()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::transfer_placement::WorldTransferRecoveryEvidence;
        const SOURCE: &str = "oteryn:character-authority:primary";
        const EVENT: &str = "0192a000-0000-7000-8000-0000000000a4";
        macro_rules! recovery_fixture {
            ($name:literal) => {
                include_bytes!(concat!(
                    "../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-b/world-recovery-",
                    $name,
                    ".json"
                ))
                .as_slice()
            };
        }
        let cases = [
            (
                COMMITTED,
                recovery_fixture!("committed"),
                recovery_fixture!("committed-ack"),
                recovery_fixture!("rejected-ack"),
            ),
            (
                refused!("intent-expired"),
                recovery_fixture!("rejected"),
                recovery_fixture!("rejected-ack"),
                recovery_fixture!("committed-ack"),
            ),
        ];
        let operation_id = entry().key.operation_id;
        assert!(
            WorldTransferRecoveryEvidence::survived(
                SOURCE,
                &operation_id,
                3,
                EVENT.into(),
                INTENT,
                COMMITTED.to_vec()
            )
            .is_err()
        );
        run_world_transfer_case(async move {
            for (original, expected, ack, conflicting_ack) in cases {
                for (peer_ack, settle, recover) in [
                    (ack, Settle::Done, true),
                    (conflicting_ack, Settle::Retry, true),
                    (ack, Settle::Retry, false),
                ] {
                    let Ok(evidence) = WorldTransferRecoveryEvidence::survived(
                        SOURCE,
                        &operation_id,
                        4,
                        EVENT.into(),
                        INTENT,
                        original.to_vec(),
                    ) else {
                        unreachable!("canonical recovery fixture")
                    };
                    let mut consumer = Consumer::new(
                        Clock::default(),
                        Peer {
                            recovery_ack: Some(peer_ack),
                            ..Peer::default()
                        },
                        Reconciler(Some(Evidence::Recovered(Box::new(evidence))), recover),
                        SOURCE.into(),
                        |_| {},
                    )
                    .with_services(true)
                    .with_world_transfer_receipts(true)
                    .with_world_transfer_recovery(recover);
                    assert!(
                        matches!(consumer.process(&entry()).await, Step::Settled(actual) if actual == settle)
                    );
                    if recover {
                        assert_eq!(consumer.source.publications, [expected]);
                    } else {
                        assert!(consumer.source.publications.is_empty());
                    }
                }
            }

            let lost = recovery_fixture!("lost-expired");
            let mut consumer = Consumer::new(
                Clock::default(),
                Peer::default(),
                Reconciler(
                    Some(Evidence::Rejected {
                        receipt: lost.to_vec(),
                        result_code: "CHAR_CMD_INTENT_EXPIRED".into(),
                    }),
                    true,
                ),
                SOURCE.into(),
                |_| {},
            )
            .with_services(true)
            .with_world_transfer_receipts(true)
            .with_world_transfer_recovery(true);
            assert!(matches!(
                consumer.process(&entry()).await,
                Step::Settled(Settle::Done)
            ));
            assert_eq!(consumer.source.publications, [lost]);
        })
    }
}

#[test]
fn character_services_v2_failed_stop_keeps_receipt_retryable()
-> Result<(), Box<dyn std::error::Error>> {
    struct RefusingPeer;
    impl CommandSource for RefusingPeer {
        async fn exchange(&mut self, op: Operation, body: &str) -> Result<Vec<u8>, Failure> {
            match op {
                Operation::ReadCharacterCommandIntentV2 => Ok(include_bytes!(
                    "../../../../docs/contracts/fixtures/character-services-v2/rename.json"
                )
                .to_vec()),
                Operation::PublishCharacterCommandReceiptV2 => {
                    assert_eq!(body.as_bytes(), UNSUPPORTED_RENAME_RECEIPT);
                    Err(Failure::Conflict)
                }
                _ => Err(Failure::InvalidResponse),
            }
        }
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut consumer = Consumer::new(
                Clock::default(),
                RefusingPeer,
                FixedDecider,
                "oteryn:character-authority:primary".into(),
                |_| {},
            )
            .with_services(true);
            let entry = PendingEntry {
                command: "RenameCharacter".into(),
                key: Key {
                    operation_id: "0192a000-0000-7000-8000-000000000003".into(),
                    source_revision: 19,
                },
            };
            let step = consumer.process(&entry).await;
            assert!(
                matches!(step, Step::Settled(Settle::Retry)),
                "a receipt publication refusal was treated as stopped without a durable stop"
            );
        });
    Ok(())
}
