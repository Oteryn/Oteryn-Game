use super::*;
use crate::durability::platform_streams::enforcement_wire::{
    Command, EnforcementResult, Intent, Profile,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SanctionProfile {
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
                        && self.mute_reason_code.is_some_and(|code| code > 0)
                        && (self.prior.is_some() || self.end.is_some())
                }
                SanctionProfile::BanCharacter => {
                    character.is_some()
                        && self.mute_policy.is_none()
                        && self.mute_reason_code.is_none()
                }
            }
    }
}

pub(super) async fn decide(
    tx: &mut PgTransaction<'_>,
    request: &WorldRequest,
    sanction: &SanctionRequest,
    canonical: Vec<u8>,
) -> Result<EnforcementResult, Failure> {
    let command = mute_command(request, sanction)?
        .map(|command| {
            command
                .encode()
                .ok_or(Failure::NotIssued(Refusal::InvalidRequest))
        })
        .transpose()?;
    let sqlx::types::Json(receipt) =
        sqlx::query_scalar("SELECT game_admin_offline_sanction($1,$2)")
            .bind(canonical)
            .bind(command)
            .fetch_one(&mut **tx)
            .await
            .map_err(maintenance_failed)?;
    Ok(receipt)
}

fn mute_command(
    request: &WorldRequest,
    sanction: &SanctionRequest,
) -> Result<Option<Command>, Failure> {
    let command = if let (Some(policy_revision), Some(account), Some(character)) =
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
    Ok(command)
}

#[cfg(test)]
mod tests;
