//! ADM-03 host lifecycle execution. The ADM-01 channel has no host operation
//! registration. An authenticated local supervisor owns the caller.

mod configuration;
mod delegation;
mod effect;
mod journal;
mod machine;
mod plan;
mod pointer;
mod policy;
pub mod process_effect;
mod provision;
mod readiness;
pub mod receipts;
pub mod relay;
pub mod socket;
pub mod stage_receipts;
pub mod staged;
mod store;
pub mod supervisor;
mod systemd;
mod transition;

use configuration::Installation;
use ed25519_dalek::SigningKey;
use effect::{Effect, ReleaseEvidence, RunningEvidence, StopEvidence};
use journal::{Entry, Journal, ReceiptSigner, Rejection};
use machine::{LocalMachine, Machine};
use oteryn_admin_contracts::{
    ErrorCode, HOST_MAX_FRAME, HostAction, HostDelegation, HostDelegationAuthorization,
    HostEnvelope, HostEnvironment, HostError, HostHash, HostId, HostImpact, HostReceipt,
    HostReceiptStatus, HostSafePoint, HostState, HostVerification, WireError, canonical,
    parse_json, signed_bytes, verify_host_command, verify_signature,
};
use plan::{Observation, Plan, RELEASE_BUDGET, observed, preview_required};
use process_effect::{StopOutcome, StopRefusal};
use provision::Provision;
pub use readiness::RuntimeTarget;
use readiness::{Launch, ReservationError};
use sqlx::PgPool;
use staged::SwitchError;
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
pub use store::NodeStore;
use systemd::{UnitCall, UnitState};
use tokio::{
    task::spawn_blocking,
    time::{Instant, sleep},
};
use transition::AdvanceError;
use uuid::Uuid;

const READ_BUDGET: Duration = Duration::from_secs(5);
const START_BUDGET: Duration = Duration::from_secs(60);
const STOP_BUDGET: Duration = Duration::from_secs(60);
const READINESS_INTERVAL: Duration = Duration::from_millis(250);
const PREVIEW_SECONDS: u64 = 120;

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
        store: Option<NodeStore>,
        read_pool: PgPool,
    ) -> Result<Self, WireError> {
        target.validate()?;
        let journal = Journal::open(&path)?;
        Self::from_journal(
            installed,
            path,
            receipt_key_id,
            receipt_key,
            LocalMachine {
                target,
                read_pool,
                use_sudo: true,
                store,
            },
            journal,
        )
    }

    fn from_journal(
        installed: HostEnvironment,
        path: PathBuf,
        receipt_key_id: HostId,
        receipt_key: SigningKey,
        machine: LocalMachine,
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
                world_id: machine.target.world_id()?,
            },
            machine,
        };
        // The installed caller checks signer validity and revocation freshness
        // after this constructor returns, with the journal locked.
        executor.state.recover()?;
        Ok(executor)
    }

    /// The supervisor supplies locally resolved inventory and the current,
    /// unrevoked ops pin. The executor owns its durable sequence, resolves the
    /// current preview itself and never relies on caller-supplied work state.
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
        context: HostVerification<'_>,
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

        // The ingress resolved a delegated request, so it is not a direct one.
        if command.delegation.is_none() && context.delegation.is_some() {
            return Err(Refusal::Host(HostError::DelegationMissing));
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
            previous.progress().for_each(&mut emit);
            emit(receipt);
            return Ok(receipt.clone());
        }

        if let Some(previous) = self
            .journal
            .rejections
            .iter()
            .find(|rejection| rejection.receipt.command_id == command.command_id)
        {
            let receipt = &previous.receipt;
            if receipt.request_digest != digest {
                return Err(Refusal::Host(HostError::IdempotencyConflict));
            }
            emit(receipt);
            return Err(Refusal::Host(receipt.error.unwrap_or(HostError::Internal)));
        }

        let now = match self
            .admissible(&command, context, machine, received_at, &now)
            .await
        {
            Ok(now) => now,
            Err(Refusal::Host(error)) => {
                if let Some(receipt) = self.reject(&command, &digest, error, now()?)? {
                    emit(&receipt);
                }
                return Err(Refusal::Host(error));
            }
            Err(refusal) => return Err(refusal),
        };

        // The journaled audit ID also identifies this command's launch reservation.
        let attempt = Uuid::now_v7();
        let audit_id = HostId::try_from(attempt.to_string()).map_err(WireError::from)?;
        let accepted = self.signer.receipt(
            &command,
            &digest,
            (HostReceiptStatus::Accepted, HostState::Unknown, None),
            HostSafePoint::BeforeEffect,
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
            boundaries: Vec::new(),
            planned: None,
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

    /// Every rule a fresh authenticated command must pass, without any effect.
    /// Returns the time at which it passed the last of them.
    async fn admissible(
        &self,
        command: &HostEnvelope,
        mut context: HostVerification<'_>,
        machine: &impl Machine,
        received_at: u64,
        now: &impl Fn() -> Result<u64, WireError>,
    ) -> Result<u64, Refusal> {
        context.last_seq = self.journal.entries.len() as u64;
        // Every other rule must hold before an R4 command causes a host read.
        // The signed delegation stands in for its evidence until that is read.
        context.now = received_at;
        context.preview_digest = command.controls.preview_digest.as_ref();
        let consumed = command
            .delegation
            .as_ref()
            .is_some_and(|binding| self.consumed(binding));
        if let Some(binding) = &command.delegation {
            context.assigned_world_id = Some(&binding.world_id);
            context.delegation = Some(HostDelegationAuthorization {
                binding,
                expires_at: u64::MAX,
                consumed,
            });
        }
        verify_host_command(command, &context).map_err(Refusal::Host)?;
        self.journal.capacity().map_err(Refusal::Host)?;
        let authorization = match &command.delegation {
            Some(binding) => Some(
                machine
                    .delegation(&binding.delegation_id, Instant::now() + READ_BUDGET)
                    .await
                    .map_err(|()| Refusal::Host(HostError::TargetUnavailable))?
                    .ok_or(Refusal::Host(HostError::DelegationMissing))?,
            ),
            None => None,
        };
        if let Some(live) = &authorization {
            context.assigned_world_id = Some(&live.assigned_world_id);
            context.delegation = Some(HostDelegationAuthorization {
                binding: &live.binding,
                expires_at: live.expires_at,
                consumed,
            });
            verify_host_command(command, &context).map_err(Refusal::Host)?;
        }
        if mutates(command) && !self.open_reconciliations().is_empty() {
            return Err(Refusal::Host(HostError::PreconditionFailed));
        }
        let observation = if preview_required(command) {
            let deadline = Instant::now() + READ_BUDGET;
            Some(
                Observation::read(machine, command, self.open_reconciliations(), deadline)
                    .await
                    .map_err(|()| Refusal::Host(HostError::TargetUnavailable))?,
            )
        } else {
            None
        };
        // The host reads take time, so the preview must still be live now.
        let now = now()?;
        if now < received_at {
            return Err(Refusal::Host(HostError::Internal));
        }
        let preview = match &observation {
            Some(observation) => self.current_preview(command, observation, now)?,
            None => None,
        };
        context.now = now;
        context.preview_digest = preview.as_ref();
        verify_host_command(command, &context).map_err(Refusal::Host)?;
        Ok(now)
    }

    /// Durably refuse a command that will never be admitted and sign that. A
    /// retryable refusal and a command that is not valid yet get no receipt,
    /// because the same bytes may still be admitted later.
    fn reject(
        &mut self,
        command: &HostEnvelope,
        digest: &HostHash,
        error: HostError,
        now: u64,
    ) -> Result<Option<HostReceipt>, WireError> {
        let early = error == HostError::Expired && now < command.expires_at.get();
        if error.retryable() || early || !self.journal.rejection_capacity(now) {
            return Ok(None);
        }
        let receipt = self.signer.rejection(
            command,
            digest,
            error,
            &HostId::try_from(Uuid::now_v7().to_string())?,
            self.journal.entries.len() as u64,
            now,
        )?;
        self.journal.rejections.push(Rejection {
            // A lifetime above the bound is refused at any time.
            settled_at: if error == HostError::TtlExceeded {
                now
            } else {
                command.expires_at.get()
            },
            receipt: receipt.clone(),
        });
        self.journal.persist_rejections(&self.path)?;
        Ok(Some(receipt))
    }

    async fn run(
        &mut self,
        machine: &impl Machine,
        attempt: Uuid,
        deadline: Instant,
        emit: &mut impl FnMut(&HostReceipt),
    ) -> Result<(Effect, Option<HostImpact>), Refusal> {
        let entry = self
            .journal
            .entries
            .last()
            .ok_or(Refusal::Host(HostError::Internal))?;
        let command = entry.command.clone();
        let admitted_at = entry.admitted_at;
        let reconciliations = self.open_reconciliations();
        // An ordinary status of a quiescent unit needs no database.
        if matches!(&command.action, HostAction::Status(_)) && !command.dry_run {
            let Ok(unit) = machine.unit(deadline).await else {
                return Ok((Effect::ReadFailed, None));
            };
            if unit.is_quiescent() {
                if machine.unit(deadline).await != Ok(unit.clone()) {
                    return Ok((Effect::ReadFailed, None));
                }
                let effect = observed(unit, Launch::Unavailable, !reconciliations.is_empty());
                return Ok((effect, None));
            }
        }
        let Ok(observation) = Observation::read(machine, &command, reconciliations, deadline).await
        else {
            return Ok((Effect::ReadFailed, None));
        };
        let plan = match plan::plan(machine, &command, &observation).await {
            Ok(Plan::Clear {
                reconciliation_id,
                evidence_digest,
                ..
            }) if !self.attested(&reconciliation_id, &evidence_digest) => {
                return Ok((Effect::NotIssued(HostError::PreconditionFailed), None));
            }
            Ok(plan) => plan,
            // A direct start preview reports the host even if a start would refuse.
            Err(_) if command.dry_run && matches!(command.action, HostAction::Start(_)) => {
                Plan::Observe
            }
            Err(error) => return Ok((Effect::NotIssued(error), None)),
        };
        if command.dry_run {
            let active_sessions = observation
                .active_sessions
                .ok_or(Refusal::Host(HostError::Internal))?;
            let expires_at = unix_now()?
                .checked_add(PREVIEW_SECONDS)
                .ok_or(Refusal::Host(HostError::Internal))?;
            let preview = journal::impact(
                &command,
                observation.revision()?,
                self.world_id.clone(),
                active_sessions,
                expires_at,
            )?;
            return Ok((observation.effect(), Some(preview)));
        }
        if preview_required(&command)
            && self.current_preview(&command, &observation, admitted_at)?
                != command.controls.preview_digest
        {
            return Ok((Effect::NotIssued(HostError::PreviewStale), None));
        }
        // The approval may have been revoked or the World reassigned since
        // admission. The transition itself fences the assignment.
        if let Some(binding) = &command.delegation {
            match machine.delegation(&binding.delegation_id, deadline).await {
                Ok(Some(live)) if live.binding == *binding && unix_now()? < live.expires_at => {}
                Ok(_) => return Ok((Effect::NotIssued(HostError::DelegationMissing), None)),
                Err(()) => return Ok((Effect::ReadFailed, None)),
            }
        }
        let effect = match plan {
            Plan::Observe => observation.effect(),
            Plan::Start { next } => {
                // Persist the uncertainty boundary before committing the launch
                // reservation. A crash from here blocks a fresh start until the
                // owner reconciles.
                self.boundary(HostState::Stopped, HostSafePoint::BeforeEffect, emit)?;
                match select(machine, next.as_deref()).await {
                    Ok(()) => start(machine, attempt).await,
                    Err(SelectError::Refused(error)) => Effect::NotIssued(error),
                    Err(SelectError::Unknown) => Effect::IssuedUnknown,
                }
            }
            Plan::Stop(stop) => {
                self.boundary(HostState::Running, HostSafePoint::AfterSave, emit)?;
                match exit(machine, &stop).await {
                    Ok(()) => Effect::Stopped(stop),
                    Err(effect) => *effect,
                }
            }
            Plan::Relaunch {
                stop,
                next,
                release,
            } => {
                // The first boundary persists this before any effect.
                self.journal
                    .entries
                    .last_mut()
                    .ok_or(Refusal::Host(HostError::Internal))?
                    .planned = release.clone();
                if let Some(stop) = &stop {
                    self.boundary(HostState::Running, HostSafePoint::AfterSave, emit)?;
                    if let Err(effect) = exit(machine, stop).await {
                        return Ok((*effect, None));
                    }
                } else {
                    // Verifying the release took time. The unit must still be stopped.
                    match machine.unit(Instant::now() + READ_BUDGET).await {
                        Ok(unit) if unit.is_quiescent() => {}
                        Ok(_) => {
                            let error = HostError::PreconditionFailed;
                            return Ok((Effect::NotIssued(error), None));
                        }
                        Err(()) => return Ok((Effect::ReadFailed, None)),
                    }
                    self.boundary(HostState::Stopped, HostSafePoint::BeforeEffect, emit)?;
                }
                if let Some(release) = &release {
                    match switch_release(machine, release.clone()).await {
                        Ok(()) => {}
                        Err(SelectError::Refused(error)) => {
                            let release = None;
                            return Ok((
                                Effect::Halted {
                                    stop,
                                    error,
                                    release,
                                },
                                None,
                            ));
                        }
                        Err(SelectError::Unknown) => return Ok((Effect::IssuedUnknown, None)),
                    }
                    self.boundary(HostState::Stopped, HostSafePoint::AfterSwitch, emit)?;
                }
                match select(machine, next.as_deref()).await {
                    Ok(()) => {}
                    Err(SelectError::Refused(error)) => {
                        return Ok((
                            Effect::Halted {
                                stop,
                                error,
                                release,
                            },
                            None,
                        ));
                    }
                    Err(SelectError::Unknown) => return Ok((Effect::IssuedUnknown, None)),
                }
                if release.is_none() {
                    self.boundary(HostState::Stopped, HostSafePoint::AfterSwitch, emit)?;
                }
                match start(machine, attempt).await {
                    Effect::Committed(running) => Effect::Transitioned {
                        stop,
                        running,
                        release,
                    },
                    Effect::NotIssued(error) => Effect::Halted {
                        stop,
                        error,
                        release,
                    },
                    effect => effect,
                }
            }
            Plan::Install {
                installation,
                state,
            } => {
                self.boundary(state, HostSafePoint::BeforeEffect, emit)?;
                install(machine, installation, state).await
            }
            Plan::Provision(provision) => {
                self.boundary(HostState::Stopped, HostSafePoint::BeforeEffect, emit)?;
                install_profile(machine, provision).await
            }
            Plan::Clear {
                reconciliation_id,
                evidence_digest,
                state,
            } => Effect::Cleared {
                reconciliation_id,
                evidence_digest,
                state,
            },
        };
        Ok((effect, None))
    }

    /// Durably record that the command passed `safe_point`, then report it.
    fn boundary(
        &mut self,
        state: HostState,
        safe_point: HostSafePoint,
        emit: &mut impl FnMut(&HostReceipt),
    ) -> Result<(), Refusal> {
        let entry = self
            .journal
            .entries
            .last_mut()
            .ok_or(Refusal::Host(HostError::Internal))?;
        let receipt = self.signer.receipt(
            &entry.command,
            &entry.accepted.request_digest,
            (HostReceiptStatus::InProgress, state, None),
            safe_point,
            &entry.accepted.audit_id,
            None,
            unix_now()?,
        )?;
        if entry.in_progress.is_none() {
            entry.in_progress = Some(receipt.clone());
        } else {
            entry.boundaries.push(receipt.clone());
        }
        self.journal.persist(&self.path)?;
        emit(&receipt);
        Ok(())
    }

    /// Recompute the digest of the signed preview the command names from the
    /// current host. `None` means no unexpired preview binds this action.
    fn current_preview(
        &self,
        command: &HostEnvelope,
        observation: &Observation,
        now: u64,
    ) -> Result<Option<HostHash>, WireError> {
        let action = canonical(&command.action)?;
        for entry in self.journal.entries.iter().rev() {
            let Some(impact) = entry
                .final_receipt
                .as_ref()
                .and_then(|receipt| receipt.impact.as_ref())
                .filter(|impact| Some(&impact.digest) == command.controls.preview_digest.as_ref())
            else {
                continue;
            };
            if impact.expires_at.get() <= now
                || canonical(&entry.command.action)? != action
                || entry.command.delegation != command.delegation
            {
                return Ok(None);
            }
            let active_sessions = observation
                .active_sessions
                .ok_or("preview needs the current session count")?;
            let current = journal::impact(
                &entry.command,
                observation.revision()?,
                self.world_id.clone(),
                active_sessions,
                impact.expires_at.get(),
            )?;
            return Ok(Some(current.digest));
        }
        Ok(None)
    }

    /// Admission of a real command is what consumes its authorization.
    fn consumed(&self, binding: &HostDelegation) -> bool {
        self.journal.entries.iter().any(|entry| {
            !entry.command.dry_run
                && entry
                    .command
                    .delegation
                    .as_ref()
                    .is_some_and(|used| used.delegation_id == binding.delegation_id)
        })
    }

    /// Audit IDs of the ambiguous effects that still gate host changes.
    fn open_reconciliations(&self) -> Vec<HostId> {
        let mut open = Vec::new();
        for entry in &self.journal.entries {
            match &entry.effect {
                Some(Effect::IssuedUnknown) => open.push(entry.accepted.audit_id.clone()),
                Some(Effect::Cleared {
                    reconciliation_id, ..
                }) => open.retain(|id| id != reconciliation_id),
                _ => {}
            }
        }
        open
    }

    /// Whether a status preview signed after the named failure reported
    /// exactly this host revision.
    fn attested(&self, reconciliation_id: &HostId, evidence: &HostHash) -> bool {
        self.journal
            .entries
            .iter()
            .skip_while(|entry| entry.accepted.audit_id != *reconciliation_id)
            .filter(|entry| matches!(entry.command.action, HostAction::Status(_)))
            .filter_map(|entry| entry.final_receipt.as_ref()?.impact.as_ref())
            .any(|impact| impact.expected_revision == *evidence)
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
            effect.safe_point().unwrap_or_else(|| entry.safe_point()),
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

fn mutates(command: &HostEnvelope) -> bool {
    !command.dry_run
        && !matches!(
            command.action,
            HostAction::Status(_) | HostAction::ClearReconciliation(_)
        )
}

enum SelectError {
    Refused(HostError),
    Unknown,
}

impl From<SwitchError> for SelectError {
    fn from(error: SwitchError) -> Self {
        match error {
            SwitchError::NotIssued(_) | SwitchError::Busy | SwitchError::ActiveChanged => {
                Self::Refused(HostError::PreconditionFailed)
            }
            SwitchError::ReadFailed(_) => Self::Refused(HostError::TargetUnavailable),
            SwitchError::IssuedUnknown(_) => Self::Unknown,
        }
    }
}

/// Confirm that the drained process exited.
async fn exit(machine: &impl Machine, stop: &StopEvidence) -> Result<(), Box<Effect>> {
    let deadline = Instant::now() + STOP_BUDGET;
    let effect = match machine
        .stop(&stop.stopped_invocation, &stop.drain, deadline)
        .await
    {
        StopOutcome::Committed { stopped_invocation }
            if stopped_invocation == stop.stopped_invocation =>
        {
            return Ok(());
        }
        StopOutcome::NotIssued(StopRefusal::Deadline | StopRefusal::SupervisorUnavailable) => {
            Effect::NotIssued(HostError::TargetUnavailable)
        }
        StopOutcome::NotIssued(_) => Effect::NotIssued(HostError::PreconditionFailed),
        StopOutcome::ReadFailed => Effect::ReadFailed,
        StopOutcome::Committed { .. } | StopOutcome::IssuedUnknown => Effect::IssuedUnknown,
    };
    Err(Box::new(effect))
}

/// Verify the package again and select it with its configuration while the unit
/// is stopped. A later failure never selects the previous ones again by itself.
async fn switch_release(
    machine: &impl Machine,
    release: ReleaseEvidence,
) -> Result<(), SelectError> {
    let store = machine
        .store()
        .cloned()
        .ok_or(SelectError::Refused(HostError::PreconditionFailed))?;
    let deadline = file_deadline(RELEASE_BUDGET);
    // A lost worker leaves the links unproven.
    spawn_blocking(move || {
        store.switch_release(
            release.previous.as_ref(),
            &release.current,
            &release.nodespec,
            deadline,
        )
    })
    .await
    .map_err(|_| SelectError::Unknown)??;
    Ok(())
}

async fn install(machine: &impl Machine, installation: Installation, state: HostState) -> Effect {
    let Some(store) = machine.store().cloned() else {
        return Effect::NotIssued(HostError::PreconditionFailed);
    };
    let deadline = file_deadline(READ_BUDGET);
    let current = installation.target().clone();
    let installed = spawn_blocking(move || installation.install(&store, deadline)).await;
    match installed.map(|selection| selection.map_err(SelectError::from)) {
        Ok(Ok(selection)) => match selection.previous.map(HostHash::try_from).transpose() {
            Ok(previous) => Effect::Installed {
                previous,
                current,
                state,
            },
            Err(_) => Effect::IssuedUnknown,
        },
        Ok(Err(SelectError::Refused(error))) => Effect::NotIssued(error),
        Ok(Err(SelectError::Unknown)) | Err(_) => Effect::IssuedUnknown,
    }
}

async fn install_profile(machine: &impl Machine, provision: Provision) -> Effect {
    let Some(store) = machine.store().cloned() else {
        return Effect::NotIssued(HostError::PreconditionFailed);
    };
    let deadline = file_deadline(READ_BUDGET);
    let Provision {
        profile_id,
        nodespec,
    } = provision.clone();
    let installed = spawn_blocking(move || provision.install(&store, deadline)).await;
    match installed.map(|layout| layout.map_err(SelectError::from)) {
        Ok(Ok(())) => Effect::Provisioned {
            profile_id,
            nodespec,
        },
        Ok(Err(SelectError::Refused(error))) => Effect::NotIssued(error),
        Ok(Err(SelectError::Unknown)) | Err(_) => Effect::IssuedUnknown,
    }
}

/// The deadline of file work, on the clock that the file work reads. The tokio
/// clock stands still in a test that pauses it, while files take real time.
fn file_deadline(budget: Duration) -> std::time::Instant {
    std::time::Instant::now() + budget
}

/// Point the stopped unit at the launch it will consume.
async fn select(machine: &impl Machine, next: Option<&str>) -> Result<(), SelectError> {
    if let Some(next) = next {
        machine
            .advance(next, Instant::now() + READ_BUDGET)
            .await
            .map_err(|error| match error {
                AdvanceError::NotIssued(error) => SelectError::Refused(error),
                AdvanceError::CommitUnknown => SelectError::Unknown,
            })?;
    }
    if let Some(store) = machine.store() {
        store.select_launch(&machine.binding(), file_deadline(READ_BUDGET))?;
    }
    Ok(())
}

async fn start(machine: &impl Machine, attempt: Uuid) -> Effect {
    let deadline = Instant::now() + START_BUDGET;
    match machine.start(attempt, deadline).await {
        Err(ReservationError::NotIssued(error)) => Effect::NotIssued(error),
        Ok(UnitCall::NotIssued) => Effect::NotIssued(HostError::TargetUnavailable),
        Err(ReservationError::CommitUnknown) | Ok(UnitCall::IssuedUnknown) => Effect::IssuedUnknown,
        Ok(UnitCall::Acknowledged) => wait_for_readiness(machine, deadline).await,
    }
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
