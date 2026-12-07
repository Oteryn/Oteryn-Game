use super::*;
use crate::durability::platform_streams::{
    enforcement::{AdminDecision, AdminDecisionError, AdminProfile, decide_admin_enforcement},
    enforcement_wire::{Code, Command, EnforcementResult, Intent, Profile},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SanctionProfile {
    BanAccount,
    BanCharacter,
    Mute,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SanctionRequest {
    pub profile: SanctionProfile,
    pub account: Option<String>,
    pub character: Option<String>,
    pub stream: String,
    pub revision: i64,
    pub prior: Option<i64>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub mute_policy: Option<i64>,
    pub mute_reason_code: Option<u16>,
}

impl SanctionRequest {
    pub fn is_valid(&self) -> bool {
        let account = self.account.as_deref();
        let character = self.character.as_deref();
        if v7(&self.stream).is_none()
            || self.revision <= 0
            || account.is_some_and(|id| v7(id).is_none())
            || character.is_some_and(|id| v7(id).is_none())
        {
            return false;
        }
        let window = match self.prior {
            Some(prior) => {
                prior > 0 && prior < self.revision && self.start.is_none() && self.end.is_none()
            }
            None => self
                .start
                .is_some_and(|start| start > 0 && self.end.is_none_or(|end| end > start)),
        };
        window
            && match self.profile {
                SanctionProfile::Mute => {
                    account.is_some()
                        && character.is_some()
                        && self.mute_policy.is_some_and(|policy| policy > 0)
                        && if self.prior.is_some() {
                            self.mute_reason_code.is_none()
                        } else {
                            self.end.is_some() && self.mute_reason_code.is_some_and(|code| code > 0)
                        }
                }
                SanctionProfile::BanAccount => {
                    account.is_some()
                        && character.is_none()
                        && self.mute_policy.is_none()
                        && self.mute_reason_code.is_none()
                }
                SanctionProfile::BanCharacter => {
                    character.is_some()
                        && self.mute_policy.is_none()
                        && self.mute_reason_code.is_none()
                }
            }
    }

    pub(super) fn operation(&self) -> Operation {
        match (self.profile, self.prior.is_some()) {
            (SanctionProfile::Mute, false) => Operation::SanctionMute,
            (SanctionProfile::Mute, true) => Operation::SanctionUnmute,
            (_, true) => Operation::SanctionRevoke,
            (SanctionProfile::BanAccount, false) => Operation::SanctionBanAccount,
            (SanctionProfile::BanCharacter, false) => Operation::SanctionBanCharacter,
        }
    }
}

pub(super) async fn decide(
    tx: &mut PgTransaction<'_>,
    request: &WorldRequest,
    sanction: &SanctionRequest,
    binding: &str,
) -> Result<EnforcementResult, Failure> {
    // The world lock covers the selected World. Also refuse open custody
    // elsewhere on the account before entering the shared sanction owner.
    let foreign_session: bool = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT FROM game_durability_reconnect_sessions s
              WHERE ($1::text IS NULL OR s.character_id = $1::text::uuid)
                AND ($2::text IS NULL OR s.account_id = $2::text::uuid)
                AND s.session_state IN (1, 2) AND s.world_id <> $3::text::uuid
         )",
    )
    .bind(&sanction.character)
    .bind(&sanction.account)
    .bind(&request.world_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(read_failed)?;
    require(!foreign_session, Refusal::HeldWorld)?;

    let profile = match sanction.profile {
        SanctionProfile::BanAccount => AdminProfile::BanAccount,
        SanctionProfile::BanCharacter => AdminProfile::BanCharacter,
        SanctionProfile::Mute => AdminProfile::Mute,
    };
    let mute = if let (Some(policy_revision), Some(account), Some(character)) =
        (sanction.mute_policy, &sanction.account, &sanction.character)
    {
        // UUIDv7 encodes the locally retained decision instant. Replays of a
        // mute must encode the identical Enforcement command.
        let id = v7(&request.operation_id).ok_or(Failure::NotIssued(Refusal::InvalidRequest))?;
        let decided_at_ms = i64::from_be_bytes([0, 0, id[0], id[1], id[2], id[3], id[4], id[5]]);
        Some(Command {
            operation_id: request.operation_id.clone(),
            sanction_stream_id: sanction.stream.clone(),
            command_version: 1,
            intent: if sanction.prior.is_some() {
                Intent::Revoke
            } else {
                Intent::Apply
            },
            profile: Profile::Mute,
            decision_revision: sanction.revision,
            prior_decision_revision: sanction.prior,
            policy_revision,
            account_id: account.clone(),
            character_id: character.clone(),
            effective_at_ms: sanction.start,
            expires_at_ms: sanction.end,
            reason_code: sanction.mute_reason_code,
            decided_at_ms,
            audit_ref: request.operation_id.clone(),
            correlation_id: request.operation_id.clone(),
        })
    } else {
        None
    };
    let (result, fenced) = decide_admin_enforcement(
        tx,
        &AdminDecision {
            operation: &request.operation_id,
            stream: &sanction.stream,
            revision: sanction.revision,
            prior: sanction.prior,
            profile,
            account: sanction.account.as_deref(),
            character: sanction.character.as_deref(),
            worlds: std::slice::from_ref(&request.world_id),
            start: sanction.start,
            end: sanction.end,
            mute: mute.as_ref(),
            binding_digest: binding,
        },
    )
    .await
    .map_err(|error| match error {
        AdminDecisionError::Busy => Failure::NotIssued(Refusal::Busy),
        AdminDecisionError::Invalid => Failure::NotIssued(Refusal::InvalidRequest),
        AdminDecisionError::Database(_) => Failure::NotIssued(Refusal::WriteFailed),
    })?;
    // The shared ban owner can fence stale sessions belonging to the stopped
    // World. The exact generation and terminal release remain with admission.
    require(
        result.operation_id == request.operation_id,
        Refusal::OperationConflict,
    )?;
    if !fenced.is_empty() && result.result_code != Code::Ok {
        return Err(Failure::ReadFailed);
    }
    Ok(result)
}
