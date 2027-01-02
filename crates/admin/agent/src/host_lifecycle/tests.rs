use super::*;
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{HostHash, sign};
use serde_json::json;
use std::{cell::Cell, fs, path::Path};

mod delegation;
mod deploy;
pub(crate) mod evidence;
pub(super) mod files;
mod install;
mod provision;
mod reconcile;
mod rejection;
mod transitions;

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Result<Self, WireError> {
        let path = std::env::temp_dir().join(format!("adm-host-{}", Uuid::now_v7()));
        files::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct TestAuthority {
    signer: SigningKey,
    ops: VerifyingKey,
    host_id: HostId,
    node_id: HostId,
    ops_id: HostId,
    release_id: HostId,
}

impl TestAuthority {
    fn new() -> Result<Self, WireError> {
        let signer = SigningKey::from_bytes(&[31; 32]);
        Ok(Self {
            ops: signer.verifying_key(),
            signer,
            host_id: HostId::try_from(String::from("test-host"))?,
            node_id: HostId::try_from(String::from("test-node"))?,
            ops_id: HostId::try_from(String::from("test-ops"))?,
            release_id: HostId::try_from(String::from("test-release"))?,
        })
    }

    fn context(&self) -> HostVerification<'_> {
        HostVerification {
            now: 0,
            last_seq: 0,
            host_id: &self.host_id,
            node_id: &self.node_id,
            environment: HostEnvironment::Test,
            ops_key_id: &self.ops_id,
            ops_key: &self.ops,
            release_key_id: &self.release_id,
            release_key: &self.ops,
            preview_digest: None,
            delegation: None,
            assigned_world_id: None,
        }
    }

    fn start(&self, seq: u64, dry_run: bool) -> Result<Vec<u8>, WireError> {
        self.command("start", seq, dry_run)
    }

    fn command(&self, verb: &str, seq: u64, dry_run: bool) -> Result<Vec<u8>, WireError> {
        let now = unix_now()?;
        let mut value = json!({
            "contract": "oteryn.admin-host-lifecycle.v1",
            "command_id": format!("{verb}-{seq}"),
            "host_id": self.host_id,
            "node_id": self.node_id,
            "action": { "verb": verb, "arguments": {} },
            "delegation": null,
            "environment": "test",
            "seq": seq,
            "not_before": now,
            "expires_at": now + 60,
            "dry_run": dry_run,
            "controls": {
                "requester": "test-admin",
                "reason": "test host launch",
                "step_up_at": null,
                "approvals": [],
                "preview_digest": null,
                "target_confirmation": null
            },
            "signer_key_id": self.ops_id
        });
        value["signature"] = sign(&value, &self.signer)?.into();
        Ok(serde_json::to_vec(&value)?)
    }
}

#[tokio::test]
async fn host_start_reservation_ack_loss_requires_reconciliation_stopped() -> Result<(), WireError>
{
    reservation_ack_loss(false).await
}

#[tokio::test]
async fn host_start_reservation_ack_loss_requires_reconciliation_failed() -> Result<(), WireError> {
    reservation_ack_loss(true).await
}

async fn reservation_ack_loss(initial_failed: bool) -> Result<(), WireError> {
    let authority = TestAuthority::new()?;
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let machine = FakeMachine {
        initial_failed,
        lose_reservation_ack: true,
        ..Default::default()
    };
    let request = authority.start(1, false)?;
    let receipt = result(
        executor
            .execute(&request, authority.context(), &machine)
            .await,
    )?;
    assert!(machine.reservation_committed.get());
    assert_eq!(machine.starts.get(), 0);
    assert_eq!(
        receipt.state,
        HostState::Reconciling,
        "failed unit: {initial_failed}"
    );
    assert_eq!(receipt.error, Some(HostError::PreconditionFailed));

    drop(executor);
    let mut reopened = state(&directory.0, HostEnvironment::Test)?;
    let replay = result(
        reopened
            .execute(&request, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(receipt)?
    );
    assert!(matches!(
        reopened
            .execute(&authority.start(2, false)?, authority.context(), &machine)
            .await,
        Err(Refusal::Host(HostError::PreconditionFailed))
    ));
    assert_eq!(machine.starts.get(), 0);
    Ok(())
}

#[tokio::test]
async fn host_start_expires_during_journal_recovery() -> Result<(), WireError> {
    let authority = TestAuthority::new()?;
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let machine = FakeMachine {
        ready: Some(ready()),
        ..Default::default()
    };
    let mut status = parse_json(&authority.start(1, false)?)?;
    status["action"] = json!({"verb":"status","arguments":{}});
    status["signature"] = sign(&status, &authority.signer)?.into();
    result(
        executor
            .execute(&serde_json::to_vec(&status)?, authority.context(), &machine)
            .await,
    )?;
    let previous = executor
        .journal
        .entries
        .last_mut()
        .ok_or("missing status")?;
    previous.final_receipt = None;
    previous.effect = None;
    executor.journal.persist(&directory.0)?;
    let wire = authority.start(2, false)?;
    let expires_at = serde_json::from_slice::<serde_json::Value>(&wire)?["expires_at"]
        .as_u64()
        .ok_or("missing expiry")?;
    let outcome = executor
        .execute_emitting_at(
            &wire,
            authority.context(),
            &machine,
            |_| {},
            || {
                let entries: serde_json::Value =
                    serde_json::from_slice(&fs::read(directory.0.join("journal.json"))?)?;
                Ok(if entries[0]["final_receipt"].is_null() {
                    expires_at - 1
                } else {
                    expires_at
                })
            },
        )
        .await;
    assert!(
        matches!(outcome, Err(Refusal::Host(HostError::Expired))),
        "{outcome:?}"
    );
    assert_eq!(machine.starts.get(), 0);
    assert_eq!(executor.journal.entries.len(), 1);
    assert!(executor.journal.entries[0].final_receipt.is_some());
    Ok(())
}

#[derive(Default)]
struct FakeMachine {
    reads: Cell<u32>,
    starts: Cell<u32>,
    fail_read: bool,
    fail_launch: bool,
    initial_failed: bool,
    lose_reservation_ack: bool,
    reservation_committed: Cell<bool>,
    activation_pending: bool,
    authorization_missing: bool,
    switch_invocation: bool,
    ready: Option<serde_json::Value>,
}

impl Machine for FakeMachine {
    async fn unit(&self, _: Instant) -> Result<UnitState, ()> {
        self.reads.set(self.reads.get() + 1);
        if self.fail_read {
            return Err(());
        }
        if self.starts.get() == 0 {
            return Ok(if self.initial_failed {
                UnitState::Failed
            } else {
                UnitState::Stopped
            });
        }
        if self.activation_pending && self.reads.get() == 3 {
            return Ok(UnitState::Unknown);
        }
        let invocation = if self.switch_invocation && self.reads.get() > 3 {
            "new-invocation"
        } else {
            "started-invocation"
        };
        Ok(UnitState::Running(invocation.into()))
    }

    async fn launch(&self, _: Instant) -> Result<Launch, ()> {
        if self.fail_launch {
            return Err(());
        }
        if self.starts.get() == 0 {
            return if self.authorization_missing {
                Ok(Launch::Unavailable)
            } else {
                Ok(Launch::Available)
            };
        }
        match &self.ready {
            Some(ready) => serde_json::from_value(ready.clone())
                .map(Launch::Ready)
                .map_err(|_| ()),
            None => Ok(Launch::Registered),
        }
    }

    async fn active_sessions(&self, _: Instant) -> Result<u64, ()> {
        Ok(37)
    }

    async fn start(&self, _: Uuid, deadline: Instant) -> Result<UnitCall, ReservationError> {
        if self.lose_reservation_ack {
            readiness::commit_reservation(deadline, async {
                self.reservation_committed.set(true);
                Err(sqlx::Error::Io(std::io::ErrorKind::ConnectionReset.into()))
            })
            .await?;
        }
        self.starts.set(self.starts.get() + 1);
        Ok(UnitCall::Acknowledged)
    }
}

fn state(path: &Path, installed: HostEnvironment) -> Result<ExecutorState, WireError> {
    Ok(ExecutorState {
        installed,
        journal: Journal::open(path)?,
        path: path.to_path_buf(),
        signer: ReceiptSigner {
            key_id: HostId::try_from(String::from("test-receipt"))?,
            key: SigningKey::from_bytes(&[17; 32]),
        },
        world_id: HostId::try_from(Uuid::now_v7().to_string())?,
    })
}

fn ready() -> serde_json::Value {
    json!({
        "node_id": Uuid::now_v7(),
        "registration_revision": "2",
        "ownership_generation": "3",
        "publication_revision": "4"
    })
}

fn result(result: Result<HostReceipt, Refusal>) -> Result<HostReceipt, WireError> {
    result.map_err(|error| format!("{error:?}").into())
}

#[tokio::test]
async fn production_command_refuses_before_lookup_or_journal_admission() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Production)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    assert!(matches!(
        executor
            .execute(&authority.start(1, false)?, authority.context(), &machine)
            .await,
        Err(Refusal::Policy(ErrorCode::AdmForbidden))
    ));
    assert!(executor.journal.entries.is_empty());
    assert_eq!(machine.reads.get(), 0);
    assert_eq!(machine.starts.get(), 0);
    Ok(())
}

#[tokio::test]
async fn dry_run_retains_preview_and_start_commits_only_after_readiness() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine {
        ready: Some(ready()),
        ..Default::default()
    };
    let preview = result(
        executor
            .execute(&authority.start(1, true)?, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(preview.status, HostReceiptStatus::Succeeded);
    let impact = preview.impact.ok_or("missing impact")?;
    assert_eq!(serde_json::to_value(impact.active_sessions)?, json!(37));
    assert_eq!(machine.starts.get(), 0);
    assert!(matches!(
        executor.journal.entries[0].effect,
        Some(Effect::Observed { .. })
    ));
    let command = authority.start(2, false)?;
    let receipt = result(
        executor
            .execute(&command, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
    assert_eq!(receipt.state, HostState::Running);
    assert!(matches!(
        executor.journal.entries[1].effect,
        Some(Effect::Committed(_))
    ));
    let stage = executor.journal.entries[1]
        .in_progress
        .as_ref()
        .ok_or("missing stage receipt")?;
    assert_eq!(stage.status, HostReceiptStatus::InProgress);
    let value = serde_json::to_value(&receipt)?;
    verify_signature(
        &value,
        value["signature"].as_str().ok_or("missing signature")?,
        &executor.signer.key.verifying_key(),
    )?;

    drop(executor);
    let mut reopened = state(&directory.0, HostEnvironment::Test)?;
    let replay = result(
        reopened
            .execute(&command, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(serde_json::to_value(replay)?, value);
    assert_eq!(machine.starts.get(), 1);
    Ok(())
}

#[tokio::test]
async fn replacement_invocation_leaves_last_safe_point_and_blocks_another_start()
-> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine {
        ready: Some(ready()),
        switch_invocation: true,
        ..Default::default()
    };
    let receipt = result(
        executor
            .execute(&authority.start(1, false)?, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(receipt.status, HostReceiptStatus::Failed);
    assert_eq!(receipt.state, HostState::Reconciling);
    assert_eq!(
        receipt.safe_point,
        oteryn_admin_contracts::HostSafePoint::BeforeEffect
    );
    assert!(matches!(
        executor.journal.entries[0].effect,
        Some(Effect::IssuedUnknown)
    ));
    assert!(matches!(
        executor
            .execute(&authority.start(2, false)?, authority.context(), &machine)
            .await,
        Err(Refusal::Host(HostError::PreconditionFailed))
    ));
    assert_eq!(machine.starts.get(), 1);
    let mut status = parse_json(&authority.start(2, false)?)?;
    status["command_id"] = json!("status-2");
    status["action"] = json!({"verb":"status","arguments":{}});
    status["signature"] = sign(&status, &authority.signer)?.into();
    let status = result(
        executor
            .execute(&serde_json::to_vec(&status)?, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(status.state, HostState::Reconciling);
    Ok(())
}

#[tokio::test]
async fn read_failure_and_recovered_issuance_stay_distinct() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine {
        fail_read: true,
        ..Default::default()
    };
    let wire = authority.start(1, false)?;
    let receipt = result(executor.execute(&wire, authority.context(), &machine).await)?;
    assert_eq!(receipt.error, Some(HostError::TargetUnavailable));
    assert!(matches!(
        executor.journal.entries[0].effect,
        Some(Effect::ReadFailed)
    ));

    let command: HostEnvelope = serde_json::from_slice(&authority.start(2, false)?)?;
    let digest: HostHash = journal::hash(&signed_bytes(&command)?)?;
    let audit_id = HostId::try_from(String::from("test-recovery"))?;
    let now = unix_now()?;
    let accepted = executor.signer.receipt(
        &command,
        &digest,
        (HostReceiptStatus::Accepted, HostState::Unknown, None),
        HostSafePoint::BeforeEffect,
        &audit_id,
        None,
        now,
    )?;
    let in_progress = executor.signer.receipt(
        &command,
        &digest,
        (HostReceiptStatus::InProgress, HostState::Stopped, None),
        HostSafePoint::BeforeEffect,
        &audit_id,
        None,
        now,
    )?;
    executor.journal.entries.push(Entry {
        command,
        accepted,
        admitted_at: now,
        final_receipt: None,
        in_progress: Some(in_progress),
        boundaries: Vec::new(),
        planned: None,
        effect: None,
    });
    executor.journal.persist(&directory.0)?;
    drop(executor);

    let mut reopened = state(&directory.0, HostEnvironment::Test)?;
    reopened.recover().map_err(|error| format!("{error:?}"))?;
    assert!(matches!(
        reopened.journal.entries[1].effect,
        Some(Effect::IssuedUnknown)
    ));
    assert_eq!(machine.starts.get(), 0);
    Ok(())
}

#[tokio::test]
async fn start_without_unused_launch_authority_is_not_issued() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine {
        authorization_missing: true,
        ..Default::default()
    };
    let receipt = result(
        executor
            .execute(&authority.start(1, false)?, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(receipt.error, Some(HostError::PreconditionFailed));
    assert!(matches!(
        executor.journal.entries[0].effect,
        Some(Effect::NotIssued(HostError::PreconditionFailed))
    ));
    assert!(executor.journal.entries[0].in_progress.is_none());
    assert_eq!(machine.starts.get(), 0);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn systemd_completion_without_readiness_remains_uncertain() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    let receipt = result(
        executor
            .execute(&authority.start(1, false)?, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(receipt.status, HostReceiptStatus::Failed);
    assert_eq!(receipt.state, HostState::Reconciling);
    assert!(matches!(
        executor.journal.entries[0].effect,
        Some(Effect::IssuedUnknown)
    ));
    assert_eq!(machine.starts.get(), 1);
    Ok(())
}

#[tokio::test]
async fn journal_reopen_rejects_a_gap_before_a_retained_command() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    result(
        executor
            .execute(&authority.start(1, true)?, authority.context(), &machine)
            .await,
    )?;
    result(
        executor
            .execute(&authority.start(2, true)?, authority.context(), &machine)
            .await,
    )?;
    drop(executor);
    let path = directory.0.join("journal.json");
    let mut entries: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path)?)?;
    entries.remove(0);
    files::write(path, serde_json::to_vec(&entries)?)?;
    assert!(state(&directory.0, HostEnvironment::Test).is_err());
    Ok(())
}

#[tokio::test]
async fn relay_checks_supervisor_signature_original_command_and_preview_binding()
-> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    let wire = authority.start(1, true)?;
    let command = serde_json::from_slice(&wire)?;
    let reply = result(executor.execute(&wire, authority.context(), &machine).await)?;
    let reply = serde_json::to_vec(&reply)?;
    let receipt_id = &executor.signer.key_id;
    let pinned = executor.signer.key.verifying_key();

    let verified = super::socket::verify_receipt(&reply, &command, receipt_id, &pinned)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(verified.status, HostReceiptStatus::Succeeded);
    let other = serde_json::from_slice(&authority.start(2, true)?)?;
    assert!(matches!(
        super::socket::verify_receipt(&reply, &other, receipt_id, &pinned),
        Err(HostError::WrongTarget)
    ));

    let mut changed = parse_json(&reply)?;
    changed["impact"]["active_sessions"] = json!(99);
    changed["signature"] = sign(&changed, &executor.signer.key)?.into();
    assert!(matches!(
        super::socket::verify_receipt(
            &serde_json::to_vec(&changed)?,
            &command,
            receipt_id,
            &pinned
        ),
        Err(HostError::PreviewStale)
    ));
    let foreign = SigningKey::from_bytes(&[9; 32]).verifying_key();
    assert!(matches!(
        super::socket::verify_receipt(&reply, &command, receipt_id, &foreign),
        Err(HostError::BadSignature)
    ));
    Ok(())
}

#[tokio::test]
async fn failed_unit_starts_with_fresh_launch_authority() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine {
        initial_failed: true,
        activation_pending: true,
        ready: Some(ready()),
        ..Default::default()
    };
    let wire = authority.start(1, false)?;
    let receipt = result(executor.execute(&wire, authority.context(), &machine).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
    assert_eq!(receipt.state, HostState::Running);
    assert_eq!(machine.starts.get(), 1);
    Ok(())
}

#[tokio::test]
async fn status_observes_quiescent_units_during_database_outage() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    for (seq, initial_failed) in [(1, false), (2, true)] {
        let machine = FakeMachine {
            initial_failed,
            fail_launch: true,
            ..Default::default()
        };
        let wire = authority.command("status", seq, false)?;
        let receipt = result(executor.execute(&wire, authority.context(), &machine).await)?;
        assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
        assert_eq!(receipt.state, HostState::Stopped);
        assert_eq!(machine.starts.get(), 0);
    }
    Ok(())
}

#[tokio::test]
async fn journal_replays_exact_receipts_during_database_outage() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let online = FakeMachine {
        ready: Some(ready()),
        ..Default::default()
    };
    let mut recorded = Vec::new();
    for (seq, verb, dry_run) in [
        (1, "start", false),
        (2, "status", false),
        (3, "start", true),
        (4, "status", true),
    ] {
        let wire = authority.command(verb, seq, dry_run)?;
        let mut emitted = Vec::new();
        let receipt = result(
            executor
                .execute_emitting(&wire, authority.context(), &online, |receipt| {
                    emitted.push(receipt.clone());
                })
                .await,
        )?;
        assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
        assert_eq!(receipt.state, HostState::Running);
        assert_eq!(receipt.impact.is_some(), dry_run);
        recorded.push((
            wire,
            serde_json::to_vec(&receipt)?,
            serde_json::to_vec(&emitted)?,
        ));
    }
    assert_eq!(online.starts.get(), 1);

    drop(executor);
    let mut reopened = state(&directory.0, HostEnvironment::Test)?;
    let offline = FakeMachine {
        fail_read: true,
        fail_launch: true,
        ..Default::default()
    };
    for (wire, original, original_emitted) in recorded {
        let mut emitted = Vec::new();
        let replay = result(
            reopened
                .execute_emitting(&wire, authority.context(), &offline, |receipt| {
                    emitted.push(receipt.clone());
                })
                .await,
        )?;
        assert_eq!(serde_json::to_vec(&replay)?, original);
        assert_eq!(serde_json::to_vec(&emitted)?, original_emitted);
    }
    assert_eq!(offline.reads.get(), 0);
    assert_eq!(offline.starts.get(), 0);
    Ok(())
}

#[test]
fn socket_activation_allows_requests_during_database_outage() {
    let unit =
        include_str!("../../../../../deploy/admin-host-lifecycle/oteryn-host-supervisor@.service");
    assert!(
        !unit
            .lines()
            .any(|line| line.trim_start().starts_with("ExecStartPre=")
                && line.contains("oteryn-check-postgres-socket")),
        "the PostgreSQL probe blocks quiescent status and journal replay before the request handler"
    );
    // Two release checks, a stop, a start and the reads between them.
    let longest = RELEASE_BUDGET * 2 + STOP_BUDGET + START_BUDGET;
    let limit = unit
        .lines()
        .find_map(|line| line.strip_prefix("RuntimeMaxSec=")?.parse().ok())
        .map(Duration::from_secs);
    assert!(limit.is_some_and(|limit| longest < limit && limit < socket::COMMAND_TIMEOUT));
}

#[tokio::test]
async fn supervisor_streams_durable_receipts_and_replays_them() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine {
        ready: Some(ready()),
        ..Default::default()
    };
    let wire = authority.start(1, false)?;
    let mut original = serde_json::Value::Null;
    for retry in [false, true] {
        let (server, mut relay) = tokio::net::UnixStream::pair()?;
        let execution = socket::publish_receipts(server, async |sender| {
            executor
                .execute_emitting(&wire, authority.context(), &machine, |receipt| {
                    let recorded: Vec<Entry> = serde_json::from_slice(
                        &fs::read(directory.0.join("journal.json")).unwrap_or_default(),
                    )
                    .unwrap_or_default();
                    assert!(recorded.iter().any(|entry| {
                        entry.accepted.signature == receipt.signature
                            || entry
                                .in_progress
                                .as_ref()
                                .is_some_and(|value| value.signature == receipt.signature)
                            || entry
                                .final_receipt
                                .as_ref()
                                .is_some_and(|value| value.signature == receipt.signature)
                    }));
                    assert!(sender.try_send(receipt.clone()).is_ok());
                })
                .await
                .map(|_| ())
        });
        let read = async {
            let mut frames = Vec::new();
            for _ in 0..3 {
                let frame = socket::read_frame(&mut relay)
                    .await
                    .map_err(|error| format!("{error:?}"))?;
                frames.push(serde_json::from_slice::<HostReceipt>(&frame)?);
            }
            Ok::<_, WireError>(frames)
        };
        let (outcome, frames) = tokio::join!(execution, read);
        outcome.map_err(|error| format!("{error:?}"))?;
        let frames = frames?;
        assert_eq!(
            frames
                .iter()
                .map(|receipt| receipt.status)
                .collect::<Vec<_>>(),
            [
                HostReceiptStatus::Accepted,
                HostReceiptStatus::InProgress,
                HostReceiptStatus::Succeeded,
            ]
        );
        let frames = serde_json::to_value(frames)?;
        if retry {
            assert_eq!(frames, original);
        } else {
            original = frames;
        }
    }
    assert_eq!(machine.starts.get(), 1);
    Ok(())
}

#[tokio::test]
async fn supervisor_disconnect_does_not_cancel_durably_accepted_start() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine {
        ready: Some(ready()),
        ..Default::default()
    };
    let wire = authority.start(1, false)?;
    let (server, relay) = tokio::net::UnixStream::pair()?;
    drop(relay);
    let outcome = socket::publish_receipts(server, async |sender| {
        executor
            .execute_emitting(&wire, authority.context(), &machine, |receipt| {
                let _ = sender.try_send(receipt.clone());
            })
            .await
            .map(|_| ())
    })
    .await;
    assert!(matches!(outcome, Err(socket::SocketError::WriteFailed)));
    assert_eq!(machine.starts.get(), 1);
    let receipt = result(executor.execute(&wire, authority.context(), &machine).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
    assert_eq!(machine.starts.get(), 1);
    Ok(())
}

pub(crate) enum StartEvent {
    AfterAvailability,
    Enqueue,
    AfterEnqueue,
}

/// Drive the signed start through the local PostgreSQL implementation with a
/// substitute for the systemd unit reads and enqueue acknowledgment.
pub(crate) async fn postgres_start(
    target: RuntimeTarget,
    read_pool: PgPool,
    failed: bool,
    ambiguous: bool,
    lose_reservation_ack: bool,
    event: impl AsyncFn(StartEvent) -> Result<(), WireError>,
) -> Result<HostReceipt, WireError> {
    struct TestMachine<F> {
        local: LocalMachine,
        event: F,
        reads: Cell<u32>,
        quiescent: UnitState,
        ambiguous: bool,
        lose_reservation_ack: bool,
        error: Cell<Option<WireError>>,
    }

    impl<F: AsyncFn(StartEvent) -> Result<(), WireError>> TestMachine<F> {
        async fn record(&self, event: StartEvent) {
            if let Err(error) = (self.event)(event).await {
                self.error.set(Some(error));
            }
        }
    }

    impl<F: AsyncFn(StartEvent) -> Result<(), WireError>> Machine for TestMachine<F> {
        async fn unit(&self, _: Instant) -> Result<UnitState, ()> {
            let reads = self.reads.get() + 1;
            self.reads.set(reads);
            match reads {
                1 => Ok(self.quiescent.clone()),
                2 => {
                    self.record(StartEvent::AfterAvailability).await;
                    Ok(self.quiescent.clone())
                }
                _ => {
                    self.record(StartEvent::AfterEnqueue).await;
                    Err(())
                }
            }
        }

        async fn launch(&self, deadline: Instant) -> Result<Launch, ()> {
            self.local.launch(deadline).await
        }

        async fn active_sessions(&self, deadline: Instant) -> Result<u64, ()> {
            self.local.active_sessions(deadline).await
        }

        async fn start(
            &self,
            attempt: Uuid,
            deadline: Instant,
        ) -> Result<UnitCall, ReservationError> {
            self.local
                .start_with(
                    attempt,
                    deadline,
                    async |tx| {
                        tx.commit().await?;
                        if self.lose_reservation_ack {
                            return Err(sqlx::Error::Io(
                                std::io::ErrorKind::ConnectionReset.into(),
                            ));
                        }
                        Ok(())
                    },
                    async |_| {
                        self.record(StartEvent::Enqueue).await;
                        if self.ambiguous {
                            UnitCall::IssuedUnknown
                        } else {
                            UnitCall::Acknowledged
                        }
                    },
                )
                .await
        }
    }

    let machine = TestMachine {
        local: LocalMachine {
            target,
            read_pool,
            use_sudo: false,
            store: None,
        },
        event,
        reads: Cell::new(0),
        quiescent: if failed {
            UnitState::Failed
        } else {
            UnitState::Stopped
        },
        ambiguous,
        lose_reservation_ack,
        error: Cell::new(None),
    };
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let receipt = executor
        .execute(&authority.start(1, false)?, authority.context(), &machine)
        .await;
    if let Some(error) = machine.error.take() {
        return Err(error);
    }
    result(receipt)
}

#[tokio::test]
async fn direct_start_and_status_reject_a_fresh_id_at_a_stale_sequence() -> Result<(), WireError> {
    let directory = TestDirectory::new()?;
    let mut executor = state(&directory.0, HostEnvironment::Test)?;
    let authority = TestAuthority::new()?;
    let machine = FakeMachine::default();
    let status = authority.command("status", 1, false)?;
    let receipt = result(
        executor
            .execute(&status, authority.context(), &machine)
            .await,
    )?;
    assert_eq!(receipt.status, HostReceiptStatus::Succeeded);

    let reads = machine.reads.get();
    for verb in ["start", "status"] {
        let mut stale = parse_json(&authority.command(verb, 1, false)?)?;
        stale["command_id"] = json!(format!("fresh-{verb}"));
        stale["signature"] = json!(sign(&stale, &authority.signer)?);
        assert!(matches!(
            executor
                .execute(&serde_json::to_vec(&stale)?, authority.context(), &machine)
                .await,
            Err(Refusal::Host(HostError::Replay))
        ));
    }
    assert_eq!(executor.journal.entries.len(), 1);
    assert_eq!(machine.reads.get(), reads);
    assert_eq!(machine.starts.get(), 0);
    Ok(())
}
