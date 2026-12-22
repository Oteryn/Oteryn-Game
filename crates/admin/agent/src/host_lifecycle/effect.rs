//! Durable outcome of one admitted command and the evidence behind it.

use super::{readiness::Readiness, transition::DrainEvidence};
use oteryn_admin_contracts::{
    HostError, HostHash, HostId, HostReceiptStatus, HostSafePoint, HostState,
};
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

/// The package and configuration a deploy left and the ones it selected.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReleaseEvidence {
    pub previous: Option<HostHash>,
    pub current: HostHash,
    pub nodespec: NodespecSwitch,
}

/// The same digest twice when the release keeps the current content.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NodespecSwitch {
    pub previous: HostHash,
    pub current: HostHash,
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
    /// The process exited, before or by this command, then a later step was refused before any effect.
    /// The unit is known to be stopped, so a fresh start may follow. A release
    /// that was already switched stays selected and is recorded here.
    Halted {
        /// Absent when the unit was already stopped.
        stop: Option<StopEvidence>,
        error: HostError,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        release: Option<ReleaseEvidence>,
    },
    Transitioned {
        stop: Option<StopEvidence>,
        running: RunningEvidence,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        release: Option<ReleaseEvidence>,
    },
    /// The selected configuration or certificate, and the host it left alone.
    Installed {
        previous: Option<HostHash>,
        current: HostHash,
        state: HostState,
    },
    Provisioned {
        profile_id: HostId,
        nodespec: HostHash,
    },
    /// The named failure no longer gates the host. Its own entry is unchanged.
    Cleared {
        reconciliation_id: HostId,
        evidence_digest: HostHash,
        state: HostState,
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
            Self::Observed { state, .. }
            | Self::Installed { state, .. }
            | Self::Cleared { state, .. } => (succeeded, *state, None),
            Self::Committed(_) | Self::Transitioned { .. } => (succeeded, HostState::Running, None),
            Self::Stopped(_) | Self::Provisioned { .. } => (succeeded, HostState::Stopped, None),
            Self::Halted { error, .. } => (failed, HostState::Stopped, Some(*error)),
        }
    }

    /// The safe point this outcome proves by itself. Otherwise the receipt
    /// names the last boundary the journal recorded.
    pub fn safe_point(&self) -> Option<HostSafePoint> {
        match self {
            Self::Stopped(_) => Some(HostSafePoint::AfterSave),
            Self::Transitioned { .. } | Self::Installed { .. } => Some(HostSafePoint::AfterSwitch),
            Self::Provisioned { .. } | Self::Cleared { .. } => Some(HostSafePoint::Reconciled),
            _ => None,
        }
    }
}
