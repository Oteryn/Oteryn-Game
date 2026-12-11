//! ADM-03 direct start and status execution. The ADM-01 channel has no host
//! operation registration. An authenticated local supervisor owns the caller.

mod journal;
mod machine;
mod policy;
pub mod process_effect;
mod readiness;
pub mod receipts;
pub mod socket;
pub mod stage_receipts;
pub mod staged;
pub mod supervisor;
mod systemd;

use ed25519_dalek::SigningKey;
use journal::{Entry, Journal, ReceiptSigner};
use machine::{LocalMachine, Machine};
use oteryn_admin_contracts::{
    ErrorCode, HOST_MAX_FRAME, HostAction, HostEnvelope, HostEnvironment, HostError, HostId,
    HostImpact, HostReceipt, HostReceiptStatus, HostState, HostVerification, WireError, parse_json,
    signed_bytes, verify_host_command, verify_signature,
};
pub use readiness::RuntimeTarget;
use readiness::{Launch, Readiness, ReservationError};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use systemd::{UnitCall, UnitState};
use tokio::time::{Instant, sleep};
use uuid::Uuid;

const READ_BUDGET: Duration = Duration::from_secs(5);
const START_BUDGET: Duration = Duration::from_secs(60);
const READINESS_INTERVAL: Duration = Duration::from_millis(250);

/// Errors at the local agent boundary. ADM-03 v1 receipts have a closed and
/// separate HostError enum.
#[derive(Debug)]
pub enum Refusal {
    Policy(ErrorCode),
    Host(HostError),
    Local(WireError),
}

impl From<WireError> for Refusal {
    fn from(error: WireError) -> Self {
        Self::Local(error)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RunningEvidence {
    invocation_id: String,
    readiness: Readiness,
}

#[derive(Debug, Deserialize, Serialize)]
enum Effect {
    NotIssued(HostError),
    ReadFailed,
    IssuedUnknown,
    Observed {
        state: HostState,
        running: Option<RunningEvidence>,
    },
    Committed(RunningEvidence),
}

impl Effect {
    fn receipt(&self) -> (HostReceiptStatus, HostState, Option<HostError>) {
        let failed = HostReceiptStatus::Failed;
        match self {
            Self::NotIssued(error) => (failed, HostState::Unknown, Some(*error)),
            Self::ReadFailed => (
                failed,
                HostState::Unknown,
                Some(HostError::TargetUnavailable),
            ),
            Self::IssuedUnknown => (
                failed,
                HostState::Reconciling,
                Some(HostError::PreconditionFailed),
            ),
            Self::Observed { state, .. } => (HostReceiptStatus::Succeeded, *state, None),
            Self::Committed(_) => (HostReceiptStatus::Succeeded, HostState::Running, None),
        }
    }
}

/// A distinct host journal and signing key must be allocated for each
/// installed native unit. The state directory must be provisioned as private,
/// durable storage owned by the dedicated lifecycle service account.
pub struct HostExecutor {
    state: ExecutorState,
    machine: LocalMachine,
}

struct ExecutorState {
    installed: HostEnvironment,
    journal: Journal,
    path: PathBuf,
    signer: ReceiptSigner,
    world_id: HostId,
}

impl HostExecutor {
    pub fn open(
        installed: HostEnvironment,
        path: PathBuf,
        receipt_key_id: HostId,
        receipt_key: SigningKey,
        target: RuntimeTarget,
        read_pool: PgPool,
    ) -> Result<Self, WireError> {
        target.validate()?;
        let journal = Journal::open(&path)?;
        Self::from_journal(
            installed,
            path,
            receipt_key_id,
            receipt_key,
            target,
            read_pool,
            journal,
        )
    }

    fn from_journal(
        installed: HostEnvironment,
        path: PathBuf,
        receipt_key_id: HostId,
        receipt_key: SigningKey,
        target: RuntimeTarget,
        read_pool: PgPool,
        journal: Journal,
    ) -> Result<Self, WireError> {
        let mut executor = Self {
            state: ExecutorState {
                installed,
                journal,
                path,
                signer: ReceiptSigner {
                    key_id: receipt_key_id,
                    key: receipt_key,
                },
                world_id: target.world_id()?,
            },
            machine: LocalMachine {
                target,
                read_pool,
                use_sudo: true,
            },
        };
        // The installed caller checks signer validity and revocation freshness
        // after this constructor returns, with the journal locked.
        executor.state.recover()?;
        Ok(executor)
    }

    /// The supervisor supplies locally resolved inventory and the current,
    /// unrevoked ops pin. The executor owns its durable sequence. This slice
    /// accepts only direct commands and never relies on caller-supplied work
    /// state for retry or recovery.
    pub async fn execute(
        &mut self,
        wire: &[u8],
        context: HostVerification<'_>,
    ) -> Result<HostReceipt, Refusal> {
        self.state.execute(wire, context, &self.machine).await
    }

    async fn execute_emitting(
        &mut self,
        wire: &[u8],
        context: HostVerification<'_>,
        emit: impl FnMut(&HostReceipt),
    ) -> Result<HostReceipt, Refusal> {
        self.state
            .execute_emitting(wire, context, &self.machine, emit)
            .await
    }
}

impl ExecutorState {
    async fn execute(
        &mut self,
        wire: &[u8],
        context: HostVerification<'_>,
        machine: &impl Machine,
    ) -> Result<HostReceipt, Refusal> {
        self.execute_emitting(wire, context, machine, |_| {}).await
    }

    async fn execute_emitting(
        &mut self,
        wire: &[u8],
        context: HostVerification<'_>,
        machine: &impl Machine,
        emit: impl FnMut(&HostReceipt),
    ) -> Result<HostReceipt, Refusal> {
        self.execute_emitting_at(wire, context, machine, emit, unix_now)
            .await
    }

    async fn execute_emitting_at(
        &mut self,
        wire: &[u8],
        mut context: HostVerification<'_>,
        machine: &impl Machine,
        mut emit: impl FnMut(&HostReceipt),
        now: impl Fn() -> Result<u64, WireError>,
    ) -> Result<HostReceipt, Refusal> {
        if wire.is_empty() || wire.len() > HOST_MAX_FRAME {
            return Err(Refusal::Host(HostError::InvalidFrame));
        }
        let value = parse_json(wire).map_err(|_| Refusal::Host(HostError::InvalidFrame))?;
        let command: HostEnvelope = serde_json::from_value(value.clone())
            .map_err(|_| Refusal::Host(HostError::InvalidParams))?;
        policy::check(self.installed, command.environment, &command.action)
            .map_err(Refusal::Policy)?;
        if serde_json::to_value(&command).map_err(WireError::from)? != value {
            return Err(Refusal::Host(HostError::InvalidParams));
        }
        if command.host_id != *context.host_id
            || command.node_id != *context.node_id
            || context.environment != self.installed
        {
            return Err(Refusal::Host(HostError::WrongTarget));
        }
        if command.signer_key_id != *context.ops_key_id {
            return Err(Refusal::Host(HostError::SignerUntrusted));
        }
        let signature = value["signature"]
            .as_str()
            .ok_or(Refusal::Host(HostError::InvalidParams))?;
        verify_signature(&value, signature, context.ops_key)
            .map_err(|_| Refusal::Host(HostError::BadSignature))?;

        if command.delegation.is_some() || context.delegation.is_some() {
            return Err(Refusal::Host(HostError::DelegationMissing));
        }
        if !matches!(
            &command.action,
            HostAction::Start(_) | HostAction::Status(_)
        ) {
            return Err(Refusal::Host(HostError::PreconditionFailed));
        }
        if let Some(first) = self.journal.entries.first()
            && (first.command.host_id != command.host_id
                || first.command.node_id != command.node_id)
        {
            return Err(Refusal::Host(HostError::WrongTarget));
        }
        let digest = journal::hash(&signed_bytes(&value)?)?;
        let received_at = now()?;
        if self
            .journal
            .entries
            .last()
            .is_some_and(|last| last.admitted_at > received_at)
        {
            return Err(Refusal::Host(HostError::Internal));
        }
        self.journal.ensure_healthy().map_err(Refusal::Host)?;
        self.recover()?;
        if let Some(previous) = self
            .journal
            .entries
            .iter()
            .find(|entry| entry.command.command_id == command.command_id)
        {
            if previous.accepted.request_digest != digest {
                return Err(Refusal::Host(HostError::IdempotencyConflict));
            }
            let receipt = previous
                .final_receipt
                .as_ref()
                .ok_or(Refusal::Host(HostError::Internal))?;
            emit(&previous.accepted);
            if let Some(progress) = &previous.in_progress {
                emit(progress);
            }
            emit(receipt);
            return Ok(receipt.clone());
        }

        let now = now()?;
        if now < received_at {
            return Err(Refusal::Host(HostError::Internal));
        }
        context.last_seq = self.journal.entries.len() as u64;
        context.now = now;
        verify_host_command(&command, &context).map_err(Refusal::Host)?;
        self.journal.capacity().map_err(Refusal::Host)?;
        if is_start(&command) && self.reconciliation_required() {
            return Err(Refusal::Host(HostError::PreconditionFailed));
        }

        // The journaled audit ID also identifies this command's launch reservation.
        let attempt = Uuid::now_v7();
        let audit_id = HostId::try_from(attempt.to_string()).map_err(WireError::from)?;
        let accepted = self.signer.receipt(
            &command,
            &digest,
            (HostReceiptStatus::Accepted, HostState::Unknown, None),
            &audit_id,
            None,
            now,
        )?;
        self.journal.entries.push(Entry {
            command,
            accepted: accepted.clone(),
            admitted_at: now,
            final_receipt: None,
            in_progress: None,
            effect: None,
        });
        self.journal.persist(&self.path)?;
        emit(&accepted);

        let deadline = Instant::now() + READ_BUDGET;
        let (effect, impact) = self.run(machine, attempt, deadline, &mut emit).await?;
        let receipt = self.finish(effect, impact)?;
        emit(&receipt);
        Ok(receipt)
    }

    async fn run(
        &mut self,
        machine: &impl Machine,
        attempt: Uuid,
        deadline: Instant,
        emit: &mut impl FnMut(&HostReceipt),
    ) -> Result<(Effect, Option<HostImpact>), Refusal> {
        let Ok(unit) = machine.unit(deadline).await else {
            return Ok((Effect::ReadFailed, None));
        };
        let entry = self
            .journal
            .entries
            .last()
            .ok_or(Refusal::Host(HostError::Internal))?;
        if matches!(&entry.command.action, HostAction::Status(_))
            && !entry.command.dry_run
            && unit.is_quiescent()
        {
            if machine.unit(deadline).await != Ok(unit.clone()) {
                return Ok((Effect::ReadFailed, None));
            }
            return Ok((
                observed(unit, Launch::Unavailable, self.reconciliation_required()),
                None,
            ));
        }
        let Ok(launch) = machine.launch(deadline).await else {
            return Ok((Effect::ReadFailed, None));
        };
        // Do not associate a read from one service invocation with a later one.
        if machine.unit(deadline).await != Ok(unit.clone()) {
            return Ok((Effect::ReadFailed, None));
        }
        if entry.command.dry_run {
            let Ok(active_sessions) = machine.active_sessions(deadline).await else {
                return Ok((Effect::ReadFailed, None));
            };
            let effect = observed(unit, launch, self.reconciliation_required());
            let revision = journal::hash(&oteryn_admin_contracts::canonical(&effect)?)?;
            let preview = journal::impact(
                &entry.command,
                revision,
                self.world_id.clone(),
                active_sessions,
                unix_now()?,
            )?;
            return Ok((effect, Some(preview)));
        }
        if !is_start(&entry.command)
            || matches!((&unit, &launch), (UnitState::Running(_), Launch::Ready(_)))
        {
            return Ok((observed(unit, launch, self.reconciliation_required()), None));
        }
        if !unit.is_quiescent() || !matches!(launch, Launch::Available) {
            return Ok((Effect::NotIssued(HostError::PreconditionFailed), None));
        }

        // Persist the uncertainty boundary before committing the launch reservation.
        // A crash from here blocks a fresh start until the owner reconciles.
        let in_progress = self.signer.receipt(
            &entry.command,
            &entry.accepted.request_digest,
            (HostReceiptStatus::InProgress, HostState::Stopped, None),
            &entry.accepted.audit_id,
            None,
            unix_now()?,
        )?;
        self.journal
            .entries
            .last_mut()
            .ok_or(Refusal::Host(HostError::Internal))?
            .in_progress = Some(in_progress.clone());
        self.journal.persist(&self.path)?;
        emit(&in_progress);
        let deadline = Instant::now() + START_BUDGET;
        let effect = match machine.start(attempt, deadline).await {
            Err(ReservationError::NotIssued(error)) => Effect::NotIssued(error),
            Ok(UnitCall::NotIssued) => Effect::NotIssued(HostError::TargetUnavailable),
            Err(ReservationError::CommitUnknown) | Ok(UnitCall::IssuedUnknown) => {
                Effect::IssuedUnknown
            }
            Ok(UnitCall::Acknowledged) => wait_for_readiness(machine, deadline).await,
        };
        Ok((effect, None))
    }

    fn reconciliation_required(&self) -> bool {
        self.journal
            .entries
            .iter()
            .any(|entry| matches!(entry.effect, Some(Effect::IssuedUnknown)))
    }

    fn recover(&mut self) -> Result<(), WireError> {
        if let Some(last) = self.journal.entries.last()
            && last.final_receipt.is_none()
        {
            let effect = if last.in_progress.is_some() {
                Effect::IssuedUnknown
            } else {
                Effect::NotIssued(HostError::Internal)
            };
            self.finish(effect, None)?;
        }
        Ok(())
    }

    fn finish(
        &mut self,
        effect: Effect,
        impact: Option<HostImpact>,
    ) -> Result<HostReceipt, WireError> {
        let entry = self
            .journal
            .entries
            .last_mut()
            .ok_or("host lifecycle journal has no admitted command")?;
        let receipt = self.signer.receipt(
            &entry.command,
            &entry.accepted.request_digest,
            effect.receipt(),
            &entry.accepted.audit_id,
            impact,
            unix_now()?,
        )?;
        entry.effect = Some(effect);
        entry.final_receipt = Some(receipt.clone());
        self.journal.persist(&self.path)?;
        Ok(receipt)
    }
}

fn unix_now() -> Result<u64, WireError> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

fn is_start(command: &HostEnvelope) -> bool {
    matches!(command.action, HostAction::Start(_)) && !command.dry_run
}

fn observed(unit: UnitState, launch: Launch, reconciling: bool) -> Effect {
    let (state, running) = match (unit, launch) {
        (UnitState::Running(invocation_id), Launch::Ready(readiness)) => (
            HostState::Running,
            Some(RunningEvidence {
                invocation_id,
                readiness,
            }),
        ),
        (UnitState::Stopped | UnitState::Failed, _) => (HostState::Stopped, None),
        _ => (HostState::Unknown, None),
    };
    let state = if reconciling {
        HostState::Reconciling
    } else {
        state
    };
    Effect::Observed { state, running }
}

async fn wait_for_readiness(machine: &impl Machine, deadline: Instant) -> Effect {
    let invocation = loop {
        if Instant::now() >= deadline {
            return Effect::IssuedUnknown;
        }
        match machine.unit(deadline).await {
            Ok(UnitState::Running(invocation)) => break invocation,
            Ok(_) => {
                sleep(READINESS_INTERVAL.min(deadline.saturating_duration_since(Instant::now())))
                    .await;
            }
            Err(()) => return Effect::IssuedUnknown,
        }
    };
    loop {
        if Instant::now() >= deadline {
            return Effect::IssuedUnknown;
        }
        let read_deadline = deadline.min(Instant::now() + READ_BUDGET);
        let readiness = machine.launch(read_deadline).await;
        let Ok(UnitState::Running(current)) = machine.unit(read_deadline).await else {
            return Effect::IssuedUnknown;
        };
        if current != invocation {
            return Effect::IssuedUnknown;
        }
        match readiness {
            Ok(Launch::Ready(readiness)) => {
                return Effect::Committed(RunningEvidence {
                    invocation_id: invocation,
                    readiness,
                });
            }
            Ok(Launch::Available | Launch::Registered) => {}
            Ok(Launch::Unavailable) => return Effect::IssuedUnknown,
            Err(()) => return Effect::IssuedUnknown,
        }
        sleep(READINESS_INTERVAL.min(deadline.saturating_duration_since(Instant::now()))).await;
    }
}

#[cfg(test)]
pub(crate) mod tests;
