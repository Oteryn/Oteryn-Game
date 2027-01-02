//! ADM-03 wire contract and pure conformance checks. The executor is
//! `oteryn-admin-agent`'s `host_lifecycle` module.
use crate::{WireError, verify_signature};
use ed25519_dalek::VerifyingKey;
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const HOST_CONTRACT: &str = "oteryn.admin-host-lifecycle.v1";
pub const HOST_MAX_FRAME: usize = 65_536;

macro_rules! text {
    ($name:ident, $max:literal, $pattern:literal, $valid:expr) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(try_from = "String")]
        #[schemars(!try_from)]
        pub struct $name(
            #[schemars(length(min = 1, max = $max), regex(pattern = $pattern))] String,
        );
        impl TryFrom<String> for $name {
            type Error = &'static str;
            fn try_from(s: String) -> Result<Self, Self::Error> {
                if s.is_empty() || s.len() > $max || !($valid)(&s) {
                    return Err(concat!(stringify!($name), " invalid"));
                }
                Ok(Self(s))
            }
        }
        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
text!(HostId, 128, r"^[A-Za-z0-9_-]+(?![\s\S])", |s: &str| s
    .bytes()
    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)));
text!(HostHash, 64, r"^[0-9a-f]{64}(?![\s\S])", |s: &str| s.len()
    == 64
    && s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
text!(HostGitSha, 40, r"^[0-9a-f]{40}(?![\s\S])", |s: &str| s
    .len()
    == 40
    && s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
text!(
    HostSignature,
    86,
    r"^[A-Za-z0-9_-]{86}(?![\s\S])",
    |s: &str| s.len() == 86
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
);
text!(HostReason, 512, r"^[ -~]+(?![\s\S])", |s: &str| s
    .bytes()
    .all(|b| (32..=126).contains(&b)));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "u64")]
#[schemars(!try_from)]
pub struct HostNumber(#[schemars(range(min = 0, max = 9_007_199_254_740_991u64))] u64);
impl TryFrom<u64> for HostNumber {
    type Error = &'static str;
    fn try_from(n: u64) -> Result<Self, Self::Error> {
        (n <= 9_007_199_254_740_991)
            .then_some(Self(n))
            .ok_or("unsafe integer")
    }
}
impl HostNumber {
    pub fn get(self) -> u64 {
        self.0
    }
}

macro_rules! closed {
    ($name:ident {}) => {
        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name {}
    };
    ($name:ident { $($f:ident: $t:ty),* $(,)? }) => {
        #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        // ADM-03 requires explicit nulls. Field-level `required` would also
        // remove Option's null schema, so set only the object required list.
        #[schemars(extend("required" = [$(stringify!($f)),*]))]
        pub struct $name { $(pub $f: $t),* }
    };
}
macro_rules! choices {
    ($name:ident { $($v:ident),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name { $($v),+ }
    };
}
choices!(HostRisk { R2, R3, R4 });
choices!(HostEnvironment { Test, Production });
choices!(HostMigrationScope {
    None,
    ExpandOnly,
    Maintenance
});
choices!(HostDeployMode { Forward, Rollback });
choices!(HostState {
    Stopped,
    Running,
    Reconciling,
    Unknown
});
choices!(HostReceiptStatus {
    Accepted,
    InProgress,
    Succeeded,
    Failed,
    Rejected,
    Cancelled
});
choices!(HostSafePoint {
    BeforeEffect,
    AfterDrain,
    AfterSave,
    AfterSwitch,
    Reconciled
});
choices!(HostError {
    InvalidFrame,
    InvalidParams,
    PeerDenied,
    SignerUntrusted,
    BadSignature,
    WrongTarget,
    Expired,
    TtlExceeded,
    Replay,
    OutOfOrder,
    IdempotencyConflict,
    ControlMissing,
    PreviewStale,
    ReleaseUntrusted,
    UnsafeRollback,
    DelegationMissing,
    DelegationTargetMismatch,
    DelegationVerbMismatch,
    DelegationExpired,
    DelegationConsumed,
    PreconditionFailed,
    Busy,
    TargetUnavailable,
    Internal
});
impl HostError {
    pub fn retryable(self) -> bool {
        matches!(self, Self::Busy | Self::TargetUnavailable | Self::Internal)
    }
}
closed!(HostEmpty {});
closed!(HostTransition {
    drain_receipt: HostHash
});
closed!(HostRelease {
    image_digest: HostHash,
    git_sha: HostGitSha,
    package_digest: HostHash,
    rules_abi: HostId,
    migration_scope: HostMigrationScope,
    rollback_safe: bool,
    signer_key_id: HostId,
    signature: HostSignature
});
closed!(HostDeploy {
    release: HostRelease,
    mode: HostDeployMode,
    drain_receipt: Option<HostHash>
});
closed!(HostNodeSpec {
    nodespec_digest: HostHash,
    expected_revision: HostHash
});
closed!(HostProvision {
    profile_id: HostId,
    nodespec_digest: HostHash
});
closed!(HostCertificate {
    certificate_digest: HostHash,
    spki_digest: HostHash
});
closed!(HostReconciliation {
    reconciliation_id: HostId,
    evidence_digest: HostHash
});

/// Adjacent tagging keeps both the verb list and each argument object closed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "verb",
    content = "arguments",
    rename_all = "kebab-case",
    deny_unknown_fields
)]
pub enum HostAction {
    Status(HostEmpty),
    Start(HostEmpty),
    Stop(HostTransition),
    Restart(HostTransition),
    Deploy(HostDeploy),
    ApplyNodespec(HostNodeSpec),
    ProvisionNode(HostProvision),
    InstallCert(HostCertificate),
    ClearReconciliation(HostReconciliation),
}
impl HostAction {
    pub fn risk(&self, environment: HostEnvironment) -> HostRisk {
        match self {
            Self::Status(_) | Self::Start(_) => HostRisk::R2,
            Self::ApplyNodespec(_) | Self::InstallCert(_) => HostRisk::R3,
            Self::Deploy(_) if environment == HostEnvironment::Test => HostRisk::R3,
            Self::Stop(_)
            | Self::Restart(_)
            | Self::Deploy(_)
            | Self::ProvisionNode(_)
            | Self::ClearReconciliation(_) => HostRisk::R4,
        }
    }

    /// Stop and restart are R4 transitions that one admin may run alone. Every
    /// other R4 command needs an approval by another admin.
    fn one_admin(&self) -> bool {
        matches!(self, Self::Stop(_) | Self::Restart(_))
    }
}
closed!(HostApproval {
    admin_id: HostId,
    approval_id: HostId,
    approved_at: HostNumber
});
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HostApprovals(#[schemars(length(max = 2))] pub Vec<HostApproval>);
impl<'de> Deserialize<'de> for HostApprovals {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Vec::deserialize(d)?;
        if v.len() > 2 {
            return Err(serde::de::Error::custom("too many approvals"));
        }
        Ok(Self(v))
    }
}
closed!(HostControls {
    requester: HostId, reason: HostReason, step_up_at: Option<HostNumber>,
    approvals: HostApprovals, preview_digest: Option<HostHash>,
    target_confirmation: Option<HostId>
});
choices!(HostDelegatedOperation {
    WorldRestart,
    NodeDrain
});
choices!(HostDelegatedVerb {
    Start,
    Stop,
    Restart
});
/// Signed reference to authenticated, one-use ADM-01 approval evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HostDelegation {
    pub delegation_id: HostId,
    pub operation: HostDelegatedOperation,
    pub approved_verb: HostDelegatedVerb,
    pub admin_operation_id: HostId,
    pub request_digest: HostHash,
    pub approval_id: HostId,
    pub world_id: HostId,
    pub node_id: HostId,
}
closed!(HostEnvelope {
    contract: HostContractVersion,
    command_id: HostId,
    host_id: HostId,
    node_id: HostId,
    action: HostAction,
    delegation: Option<HostDelegation>,
    environment: HostEnvironment,
    seq: HostNumber,
    not_before: HostNumber,
    expires_at: HostNumber,
    dry_run: bool,
    controls: HostControls,
    signer_key_id: HostId,
    signature: HostSignature
});
// The signing domain is a closed single value.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub enum HostContractVersion {
    #[serde(rename = "oteryn.admin-host-lifecycle.v1")]
    V1,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
// Explicit nulls, as in every closed object. `last_consumed_seq` is never null:
// a rejected receipt carries it and every other receipt omits it.
#[schemars(extend("required" = [
    "contract", "command_id", "host_id", "node_id", "seq", "request_digest", "status", "state",
    "safe_point", "error", "audit_id", "impact", "recorded_at", "signer_key_id", "signature"
]))]
pub struct HostReceipt {
    pub contract: HostContractVersion,
    pub command_id: HostId,
    pub host_id: HostId,
    pub node_id: HostId,
    pub seq: HostNumber,
    pub request_digest: HostHash,
    pub status: HostReceiptStatus,
    pub state: HostState,
    pub safe_point: HostSafePoint,
    pub error: Option<HostError>,
    pub audit_id: HostId,
    pub impact: Option<HostImpact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "HostNumber")]
    pub last_consumed_seq: Option<HostNumber>,
    pub recorded_at: HostNumber,
    pub signer_key_id: HostId,
    pub signature: HostSignature,
}

impl HostReceipt {
    /// A rejected receipt proves that nothing ran and names the last sequence
    /// the host consumed. No other receipt carries that number.
    pub fn check_rejection(&self) -> Result<(), HostError> {
        let valid = match (self.status, self.last_consumed_seq) {
            (HostReceiptStatus::Rejected, Some(last)) => {
                self.state == HostState::Unknown
                    && self.safe_point == HostSafePoint::BeforeEffect
                    && self.impact.is_none()
                    && match self.error {
                        None => false,
                        Some(HostError::Replay) => self.seq.0 <= last.0,
                        Some(HostError::OutOfOrder) => self.seq.0 > last.0 + 1,
                        Some(error) => !error.retryable(),
                    }
            }
            (HostReceiptStatus::Rejected, None) | (_, Some(_)) => false,
            (_, None) => true,
        };
        valid.then_some(()).ok_or(HostError::InvalidParams)
    }
}

closed!(HostImpact {
    command_id: HostId, host_id: HostId, node_id: HostId, action: HostAction,
    delegation: Option<HostDelegation>,
    environment: HostEnvironment, expected_revision: HostHash,
    affected_world_id: Option<HostId>, active_sessions: HostNumber,
    expires_at: HostNumber, digest: HostHash
});
closed!(HostAuditRecord {
    audit_id: HostId, command_id: HostId, request_digest: HostHash,
    requester: HostId, host_id: HostId, node_id: HostId, delegation: Option<HostDelegation>, seq: HostNumber,
    status: HostReceiptStatus, safe_point: HostSafePoint,
    error: Option<HostError>, recorded_at: HostNumber, previous_digest: HostHash
});

/// Resolved from authenticated ADM-01 ledger/approval evidence, never the wire.
/// PR-F atomically consumes this authorization with fresh command admission.
pub struct HostDelegationAuthorization<'a> {
    pub binding: &'a HostDelegation,
    pub expires_at: u64,
    pub consumed: bool,
}

/// Trusted local inputs, never values supplied by the requester. No I/O or mutation.
/// PR-F must supply authenticated inventory, durable high-water mark and preview.
pub struct HostVerification<'a> {
    pub now: u64,
    pub last_seq: u64,
    pub host_id: &'a HostId,
    pub node_id: &'a HostId,
    pub environment: HostEnvironment,
    pub ops_key_id: &'a HostId,
    pub ops_key: &'a VerifyingKey,
    pub release_key_id: &'a HostId,
    pub release_key: &'a VerifyingKey,
    pub preview_digest: Option<&'a HostHash>,
    pub delegation: Option<HostDelegationAuthorization<'a>>,
    pub assigned_world_id: Option<&'a HostId>,
}

/// Validate a fresh command only. Exact retry lookup precedes this function;
/// persistence, execution, peer credentials and key revocation belong to PR-F.
pub fn verify_host_command(e: &HostEnvelope, c: &HostVerification<'_>) -> Result<(), HostError> {
    if &e.signer_key_id != c.ops_key_id {
        return Err(HostError::SignerUntrusted);
    }
    verify_signature(e, &e.signature.0, c.ops_key).map_err(|_| HostError::BadSignature)?;
    if e.host_id != *c.host_id || e.node_id != *c.node_id || e.environment != c.environment {
        return Err(HostError::WrongTarget);
    }
    if e.expires_at.0 <= e.not_before.0 || e.expires_at.0 - e.not_before.0 > 120 {
        return Err(HostError::TtlExceeded);
    }
    if c.now < e.not_before.0 || c.now >= e.expires_at.0 {
        return Err(HostError::Expired);
    }
    if e.seq.0 <= c.last_seq {
        return Err(HostError::Replay);
    }
    if c.last_seq.checked_add(1) != Some(e.seq.0) {
        return Err(HostError::OutOfOrder);
    }
    match (&e.delegation, &c.delegation) {
        (None, None) => {}
        (Some(binding), Some(authorization)) => {
            if c.now >= authorization.expires_at {
                return Err(HostError::DelegationExpired);
            }
            if authorization.consumed {
                return Err(HostError::DelegationConsumed);
            }
            let verb = match e.action {
                HostAction::Start(_) => Some(HostDelegatedVerb::Start),
                HostAction::Stop(_) => Some(HostDelegatedVerb::Stop),
                HostAction::Restart(_) => Some(HostDelegatedVerb::Restart),
                _ => None,
            };
            if binding.approved_verb != authorization.binding.approved_verb
                || verb != Some(authorization.binding.approved_verb)
            {
                return Err(HostError::DelegationVerbMismatch);
            }
            if binding != authorization.binding
                || binding.node_id != e.node_id
                || c.assigned_world_id != Some(&binding.world_id)
                || !matches!(
                    e.action,
                    HostAction::Start(_) | HostAction::Stop(_) | HostAction::Restart(_)
                )
            {
                return Err(HostError::DelegationTargetMismatch);
            }
        }
        _ => return Err(HostError::DelegationMissing),
    }
    let risk = if e.delegation.is_some() {
        HostRisk::R4
    } else {
        e.action.risk(c.environment)
    };
    let controls = &e.controls;
    if risk != HostRisk::R2
        && !controls
            .step_up_at
            .is_some_and(|t| t.0 <= e.not_before.0 && e.not_before.0 - t.0 <= 300)
    {
        return Err(HostError::ControlMissing);
    }
    let one_admin = e.action.one_admin();
    // An approval that no rule reads must not look like one that was checked.
    if one_admin && !controls.approvals.0.is_empty() {
        return Err(HostError::InvalidParams);
    }
    if risk == HostRisk::R4 && !e.dry_run {
        let approved = one_admin
            || (controls.approvals.0.len() == 1
                && controls.approvals.0.iter().all(|a| {
                    a.admin_id != controls.requester
                        && a.approved_at.0 <= e.not_before.0
                        && e.not_before.0 - a.approved_at.0 <= 1800
                }));
        if !approved || controls.target_confirmation.as_ref() != Some(&e.node_id) {
            return Err(HostError::ControlMissing);
        }
        if c.preview_digest.is_none() || controls.preview_digest.as_ref() != c.preview_digest {
            return Err(HostError::PreviewStale);
        }
    }
    if let HostAction::Deploy(args) = &e.action {
        if &args.release.signer_key_id != c.release_key_id {
            return Err(HostError::ReleaseUntrusted);
        }
        verify_signature(&args.release, &args.release.signature.0, c.release_key)
            .map_err(|_| HostError::ReleaseUntrusted)?;
        if args.mode == HostDeployMode::Rollback && !args.release.rollback_safe {
            return Err(HostError::UnsafeRollback);
        }
        // Only a rollback of a node that already stopped has nothing to drain.
        if args.mode != HostDeployMode::Rollback && args.drain_receipt.is_none() {
            return Err(HostError::InvalidParams);
        }
    }
    Ok(())
}

/// Same schema_for!/pretty-JSON/newline mechanism as admin-control v1;
/// separate entry point so the frozen catalog and schema set cannot change.
pub fn host_lifecycle_schemas() -> Result<BTreeMap<String, String>, WireError> {
    let mut out = BTreeMap::new();
    macro_rules! insert {
        ($name:literal, $t:ty) => {
            out.insert(
                $name.into(),
                serde_json::to_string_pretty(&schema_for!($t))? + "\n",
            );
        };
    }
    insert!("command.schema.json", HostEnvelope);
    insert!("receipt.schema.json", HostReceipt);
    insert!("impact.schema.json", HostImpact);
    insert!("audit.schema.json", HostAuditRecord);
    insert!("release.schema.json", HostRelease);
    Ok(out)
}
