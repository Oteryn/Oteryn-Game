//! Durable revocation projection. Admission's relation fence serializes capture with admission.
use super::*;
use sqlx::Row;

/// The v1 cursor is a canonical positive PostgreSQL BIGINT.
pub fn security_revocation_cursor_position(cursor: &str) -> Option<i64> {
    let digits = cursor.strip_prefix("v1:")?;
    let position = digits.parse::<i64>().ok()?;
    (position > 0 && position.to_string() == digits).then_some(position)
}

/// Whether a page follows the committed cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PagePositions {
    Contiguous,
    /// Not a page of the v1 profile: cursor form, page size or an empty page with a cursor.
    Invalid,
    Gap(SecurityRevocationGap),
}

/// Platform assigns positions from a transactional counter, so `count` records after `after`
/// end at exactly `after + count`. Any other end hides or repeats a committed revocation.
fn page_positions(after: Option<&str>, next: Option<&str>, count: usize) -> PagePositions {
    let after = match after.map(security_revocation_cursor_position) {
        Some(None) => return PagePositions::Invalid,
        Some(Some(position)) => position,
        None => 0,
    };
    let next = match (count, next) {
        (0, None) => return PagePositions::Contiguous,
        (1..=500, Some(cursor)) => security_revocation_cursor_position(cursor),
        _ => None,
    };
    let (Some(received), Some(expected)) = (next, after.checked_add(count as i64)) else {
        return PagePositions::Invalid;
    };
    if received == expected {
        PagePositions::Contiguous
    } else {
        PagePositions::Gap(SecurityRevocationGap {
            after,
            expected,
            received,
        })
    }
}

/// Whether Game committed exactly this record. Receipts are immutable and never removed.
pub(super) async fn receipted(
    root: &DurabilityRoot,
    item: SecurityRevocation,
) -> Result<bool, DurabilityError> {
    root.issue_semantic_pass_in_turn().await?
        .run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                let known = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_security_revocations WHERE revocation_id=encode($1,'hex')::uuid AND account_id=encode($2,'hex')::uuid AND native_security_generation=$3 AND cause=$4 AND effective_at_ms=$5)")
                    .bind(item.revocation_id.as_slice())
                    .bind(item.account_id.as_slice())
                    .bind(item.native_security_generation)
                    .bind(item.cause)
                    .bind(item.effective_at_ms)
                    .fetch_one(&mut *tx)
                    .await?;
                commit_semantic_read(tx, deadline).await?;
                Ok(known)
            })
        })
        .await
}

/// Last committed poll for this Game store. Times use the Game database clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityRevocationAck {
    pub cursor: Option<String>,
    pub page: i64,
    pub read_at_ms: i64,
    pub applied: i32,
    pub replayed: i32,
    pub oldest_effective_at_ms: Option<i64>,
}

impl SecurityRevocationAck {
    pub fn caught_up(&self) -> bool {
        self.applied == 0 && self.replayed == 0
    }

    pub fn lag_ms(&self) -> Option<i64> {
        self.oldest_effective_at_ms
            .map(|effective| self.read_at_ms.saturating_sub(effective).max(0))
    }
}

pub(super) async fn apply_page(
    root: &DurabilityRoot,
    after: Option<String>,
    items: Vec<SecurityRevocation>,
    next: Option<String>,
) -> Result<PageOutcome, DurabilityError> {
    match page_positions(after.as_deref(), next.as_deref(), items.len()) {
        PagePositions::Contiguous => {}
        PagePositions::Invalid => return Ok(PageOutcome::InvalidSecurityRevocationPage),
        PagePositions::Gap(gap) => return Ok(PageOutcome::SecurityRevocationGap(gap)),
    }

    let Ok(pass) = root.issue_semantic_pass_in_turn().await else {
        return Ok(PageOutcome::SecurityRevocationNotIssued);
    };
    pass.run_before_pool_return(&mut (), move |holder, deadline, _| {
            Box::pin(async move {
                let _change = super::super::owner_watch::EnforcementChange::begin();
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                super::super::db::lock_admission_relations(&mut tx).await?;
                let stored: Option<String> = sqlx::query_scalar(CURSOR_SQL)
                    .bind(PlatformStream::SecurityRevocations.key())
                    .fetch_one(&mut *tx)
                    .await?;
                if stored != after {
                    return Ok(PageOutcome::Superseded);
                }

                let mut applied = 0;
                let mut replayed = 0;
                let mut oldest = None;
                for item in &items {
                    match apply(&mut tx, item).await? {
                        RecordOutcome::Applied => {
                            applied += 1;
                            let effective = item.effective_at_ms;
                            oldest = Some(oldest.map_or(effective, |previous: i64| previous.min(effective)));
                        }
                        RecordOutcome::Replayed => replayed += 1,
                        RecordOutcome::Conflict => return Ok(PageOutcome::SecurityRevocationConflict),
                    }
                }

                let ack = sqlx::query_as::<_, (Option<String>, i64, i64)>(
                    "UPDATE game_platform_stream_cursors
                     SET stream_cursor=COALESCE($1,stream_cursor), pages=pages+1,
                         advanced_at=clock_timestamp(), revocation_applied=$2,
                         revocation_replayed=$3, revocation_oldest_effective_at_ms=$4
                     WHERE stream=$5
                     RETURNING stream_cursor, pages, floor(extract(epoch FROM advanced_at)*1000)::bigint",
                )
                .bind(next.as_deref())
                .bind(applied)
                .bind(replayed)
                .bind(oldest)
                .bind(PlatformStream::SecurityRevocations.key())
                .fetch_one(&mut *tx)
                .await?;
                commit_semantic_transaction(tx, deadline).await?;
                Ok(PageOutcome::SecurityRevocationsCommitted(SecurityRevocationAck {
                    cursor: ack.0,
                    page: ack.1,
                    read_at_ms: ack.2,
                    applied,
                    replayed,
                    oldest_effective_at_ms: oldest,
                }))
            })
        })
        .await
        .finish_receipted_write()
        .await
}

enum RecordOutcome {
    Applied,
    Replayed,
    Conflict,
}

async fn apply(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item: &SecurityRevocation,
) -> Result<RecordOutcome, DurabilityError> {
    if item.native_security_generation <= 0
        || !(1..=4).contains(&item.cause)
        || item.effective_at_ms <= 0
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    let inserted = sqlx::query("INSERT INTO game_security_revocations(revocation_id,account_id,native_security_generation,cause,effective_at_ms) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5) ON CONFLICT DO NOTHING")
        .bind(item.revocation_id.as_slice()).bind(item.account_id.as_slice()).bind(item.native_security_generation).bind(item.cause).bind(item.effective_at_ms).execute(&mut **tx).await?;
    if inserted.rows_affected() == 0 {
        let same: bool = sqlx::query_scalar("SELECT account_id=encode($2,'hex')::uuid AND native_security_generation=$3 AND cause=$4 AND effective_at_ms=$5 FROM game_security_revocations WHERE revocation_id=encode($1,'hex')::uuid")
            .bind(item.revocation_id.as_slice()).bind(item.account_id.as_slice()).bind(item.native_security_generation).bind(item.cause).bind(item.effective_at_ms).fetch_one(&mut **tx).await?;
        return Ok(if same {
            RecordOutcome::Replayed
        } else {
            RecordOutcome::Conflict
        });
    }
    let prior: Option<i64> = sqlx::query_scalar("SELECT native_security_generation FROM game_security_revocation_floors WHERE account_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(item.account_id.as_slice()).fetch_optional(&mut **tx).await?;
    if prior.is_some_and(|generation| generation > item.native_security_generation) {
        return Err(DurabilityError::InvalidStoredState);
    }
    sqlx::query("INSERT INTO game_security_revocation_floors(account_id,native_security_generation) VALUES(encode($1,'hex')::uuid,$2) ON CONFLICT(account_id) DO UPDATE SET native_security_generation=GREATEST(game_security_revocation_floors.native_security_generation,EXCLUDED.native_security_generation)")
        .bind(item.account_id.as_slice()).bind(item.native_security_generation).execute(&mut **tx).await?;
    // The canonical partial unique index permits at most one nonterminal session per account.
    let rows = sqlx::query("SELECT s.game_session_id::text,s.admission_security_generation::text AS generation,r.operation_json,(SELECT a.record_json FROM game_durability_reconnect_attempts a WHERE a.game_session_id=s.game_session_id ORDER BY a.control_loss_epoch DESC,a.reconnect_attempt_ref DESC LIMIT 1) AS record_json FROM game_durability_reconnect_sessions s LEFT JOIN game_durability_fresh_admission_receipts r ON r.replay_key=COALESCE(s.initial_fresh_replay_key,s.fresh_replay_key) WHERE s.account_id=encode($1,'hex')::uuid AND s.session_state IN(1,2) ORDER BY s.game_session_id LIMIT 2 FOR UPDATE OF s")
        .bind(item.account_id.as_slice()).fetch_all(&mut **tx).await?;
    if rows.len() > 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    for row in rows {
        let generation = admission_generation(&row)?;
        let revoked = generation
            .is_none_or(|g| u128::from(g) < item.native_security_generation as u128)
            || (item.cause == 3
                && account_ban_covers_grant(admission_issued_at(&row)?, item.effective_at_ms));
        sqlx::query("UPDATE game_durability_reconnect_sessions SET admission_security_generation=$2::text::numeric,security_revoked=security_revoked OR $3 WHERE game_session_id=$1::text::uuid")
            .bind(row.try_get::<String,_>("game_session_id")?).bind(generation.map(|g| g.to_string())).bind(revoked).execute(&mut **tx).await?;
    }
    Ok(RecordOutcome::Applied)
}

/// A Platform account ban leaves the native generation unchanged. Its
/// publication time fences immutable grants issued before it. New grants
/// issued after a lift can carry that same generation.
pub(in crate::durability) fn account_ban_covers_grant(
    issued_at: Option<i64>,
    banned_at_ms: i64,
) -> bool {
    issued_at.is_none_or(|issued_at| i128::from(issued_at) * 1000 <= i128::from(banned_at_ms))
}

fn admission_issued_at(row: &sqlx::postgres::PgRow) -> Result<Option<i64>, DurabilityError> {
    row.try_get::<Option<String>, _>("operation_json")?
        .map(|encoded| {
            super::super::fresh_admission::decode_operation(
                &encoded,
                super::super::MAX_FRESH_OPERATION_BYTES,
            )
            .map(|operation| operation.authorization.credential_times.0)
        })
        .transpose()
}

#[cfg(test)]
#[test]
fn page_ends_at_the_position_its_record_count_requires() {
    for (after, next, count) in [
        (None, None, 0),
        (Some("v1:3"), None, 0),
        (None, Some("v1:1"), 1),
        (None, Some("v1:500"), 500),
        (Some("v1:2"), Some("v1:3"), 1),
        (Some("v1:2"), Some("v1:5"), 3),
    ] {
        assert_eq!(
            page_positions(after, next, count),
            PagePositions::Contiguous,
            "{after:?} {next:?} {count}"
        );
    }
    for (after, next, count, gap) in [
        (None, "v1:2", 1, (0, 1, 2)),
        (Some("v1:2"), "v1:4", 1, (2, 3, 4)),
        (Some("v1:2"), "v1:3", 2, (2, 4, 3)),
        (Some("v1:2"), "v1:2", 1, (2, 3, 2)),
        (Some("v1:9"), "v1:4", 1, (9, 10, 4)),
    ] {
        let (after_position, expected, received) = gap;
        assert_eq!(
            page_positions(after, Some(next), count),
            PagePositions::Gap(SecurityRevocationGap {
                after: after_position,
                expected,
                received
            })
        );
    }
    for (after, next, count) in [
        (Some("v1:02"), None, 0),
        (Some("v1:2"), Some("v1:3"), 0),
        (Some("v1:2"), None, 1),
        (Some("v1:2"), Some("v1:0"), 1),
        (None, Some("v1:501"), 501),
        (Some("v1:9223372036854775807"), Some("v1:1"), 1),
    ] {
        assert_eq!(page_positions(after, next, count), PagePositions::Invalid);
    }
}

#[cfg(test)]
#[test]
fn account_ban_fences_same_generation_preban_grants_only() {
    assert!(account_ban_covers_grant(None, 19_001));
    assert!(account_ban_covers_grant(Some(18), 19_001));
    assert!(account_ban_covers_grant(Some(19), 19_001));
    assert!(!account_ban_covers_grant(Some(20), 19_001));
}

/// `None` when the session carries no admission-generation evidence (a session written before
/// this consumer existed, or a successor of one). Such a session cannot prove it is newer than
/// any streamed generation, so `apply` revokes it (fail closed) and successors inherit `None`.
fn admission_generation(row: &sqlx::postgres::PgRow) -> Result<Option<u64>, DurabilityError> {
    Ok(
        if let Some(generation) = row.try_get::<Option<String>, _>("generation")? {
            Some(
                generation
                    .parse::<u64>()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
            )
        } else if let Some(encoded) = row.try_get::<Option<String>, _>("operation_json")? {
            Some(
                super::super::fresh_admission::decode_operation(
                    &encoded,
                    super::super::MAX_FRESH_OPERATION_BYTES,
                )?
                .authorization
                .signed_security_generation,
            )
        } else if let Some(encoded) = row.try_get::<Option<String>, _>("record_json")? {
            let record: serde_json::Value =
                serde_json::from_str(&encoded).map_err(|_| DurabilityError::InvalidStoredState)?;
            Some(
                record["compatibility"]["account_security_generation"]
                    .as_u64()
                    .filter(|g| *g > 0)
                    .ok_or(DurabilityError::InvalidStoredState)?,
            )
        } else {
            None
        },
    )
}

pub(super) async fn lineage(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: crate::foundation::GameSessionId,
) -> Result<(Option<u64>, bool), DurabilityError> {
    let row = sqlx::query("SELECT s.admission_security_generation::text AS generation,game_security_session_revoked(s.game_session_id) AS revoked,r.operation_json,(SELECT a.record_json FROM game_durability_reconnect_attempts a WHERE a.game_session_id=s.game_session_id ORDER BY a.control_loss_epoch DESC,a.reconnect_attempt_ref DESC LIMIT 1) AS record_json FROM game_durability_reconnect_sessions s LEFT JOIN game_durability_fresh_admission_receipts r ON r.replay_key=COALESCE(s.initial_fresh_replay_key,s.fresh_replay_key) WHERE s.game_session_id=encode($1,'hex')::uuid FOR UPDATE OF s")
        .bind(session.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    Ok((admission_generation(&row)?, row.try_get("revoked")?))
}
