//! One consistent read of the host, and the transition it permits.

use super::{
    READ_BUDGET,
    configuration::Installation,
    effect::{Effect, NodespecSwitch, ReleaseEvidence, RunningEvidence, StopEvidence},
    journal,
    machine::Machine,
    provision::Provision,
    readiness::Launch,
    store::{Inventory, NodeStore},
    systemd::UnitState,
    transition::DrainEvidence,
};
use oteryn_admin_contracts::{
    HostAction, HostDeploy, HostDeployMode, HostEnvelope, HostError, HostHash, HostId,
    HostMigrationScope, HostRisk, HostState, HostTransition, WireError, canonical,
};
use serde::Serialize;
use std::time::Duration;
use tokio::{task::spawn_blocking, time::Instant};

/// Hashing a complete staged release, once before the stop and once under the
/// switch lock.
pub(super) const RELEASE_BUDGET: Duration = Duration::from_secs(60);

/// Everything an impact preview binds. The revision changes with any field.
#[derive(Serialize)]
pub(super) struct Observation {
    pub unit: UnitState,
    pub launch: Launch,
    pub inventory: Option<Inventory>,
    pub reconciliations: Vec<HostId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drain: Option<DrainEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_launch: Option<String>,
    #[serde(skip)]
    pub active_sessions: Option<u64>,
}

impl Observation {
    pub async fn read(
        machine: &impl Machine,
        command: &HostEnvelope,
        reconciliations: Vec<HostId>,
        deadline: Instant,
    ) -> Result<Self, ()> {
        let unit = machine.unit(deadline).await?;
        let launch = machine.launch(deadline).await?;
        // Do not associate a read from one service invocation with a later one.
        if machine.unit(deadline).await? != unit {
            return Err(());
        }
        let active_sessions = if command.dry_run || preview_required(command) {
            Some(machine.active_sessions(deadline).await?)
        } else {
            None
        };
        let inventory = machine
            .store()
            .map(NodeStore::inventory)
            .transpose()
            .map_err(|_| ())?;
        let drain = match drain_receipt(&command.action) {
            Some(digest) => machine.drain(digest, deadline).await?,
            None => None,
        };
        let relaunches = match &command.action {
            HostAction::Start(_) => unit.is_quiescent() && launch != Launch::Available,
            HostAction::Restart(_) | HostAction::Deploy(_) => true,
            _ => false,
        };
        let next_launch = if relaunches {
            machine.successor(deadline).await?
        } else {
            None
        };
        Ok(Self {
            unit,
            launch,
            inventory,
            reconciliations,
            drain,
            next_launch,
            active_sessions,
        })
    }

    pub fn revision(&self) -> Result<HostHash, WireError> {
        journal::hash(&canonical(self)?)
    }

    pub fn effect(self) -> Effect {
        observed(self.unit, self.launch, !self.reconciliations.is_empty())
    }

    /// The host state apart from any open reconciliation.
    fn state(&self) -> HostState {
        host_state(&self.unit, &self.launch)
    }
}

pub(super) fn host_state(unit: &UnitState, launch: &Launch) -> HostState {
    match (unit, launch) {
        (UnitState::Running(_), Launch::Ready(_)) => HostState::Running,
        (UnitState::Stopped | UnitState::Failed, _) => HostState::Stopped,
        _ => HostState::Unknown,
    }
}

pub(super) fn observed(unit: UnitState, launch: Launch, reconciling: bool) -> Effect {
    let state = if reconciling {
        HostState::Reconciling
    } else {
        host_state(&unit, &launch)
    };
    let running = match (unit, launch) {
        (UnitState::Running(invocation_id), Launch::Ready(readiness)) => Some(RunningEvidence {
            invocation_id,
            readiness,
        }),
        _ => None,
    };
    Effect::Observed { state, running }
}

pub(super) fn drain_receipt(action: &HostAction) -> Option<&HostHash> {
    match action {
        HostAction::Stop(HostTransition { drain_receipt })
        | HostAction::Restart(HostTransition { drain_receipt }) => Some(drain_receipt),
        HostAction::Deploy(HostDeploy { drain_receipt, .. }) => drain_receipt.as_ref(),
        _ => None,
    }
}

/// Real R4 execution, including any delegated command, needs a fresh preview.
pub(super) fn preview_required(command: &HostEnvelope) -> bool {
    !command.dry_run
        && (command.delegation.is_some()
            || command.action.risk(command.environment) == HostRisk::R4)
}

pub(super) enum Plan {
    /// Nothing to change: a status read or a start of the running node.
    Observe,
    Start {
        next: Option<String>,
    },
    Stop(StopEvidence),
    /// Restart on the next launch, after switching the release for a deploy.
    /// Without `stop`, the unit was already stopped before the command.
    Relaunch {
        stop: Option<StopEvidence>,
        next: Option<String>,
        /// Compared again under the switch lock.
        release: Option<ReleaseEvidence>,
    },
    /// Replace configuration or transport material and leave the unit alone.
    Install {
        installation: Installation,
        state: HostState,
    },
    Provision(Provision),
    /// One journal write reopens the host. It has no other effect.
    Clear {
        reconciliation_id: HostId,
        evidence_digest: HostHash,
        state: HostState,
    },
}

/// Decide what the observed host permits. A dry run makes the same decision.
pub(super) async fn plan(
    machine: &impl Machine,
    command: &HostEnvelope,
    observation: &Observation,
) -> Result<Plan, HostError> {
    let refused = || Err(HostError::PreconditionFailed);
    match &command.action {
        HostAction::Status(_) => Ok(Plan::Observe),
        HostAction::Start(_) => match (&observation.unit, &observation.launch) {
            (UnitState::Running(_), Launch::Ready(_)) => Ok(Plan::Observe),
            (unit, _) if unit.is_quiescent() => Ok(Plan::Start {
                next: unused_launch(machine, observation).await?,
            }),
            _ => refused(),
        },
        HostAction::Stop(_) => Ok(Plan::Stop(stop(observation)?)),
        HostAction::Restart(_) => Ok(Plan::Relaunch {
            stop: Some(stop(observation)?),
            next: Some(staged_launch(machine, observation).await?),
            release: None,
        }),
        HostAction::Deploy(deploy) if deploy.drain_receipt.is_none() => {
            if !observation.unit.is_quiescent() {
                return refused();
            }
            Ok(Plan::Relaunch {
                stop: None,
                next: unused_launch(machine, observation).await?,
                release: Some(staged_release(machine, observation, deploy).await?),
            })
        }
        HostAction::Deploy(deploy) => Ok(Plan::Relaunch {
            stop: Some(stop(observation)?),
            next: Some(staged_launch(machine, observation).await?),
            release: Some(staged_release(machine, observation, deploy).await?),
        }),
        HostAction::ApplyNodespec(spec) => {
            let installation = Installation::Nodespec {
                expected: spec.expected_revision.clone(),
                target: spec.nodespec_digest.clone(),
            };
            install(machine, observation, installation)
        }
        HostAction::InstallCert(certificate) => {
            let selected = observation.inventory.as_ref();
            let installation = Installation::Certificate {
                expected: selected.and_then(|inventory| inventory.certificate.clone()),
                target: certificate.certificate_digest.clone(),
                spki: certificate.spki_digest.clone(),
            };
            install(machine, observation, installation)
        }
        HostAction::ProvisionNode(arguments) => {
            let provision = Provision {
                profile_id: arguments.profile_id.clone(),
                nodespec: arguments.nodespec_digest.clone(),
            };
            let Some(store) = machine.store() else {
                return refused();
            };
            if !observation.unit.is_quiescent() || provision.verify(store).is_err() {
                return refused();
            }
            Ok(Plan::Provision(provision))
        }
        HostAction::ClearReconciliation(arguments) => {
            // A held or revoked launch may still produce an effect. A running
            // unit without readiness has not settled.
            let state = observation.state();
            let current = observation.revision().map_err(|_| HostError::Internal)?;
            if observation.launch == Launch::Unavailable
                || state == HostState::Unknown
                || current != arguments.evidence_digest
                || !observation
                    .reconciliations
                    .contains(&arguments.reconciliation_id)
            {
                return refused();
            }
            Ok(Plan::Clear {
                reconciliation_id: arguments.reconciliation_id.clone(),
                evidence_digest: arguments.evidence_digest.clone(),
                state,
            })
        }
    }
}

fn install(
    machine: &impl Machine,
    observation: &Observation,
    installation: Installation,
) -> Result<Plan, HostError> {
    let store = machine.store().ok_or(HostError::PreconditionFailed)?;
    installation
        .verify(store)
        .map_err(|_| HostError::PreconditionFailed)?;
    Ok(Plan::Install {
        installation,
        state: observation.state(),
    })
}

fn stop(observation: &Observation) -> Result<StopEvidence, HostError> {
    let (UnitState::Running(invocation), Some(drain)) = (&observation.unit, &observation.drain)
    else {
        return Err(HostError::PreconditionFailed);
    };
    match &observation.launch {
        Launch::Ready(readiness) if readiness.node_id == drain.node_id => {}
        Launch::Registered => {}
        _ => return Err(HostError::PreconditionFailed),
    }
    Ok(StopEvidence {
        stopped_invocation: invocation.clone(),
        drain: drain.clone(),
    })
}

/// The launch a stopped unit moves to, or `None` to use its unused current one.
async fn unused_launch(
    machine: &impl Machine,
    observation: &Observation,
) -> Result<Option<String>, HostError> {
    match observation.launch {
        Launch::Available => Ok(None),
        _ => staged_launch(machine, observation).await.map(Some),
    }
}

/// A node that cannot be started again is never stopped for a restart.
async fn staged_launch(
    machine: &impl Machine,
    observation: &Observation,
) -> Result<String, HostError> {
    let (Some(store), Some(next)) = (machine.store(), &observation.next_launch) else {
        return Err(HostError::PreconditionFailed);
    };
    let digest = store
        .verify_launch(next)
        .map_err(|_| HostError::PreconditionFailed)?;
    match machine
        .accepts(next, &digest, Instant::now() + READ_BUDGET)
        .await
    {
        Ok(true) => Ok(next.clone()),
        Ok(false) => Err(HostError::PreconditionFailed),
        Err(()) => Err(HostError::TargetUnavailable),
    }
}

/// The signature and `rollback_safe` were checked at admission. These are the
/// local compatibility rules, all proven before a running node is stopped.
async fn staged_release(
    machine: &impl Machine,
    observation: &Observation,
    deploy: &HostDeploy,
) -> Result<ReleaseEvidence, HostError> {
    let refused = HostError::PreconditionFailed;
    let (Some(store), Some(inventory)) = (machine.store(), &observation.inventory) else {
        return Err(refused);
    };
    let Some(previous) = inventory.nodespec.clone() else {
        return Err(refused);
    };
    let release = &deploy.release;
    let active = inventory.release.clone();
    // No installed authority attests an applied migration, so a release that
    // needs one cannot be proven compatible here.
    if release.migration_scope != HostMigrationScope::None
        || store.rules_abi.as_ref() != Some(&release.rules_abi)
        || active.as_ref() == Some(&release.package_digest)
        || (deploy.mode == HostDeployMode::Rollback && active.is_none())
    {
        return Err(refused);
    }
    let (store, package) = (store.clone(), release.package_digest.clone());
    let deadline = (Instant::now() + RELEASE_BUDGET).into_std();
    let selected = previous.clone();
    let verified =
        spawn_blocking(move || store.verify_release(&package, &selected, deadline)).await;
    match verified {
        Ok(Ok(current)) => Ok(ReleaseEvidence {
            previous: active,
            current: release.package_digest.clone(),
            nodespec: NodespecSwitch { previous, current },
        }),
        Ok(Err(_)) => Err(refused),
        Err(_) => Err(HostError::Internal),
    }
}
