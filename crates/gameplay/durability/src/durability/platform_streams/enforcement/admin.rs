//! ADM requests share the decision, operation binding and stream high-water with A1.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminProfile {
    Mute,
    BanCharacter,
    BanAccount,
    Notation,
}

impl AdminProfile {
    fn wire(self) -> &'static str {
        match self {
            Self::Mute => "MUTE",
            Self::BanCharacter => "BAN_CHARACTER",
            Self::BanAccount => "BAN_ACCOUNT",
            Self::Notation => "NOTATION",
        }
    }
}

pub struct AdminDecision<'a> {
    pub operation: &'a str,
    pub stream: &'a str,
    pub revision: i64,
    pub prior: Option<i64>,
    pub profile: AdminProfile,
    pub account: Option<&'a str>,
    pub character: Option<&'a str>,
    pub worlds: &'a [String],
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub mute: Option<&'a Command>,
    pub binding_digest: &'a str,
}

#[derive(Debug)]
pub enum AdminDecisionError {
    Busy,
    Invalid,
    Database(DurabilityError),
}

impl From<DurabilityError> for AdminDecisionError {
    fn from(error: DurabilityError) -> Self {
        Self::Database(error)
    }
}

impl From<sqlx::Error> for AdminDecisionError {
    fn from(error: sqlx::Error) -> Self {
        if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("55P03") {
            Self::Busy
        } else {
            Self::Database(error.into())
        }
    }
}

/// The caller owns COMMIT and records the signed admin result in this transaction.
pub async fn decide_admin_enforcement(
    tx: &mut Tx<'_>,
    input: &AdminDecision<'_>,
) -> Result<(EnforcementResult, Vec<String>), AdminDecisionError> {
    decide(tx, input, ResultDestination::Admin).await
}

pub async fn decide_offline_enforcement(
    tx: &mut Tx<'_>,
    input: &AdminDecision<'_>,
) -> Result<(EnforcementResult, Vec<String>), AdminDecisionError> {
    if !matches!(
        input.profile,
        AdminProfile::BanCharacter | AdminProfile::Mute
    ) || input.character.is_none()
        || input.worlds.len() != 1
    {
        return Err(AdminDecisionError::Invalid);
    }
    // The offline caller rolls back an operation conflict. Its login needs no
    // permission to insert the live owner's conflict evidence.
    decide(tx, input, ResultDestination::Offline).await
}

async fn decide(
    tx: &mut Tx<'_>,
    input: &AdminDecision<'_>,
    destination: ResultDestination,
) -> Result<(EnforcementResult, Vec<String>), AdminDecisionError> {
    if !uuid7(input.operation)
        || !uuid7(input.stream)
        || input.revision <= 0
        || input
            .prior
            .is_some_and(|prior| prior <= 0 || prior >= input.revision)
        || input.character.is_some_and(|id| !uuid7(id))
        || input.account.is_some_and(|id| !uuid7(id))
        || (input.profile == AdminProfile::Mute) != input.mute.is_some()
    {
        return Err(AdminDecisionError::Invalid);
    }
    let intent = if input.prior.is_some() {
        Intent::Revoke
    } else {
        Intent::Apply
    };
    let raw = if let Some(mute) = input.mute {
        if mute.profile != Profile::Mute
            || mute.intent != intent
            || mute.operation_id != input.operation
            || mute.sanction_stream_id != input.stream
            || mute.decision_revision != input.revision
            || mute.prior_decision_revision != input.prior
            || Some(mute.account_id.as_str()) != input.account
            || Some(mute.character_id.as_str()) != input.character
            || mute.effective_at_ms != input.start
            || mute.expires_at_ms != input.end
            || mute
                .expires_at_ms
                .zip(mute.effective_at_ms)
                .is_some_and(|(end, start)| {
                    u64::try_from(end.saturating_sub(start)).is_ok_and(|duration| {
                        duration > oteryn_gameplay_social_rules::staff::MAX_MUTE_MS
                    })
                })
        {
            return Err(AdminDecisionError::Invalid);
        }
        mute.encode().ok_or(AdminDecisionError::Invalid)?
    } else {
        // The signed input and any staff note live in the ADM ledger. Commit
        // only their binding here, within the existing receipt size limit.
        serde_json::to_vec(&serde_json::json!({
            "operation_id": input.operation,
            "sanction_stream_id": input.stream,
            "admin_binding": input.binding_digest,
        }))
        .map_err(|_| AdminDecisionError::Invalid)?
    };
    let id = CommandIdentity::parse(&raw).ok_or(AdminDecisionError::Invalid)?;
    let hash = digest(&raw);
    let generation: i64 = sqlx::query_scalar("SELECT game_admin_enforcement_generation()")
        .fetch_one(&mut **tx)
        .await?;
    if !lock_decision(tx, &id, true).await? {
        return Err(AdminDecisionError::Busy);
    }
    let target: Option<(String, bool)> = sqlx::query_as(
        "SELECT target_account, live_session
         FROM game_admin_enforcement_target($1::uuid,$2::uuid,$3::text[]::uuid[],$4)",
    )
    .bind(input.account)
    .bind(input.character)
    .bind(input.worlds)
    .bind(intent == Intent::Apply && input.profile != AdminProfile::Notation)
    .fetch_optional(&mut **tx)
    .await?;
    let now: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
        .fetch_one(&mut **tx)
        .await?;
    if let Some(row) = receipt(tx, &id).await? {
        let bytes: Vec<u8> = row.try_get("result_bytes")?;
        let mut prior =
            EnforcementResult::parse(&bytes).ok_or(DurabilityError::InvalidStoredState)?;
        if target.is_none() {
            return Ok((
                result(&id, &hash, generation, now, None, Code::TargetNotApplicable),
                Vec::new(),
            ));
        }
        if row.try_get::<Vec<u8>, _>("command_bytes")? != raw
            || row.try_get::<String, _>("command_digest")? != hash
        {
            if matches!(destination, ResultDestination::Admin) {
                sqlx::query("INSERT INTO game_platform_enforcement_conflicts(operation_id,command_digest,command_bytes,result_code) VALUES($1::uuid,$2,$3,'OPERATION_CONFLICT') ON CONFLICT DO NOTHING")
                    .bind(&id.operation_id).bind(&hash).bind(&raw).execute(&mut **tx).await?;
            }
            prior.result_code = Code::OperationConflict;
            prior.state = State::Rejected;
            prior.runtime_effect = RuntimeEffect::None;
        } else if prior.state == State::AcceptedPending {
            return Err(AdminDecisionError::Busy);
        }
        return Ok((prior, Vec::new()));
    }
    let current = stream(tx, &id.sanction_stream_id).await?;
    let Some((account, live_session)) = target else {
        let mut r = result(&id, &hash, generation, now, None, Code::TargetNotApplicable);
        r.capability_revision = ADMIN_CAPABILITY.into();
        persist(tx, &id, &raw, &r, destination).await?;
        return Ok((r, Vec::new()));
    };
    let c = Decision {
        stream: input.stream,
        intent,
        profile: input.profile.wire(),
        account: &account,
        character: input.character,
        revision: input.revision,
        prior: input.prior,
        start: if input.profile == AdminProfile::Notation {
            Some(now)
        } else {
            input.start
        },
        end: input.end,
        reason: input.mute.and_then(|c| c.reason_code),
        policy: input.mute.map(|c| c.policy_revision),
        admin: true,
    };
    let policy: Option<i64> = sqlx::query_scalar(
        "SELECT supported_policy_revision FROM game_platform_enforcement_configuration WHERE singleton",
    ).fetch_one(&mut **tx).await?;
    let mut rejection = if c
        .policy
        .is_some_and(|requested| policy.is_none_or(|limit| requested > limit))
        || current.as_ref().is_some_and(|s| s.profile != c.profile)
    {
        Some(Code::CapabilityConflict)
    } else if current
        .as_ref()
        .is_some_and(|s| s.account != c.account || s.character.as_deref() != c.character)
    {
        Some(Code::TargetMismatch)
    } else if stale(&c, current.as_ref(), false) {
        Some(Code::StaleRevision)
    } else {
        None
    };
    // The closed ADM success body represents an active restriction. Refuse
    // future or expired windows before fencing any session.
    if rejection.is_none()
        && intent == Intent::Apply
        && (c.start.is_none_or(|start| start <= 0 || start > now)
            || c.end.is_some_and(|end| end <= now))
    {
        rejection = Some(Code::LifecycleConflict);
    }
    let mut r = result(
        &id,
        &hash,
        generation,
        now,
        current.as_ref(),
        rejection.unwrap_or(Code::Ok),
    );
    r.capability_revision = ADMIN_CAPABILITY.into();
    let mut fenced = Vec::new();
    if rejection.is_none() {
        apply(tx, &c, current.as_ref(), &mut r).await?;
        if intent == Intent::Apply
            && matches!(
                input.profile,
                AdminProfile::BanCharacter | AdminProfile::BanAccount
            )
        {
            let offline = matches!(destination, ResultDestination::Offline);
            let fence = sqlx::query_scalar(if offline {
                "SELECT game_admin_offline_fence_character_ban($5::uuid,$1::uuid,$2,$3::uuid,$4::uuid)"
            } else {
                "SELECT game_admin_enforcement_fence($1::uuid,$2,$3::uuid,$4::uuid)"
            })
            .bind(&id.sanction_stream_id)
            .bind(c.revision)
            .bind(c.account)
            .bind(c.character);
            let fence = if offline {
                fence.bind(input.worlds.first().ok_or(AdminDecisionError::Invalid)?)
            } else {
                fence
            };
            fenced = fence.fetch_one(&mut **tx).await?;
        }
        r.runtime_effect =
            if !fenced.is_empty() || (input.profile == AdminProfile::Mute && live_session) {
                RuntimeEffect::OnlineApplied
            } else if intent == Intent::Apply && input.profile != AdminProfile::Notation {
                RuntimeEffect::OnNextAdmission
            } else {
                RuntimeEffect::None
            };
    }
    persist(tx, &id, &raw, &r, destination).await?;
    Ok((r, fenced))
}
