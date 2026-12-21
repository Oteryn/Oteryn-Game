//! Durable outcome of one admitted command and the evidence behind it.

use super::{readiness::Readiness, transition::DrainEvidence};
use oteryn_admin_contracts::{HostError, HostReceiptStatus, HostSafePoint, HostState};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RunningEvidence {
    pub invocation_id: String,
    pub readiness: Readiness,
}

/// The exact process that exited and the drain/save proof held while it did.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StopEvidence {
    pub stopped_invocation: String,
    pub drain: DrainEvidence,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) enum Effect {
    NotIssued(HostError),
    ReadFailed,
    IssuedUnknown,
    Observed {
        state: HostState,
        running: Option<RunningEvidence>,
    },
    Committed(RunningEvidence),
    Stopped(StopEvidence),
    /// The process exited, then a later step was refused before any effect.
    /// The unit is known to be stopped, so a fresh start may follow.
    Halted {
        stop: StopEvidence,
        error: HostError,
    },
    Transitioned {
        stop: StopEvidence,
        running: RunningEvidence,
    },
}

impl Effect {
    pub fn receipt(&self) -> (HostReceiptStatus, HostState, Option<HostError>) {
        let failed = HostReceiptStatus::Failed;
        let succeeded = HostReceiptStatus::Succeeded;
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
            Self::Observed { state, .. } => (succeeded, *state, None),
            Self::Committed(_) | Self::Transitioned { .. } => (succeeded, HostState::Running, None),
            Self::Stopped(_) => (succeeded, HostState::Stopped, None),
            Self::Halted { error, .. } => (failed, HostState::Stopped, Some(*error)),
        }
    }

    /// The safe point this outcome proves by itself. Otherwise the receipt
    /// names the last boundary the journal recorded.
    pub fn safe_point(&self) -> Option<HostSafePoint> {
        match self {
            Self::Stopped(_) => Some(HostSafePoint::AfterSave),
            Self::Transitioned { .. } => Some(HostSafePoint::AfterSwitch),
            _ => None,
        }
    }
}
