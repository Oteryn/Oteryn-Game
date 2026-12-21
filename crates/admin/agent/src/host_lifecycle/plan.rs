//! One consistent read of the host, and the transition it permits.

use super::{
    effect::{Effect, RunningEvidence, StopEvidence},
    journal,
    machine::Machine,
    readiness::Launch,
    store::{Inventory, NodeStore},
    systemd::UnitState,
    transition::DrainEvidence,
};
use oteryn_admin_contracts::{
    HostAction, HostEnvelope, HostError, HostHash, HostId, HostRisk, HostState, HostTransition,
    WireError, canonical,
};
use serde::Serialize;
use tokio::time::Instant;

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
            HostAction::Restart(_) => true,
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
}

pub(super) fn observed(unit: UnitState, launch: Launch, reconciling: bool) -> Effect {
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

pub(super) fn drain_receipt(action: &HostAction) -> Option<&HostHash> {
    match action {
        HostAction::Stop(HostTransition { drain_receipt })
        | HostAction::Restart(HostTransition { drain_receipt }) => Some(drain_receipt),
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
    Restart {
        stop: StopEvidence,
        next: String,
    },
}

/// Decide what the observed host permits. A dry run makes the same decision.
pub(super) fn plan(
    machine: &impl Machine,
    command: &HostEnvelope,
    observation: &Observation,
) -> Result<Plan, HostError> {
    let refused = Err(HostError::PreconditionFailed);
    match &command.action {
        HostAction::Status(_) => Ok(Plan::Observe),
        HostAction::Start(_) => match (&observation.unit, &observation.launch) {
            (UnitState::Running(_), Launch::Ready(_)) => Ok(Plan::Observe),
            (unit, Launch::Available) if unit.is_quiescent() => Ok(Plan::Start { next: None }),
            (unit, _) if unit.is_quiescent() => Ok(Plan::Start {
                next: Some(staged_launch(machine, observation)?),
            }),
            _ => refused,
        },
        HostAction::Stop(_) => Ok(Plan::Stop(stop(observation)?)),
        HostAction::Restart(_) => Ok(Plan::Restart {
            stop: stop(observation)?,
            next: staged_launch(machine, observation)?,
        }),
        _ => refused,
    }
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

/// A node that cannot be started again is never stopped for a restart.
fn staged_launch(machine: &impl Machine, observation: &Observation) -> Result<String, HostError> {
    let (Some(store), Some(next)) = (machine.store(), &observation.next_launch) else {
        return Err(HostError::PreconditionFailed);
    };
    store
        .verify_launch(next)
        .map_err(|_| HostError::PreconditionFailed)?;
    Ok(next.clone())
}
