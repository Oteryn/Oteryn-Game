//! Game-owned effects of signed ADM staff decisions. The ADM transaction owner
//! authorizes the attempt and records its signed result before committing.
use super::{CommandIdentity, StreamState, Tx, digest, lock_decision, stream, uuid7};
use crate::durability::DurabilityError;
use oteryn_gameplay_social_rules::staff::MAX_STAFF_NOTICE_BYTES;
use serde::Serialize;

#[derive(Debug, Clone, Copy)]
pub enum StaffAction<'a> {
    Warning { message: &'a str },
    Notation,
    Namelock { expires_at_ms: Option<i64> },
    Ban { expires_at_ms: Option<i64> },
    Unban,
}

pub struct StaffDecision<'a> {
    pub operation_id: &'a str,
    pub sanction_id: &'a str,
    pub sanction_revision: i64,
    pub account: &'a str,
    pub character: Option<&'a str>,
    pub worlds: &'a [String],
    pub action: StaffAction<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StaffEffectKind {
    WarningPending,
    NotationStored,
    Namelocked,
    TemporaryBan,
    PermanentBan,
    Unbanned,
    PlatformTemporaryBanPending,
    PlatformPermanentBanPending,
    PlatformUnbanPending,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StaffSession {
    pub game_session_id: String,
    pub generation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StaffEffect {
    pub kind: StaffEffectKind,
    pub stream_id: String,
    pub previous_revision: Option<i64>,
    pub revision: i64,
    pub sessions: Vec<StaffSession>,
}

impl StaffEffect {
    pub fn platform_account_pending(&self) -> bool {
        matches!(
            self.kind,
            StaffEffectKind::PlatformTemporaryBanPending
                | StaffEffectKind::PlatformPermanentBanPending
                | StaffEffectKind::PlatformUnbanPending
        )
    }
}

#[derive(Debug)]
pub enum StaffDecisionError {
    Invalid,
    Target,
    Stale,
    Conflict,
    Busy,
    Database(DurabilityError),
}

impl From<DurabilityError> for StaffDecisionError {
    fn from(error: DurabilityError) -> Self {
        Self::Database(error)
    }
}

impl From<sqlx::Error> for StaffDecisionError {
    fn from(error: sqlx::Error) -> Self {
        match error
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref()
        {
            Some("55P03") => Self::Busy,
            Some("23505") => Self::Conflict,
            _ => Self::Database(error.into()),
        }
    }
}

const MAX_REVISION: i64 = 9_007_199_254_740_991;

struct Decision<'a> {
    action: &'static str,
    profile: &'static str,
    state: &'static str,
    end: Option<i64>,
    warning: Option<&'a str>,
    kind: StaffEffectKind,
}

impl Decision<'_> {
    fn restricts_character(&self) -> bool {
        self.state == "ACTIVE" && matches!(self.profile, "BAN_CHARACTER" | "NAMELOCK")
    }
}

fn stream_identity(account: &str, sanction: &str, legacy_account: bool) -> String {
    // Account is a canonical fixed-width UUID. The sanction reference is
    // opaque and can use any nonempty wire string.
    let namespace = if legacy_account {
        "adm-sanction-account"
    } else {
        "adm-staff"
    };
    let hash = digest(format!("{namespace}/v1/{account}/{sanction}").as_bytes());
    format!(
        "{}-{}-7{}-8{}-{}",
        &hash[..8],
        &hash[8..12],
        &hash[13..16],
        &hash[17..20],
        &hash[20..32],
    )
}

fn intended<'a>(
    action: StaffAction<'a>,
    character: bool,
    prior_profile: Option<&str>,
) -> Result<Decision<'a>, StaffDecisionError> {
    use StaffEffectKind::*;
    let (verb, profile, state, end, warning, kind) = match action {
        StaffAction::Warning { message } => {
            if message.trim().is_empty()
                || message.len() > MAX_STAFF_NOTICE_BYTES
                || message.chars().any(char::is_control)
            {
                return Err(StaffDecisionError::Invalid);
            }
            (
                "warning",
                "STAFF_WARNING",
                "PENDING",
                None,
                Some(message),
                WarningPending,
            )
        }
        StaffAction::Notation => ("notation", "NOTATION", "ACTIVE", None, None, NotationStored),
        StaffAction::Namelock { expires_at_ms } if character => (
            "namelock",
            "NAMELOCK",
            "ACTIVE",
            expires_at_ms,
            None,
            Namelocked,
        ),
        StaffAction::Namelock { .. } => return Err(StaffDecisionError::Invalid),
        StaffAction::Ban { expires_at_ms } => {
            let (profile, state, kind) = match (character, expires_at_ms.is_some()) {
                (true, true) => ("BAN_CHARACTER", "ACTIVE", TemporaryBan),
                (true, false) => ("BAN_CHARACTER", "ACTIVE", PermanentBan),
                (false, true) => (
                    "ACCOUNT_BAN_REQUEST",
                    "PENDING",
                    PlatformTemporaryBanPending,
                ),
                (false, false) => (
                    "ACCOUNT_BAN_REQUEST",
                    "PENDING",
                    PlatformPermanentBanPending,
                ),
            };
            ("ban", profile, state, expires_at_ms, None, kind)
        }
        StaffAction::Unban if !character => (
            "unban",
            "ACCOUNT_BAN_REQUEST",
            "PENDING",
            None,
            None,
            PlatformUnbanPending,
        ),
        StaffAction::Unban => {
            let profile = match prior_profile {
                Some("BAN_CHARACTER") => "BAN_CHARACTER",
                Some("NAMELOCK") => "NAMELOCK",
                _ => return Err(StaffDecisionError::Target),
            };
            ("unban", profile, "REVOKED", None, None, Unbanned)
        }
    };
    Ok(Decision {
        action: verb,
        profile,
        state,
        end,
        warning,
        kind,
    })
}

/// Resolve the current scope, revision and controller cut under the existing
/// Enforcement locks. The dry run only observes the cut. The caller owns the
/// ADM effect authorization, result journal and transaction commit.
pub async fn decide(
    tx: &mut Tx<'_>,
    input: &StaffDecision<'_>,
    dry_run: bool,
) -> Result<StaffEffect, StaffDecisionError> {
    decide_inner(tx, input, false, dry_run).await
}

/// Legacy ADM account decisions use per-stream revisions. Platform receives
/// the handoff and remains responsible for matching its current ban decision.
pub async fn decide_legacy_account(
    tx: &mut Tx<'_>,
    input: &StaffDecision<'_>,
    dry_run: bool,
) -> Result<StaffEffect, StaffDecisionError> {
    if input.character.is_some()
        || !matches!(input.action, StaffAction::Ban { .. } | StaffAction::Unban)
    {
        return Err(StaffDecisionError::Invalid);
    }
    decide_inner(tx, input, true, dry_run).await
}

async fn decide_inner(
    tx: &mut Tx<'_>,
    input: &StaffDecision<'_>,
    legacy_account: bool,
    dry_run: bool,
) -> Result<StaffEffect, StaffDecisionError> {
    if !uuid7(input.operation_id)
        || !uuid7(input.account)
        || input.character.is_some_and(|id| !uuid7(id))
        || input.sanction_id.is_empty()
        || !(1..=MAX_REVISION).contains(&input.sanction_revision)
    {
        return Err(StaffDecisionError::Invalid);
    }
    let id = CommandIdentity {
        operation_id: input.operation_id.into(),
        sanction_stream_id: stream_identity(input.account, input.sanction_id, legacy_account),
    };
    if !lock_decision(tx, &id, true).await? {
        return Err(StaffDecisionError::Busy);
    }
    let protect_staff = matches!(
        input.action,
        StaffAction::Ban { .. } | StaffAction::Namelock { .. }
    );
    let account: Option<String> = sqlx::query_scalar(
        "SELECT target_account
         FROM game_admin_enforcement_target($1::uuid,$2::uuid,$3::text[]::uuid[],$4)",
    )
    .bind(input.account)
    .bind(input.character)
    .bind(input.worlds)
    .bind(protect_staff)
    .fetch_optional(&mut **tx)
    .await?;
    if account.as_deref() != Some(input.account) {
        let account_handoff = input.character.is_none()
            && matches!(input.action, StaffAction::Ban { .. } | StaffAction::Unban)
            && !input.worlds.is_empty();
        if !account_handoff
            || !sqlx::query_scalar::<_, bool>("SELECT game_admin_staff_unseen_account($1::uuid)")
                .bind(input.account)
                .fetch_one(&mut **tx)
                .await?
        {
            return Err(StaffDecisionError::Target);
        }
    }
    if !legacy_account {
        let latest: Option<i64> = sqlx::query_scalar(
            "SELECT decision_revision FROM game_platform_enforcement_streams
             WHERE account_id=$1::uuid AND admin_staff_action IN ('warning','notation','namelock','ban','unban')
             ORDER BY decision_revision DESC LIMIT 1",
        )
        .bind(input.account)
        .fetch_optional(&mut **tx)
        .await?;
        if latest.is_some_and(|revision| revision >= input.sanction_revision) {
            return Err(StaffDecisionError::Stale);
        }
    }
    let current = stream(tx, &id.sanction_stream_id).await?;
    let mut pending = intended(
        input.action,
        input.character.is_some(),
        current.as_ref().map(|prior| prior.profile.as_str()),
    )?;
    if legacy_account {
        pending.action = if matches!(input.action, StaffAction::Unban) {
            "legacy_unban"
        } else {
            "legacy_ban"
        };
    }
    let previous_revision = current.as_ref().map(|prior| prior.revision);
    if let Some(prior) = &current {
        if prior.account != input.account
            || prior.character.as_deref() != input.character
            || prior.profile != pending.profile
            || matches!(
                input.action,
                StaffAction::Warning { .. } | StaffAction::Notation
            )
        {
            return Err(StaffDecisionError::Conflict);
        }
        if prior.revision >= input.sanction_revision {
            return Err(StaffDecisionError::Stale);
        }
        if pending.restricts_character()
            && matches!(prior.state, StreamState::Revoked | StreamState::Expired)
        {
            return Err(StaffDecisionError::Conflict);
        }
    }
    let now: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
        .fetch_one(&mut **tx)
        .await?;
    if now <= 0 {
        return Err(StaffDecisionError::Database(
            DurabilityError::InvalidStoredState,
        ));
    }
    if pending.end.is_some_and(|end| end <= now) {
        return Err(StaffDecisionError::Invalid);
    }
    let sessions = if pending.restricts_character() {
        sqlx::query_as::<_, (String, String)>(
            "SELECT * FROM game_admin_staff_sessions($1::uuid,$2::uuid)",
        )
        .bind(input.account)
        .bind(input.character)
        .fetch_all(&mut **tx)
        .await?
        .into_iter()
        .map(|(game_session_id, generation)| StaffSession {
            game_session_id,
            generation,
        })
        .collect()
    } else {
        Vec::new()
    };
    if !dry_run {
        write(
            tx,
            input,
            &id.sanction_stream_id,
            &pending,
            previous_revision,
            now,
        )
        .await?;
        if pending.restricts_character() {
            let fenced: Vec<String> = sqlx::query_scalar(
                "SELECT game_admin_enforcement_fence($1::uuid,$2,$3::uuid,$4::uuid)",
            )
            .bind(&id.sanction_stream_id)
            .bind(input.sanction_revision)
            .bind(input.account)
            .bind(input.character)
            .fetch_one(&mut **tx)
            .await?;
            if !fenced
                .iter()
                .eq(sessions.iter().map(|session| &session.game_session_id))
            {
                return Err(StaffDecisionError::Database(
                    DurabilityError::InvalidStoredState,
                ));
            }
        }
    }
    Ok(StaffEffect {
        kind: pending.kind,
        stream_id: id.sanction_stream_id,
        previous_revision,
        revision: input.sanction_revision,
        sessions,
    })
}

async fn write(
    tx: &mut Tx<'_>,
    input: &StaffDecision<'_>,
    stream_id: &str,
    decision: &Decision<'_>,
    previous: Option<i64>,
    now: i64,
) -> Result<(), StaffDecisionError> {
    let written = sqlx::query(
        "INSERT INTO game_platform_enforcement_streams (
             sanction_stream_id, decision_revision, profile, account_id, character_id, state,
             effective_at_ms, expires_at_ms, admin_origin, admin_staff_action, staff_warning_text
         ) VALUES ($1::uuid,$2,$3,$4::uuid,$5::uuid,$6,$7,$8,true,$9,$10)
         ON CONFLICT (sanction_stream_id) DO UPDATE SET
             decision_revision=EXCLUDED.decision_revision, state=EXCLUDED.state,
             admin_staff_action=EXCLUDED.admin_staff_action,
             effective_at_ms=CASE WHEN EXCLUDED.state='REVOKED' THEN game_platform_enforcement_streams.effective_at_ms ELSE EXCLUDED.effective_at_ms END,
             expires_at_ms=CASE WHEN EXCLUDED.state='REVOKED' THEN game_platform_enforcement_streams.expires_at_ms ELSE EXCLUDED.expires_at_ms END
         WHERE game_platform_enforcement_streams.decision_revision=$11
           AND game_platform_enforcement_streams.admin_staff_action IS NOT NULL
           AND game_platform_enforcement_streams.profile=EXCLUDED.profile
           AND game_platform_enforcement_streams.account_id=EXCLUDED.account_id
           AND game_platform_enforcement_streams.character_id IS NOT DISTINCT FROM EXCLUDED.character_id",
    )
    .bind(stream_id)
    .bind(input.sanction_revision)
    .bind(decision.profile)
    .bind(input.account)
    .bind(input.character)
    .bind(decision.state)
    .bind(now)
    .bind(decision.end)
    .bind(decision.action)
    .bind(decision.warning)
    .bind(previous)
    .execute(&mut **tx)
    .await?;
    if written.rows_affected() == 1 {
        Ok(())
    } else {
        Err(StaffDecisionError::Conflict)
    }
}
