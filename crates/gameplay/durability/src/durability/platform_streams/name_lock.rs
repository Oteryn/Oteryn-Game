//! Character name locks decided by Platform (`OTERYN_GAME_NAME_LOCK_STREAM_V1`, migration 5305).
//! One page, its cursor and the end of every newly locked live session commit together. Login and
//! Character Services read the stored locks through [`super::enforcement::namelock`].
use super::*;

/// One name lock decision revision, already checked against the wire shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameLock {
    pub sanction_stream_id: [u8; 16],
    pub character_id: [u8; 16],
    pub decision_revision: i64,
    /// `false` is a lifted lock.
    pub active: bool,
    pub reason_code: u16,
    /// `None` is a permanent lock.
    pub expires_at_ms: Option<i64>,
}

const CONFLICT: i16 = 4;

pub(super) async fn apply_page(
    root: &DurabilityRoot,
    after: Option<String>,
    items: Vec<NameLock>,
    next: Option<String>,
) -> Result<PageOutcome, DurabilityError> {
    root.issue_semantic_pass_in_turn()
        .await?
        .run(move |holder, deadline| {
            Box::pin(async move {
                let _change = super::super::owner_watch::EnforcementChange::begin();
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                // An admission proves the absence of a lock under the same relation locks.
                super::super::db::lock_admission_relations(&mut tx).await?;
                let stream = PlatformStream::NameLocks.key();
                let stored: Option<String> = sqlx::query_scalar(CURSOR_SQL)
                    .bind(stream)
                    .fetch_one(&mut *tx)
                    .await?;
                if stored != after {
                    return Ok(PageOutcome::Superseded);
                }
                let mut counts = PageCounts::default();
                let mut conflicts = 0u32;
                for item in &items {
                    let outcome: i16 = sqlx::query_scalar(
                        "SELECT game_platform_name_lock_accept(encode($1,'hex')::uuid, \
                           encode($2,'hex')::uuid,$3,$4,$5,$6)",
                    )
                    .bind(item.sanction_stream_id.as_slice())
                    .bind(item.character_id.as_slice())
                    .bind(item.decision_revision)
                    .bind(item.active)
                    .bind(i32::from(item.reason_code))
                    .bind(item.expires_at_ms)
                    .fetch_one(&mut *tx)
                    .await?;
                    if outcome == CONFLICT {
                        conflicts = conflicts.saturating_add(1);
                    } else {
                        counts.count(outcome)?;
                    }
                }
                sqlx::query(ADVANCE_SQL)
                    .bind(stream)
                    .bind(next.as_deref())
                    .execute(&mut *tx)
                    .await?;
                commit_semantic_transaction(tx, deadline).await?;
                Ok(PageOutcome::NameLocksCommitted { counts, conflicts })
            })
        })
        .await
}

impl DurabilityRoot {
    /// Platform no longer knows the cursor `after`: the next read starts again from the
    /// beginning. A cursor that moved meanwhile stays.
    pub async fn restart_name_lock_stream(&self, after: String) -> Result<(), DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    sqlx::query(
                        "UPDATE game_platform_stream_cursors SET replay_from_start=true \
                         WHERE stream=$1 AND stream_cursor=$2",
                    )
                    .bind(PlatformStream::NameLocks.key())
                    .bind(after)
                    .execute(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await
                })
            })
            .await
    }
}
