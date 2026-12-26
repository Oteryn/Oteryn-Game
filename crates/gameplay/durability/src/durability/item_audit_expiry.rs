//! Deletes the audit events of finished items after their 90 days (migration 5272).
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::db::{begin_background_sensitive_transaction, commit_semantic_transaction};
use super::{DurabilityError, DurabilityRoot};
use sqlx::Row;

/// The most events that one transaction looks at.
pub const ITEM_AUDIT_BATCH_MAX: u16 = 256;

/// [`DurabilityRoot::item_audit_waiting`] counts no further than this.
pub const ITEM_AUDIT_WAITING_MAX: u32 = 100_000;

/// The last event that a pass has looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemAuditCursor {
    expires_at: i64,
    event_id: String,
}

/// What one batch did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemAuditExpired {
    pub looked_at: u64,
    pub deleted: u64,
    /// Where the next batch goes on; `None` after the last expired event.
    pub next: Option<ItemAuditCursor>,
}

/// The expired events that a pass has not looked at yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemAuditWaiting {
    pub events: u64,
    /// How long ago the oldest of them expired; zero without one.
    pub oldest_ms: u64,
}

impl DurabilityRoot {
    /// Look at the next `limit` expired events after `after` and delete those that may go. On a
    /// busy holder it fails with [`DurabilityError::is_holder_unavailable`] and did nothing.
    pub async fn expire_item_audit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        after: Option<ItemAuditCursor>,
        limit: u16,
    ) -> Result<ItemAuditExpired, DurabilityError> {
        if limit == 0 || limit > ITEM_AUDIT_BATCH_MAX {
            return Err(DurabilityError::Unavailable);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_background_sensitive_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let row = sqlx::query(
                        "SELECT looked_at, deleted, last_expires, last_event::text \
                           FROM game_item_expire_audit($1, $2::text::uuid, $3)",
                    )
                    .bind(after.as_ref().map(|after| after.expires_at))
                    .bind(after.as_ref().map(|after| after.event_id.as_str()))
                    .bind(i32::from(limit))
                    .fetch_one(&mut *tx)
                    .await?;
                    let looked_at = count(row.try_get("looked_at")?)?;
                    let next = if looked_at < u64::from(limit) {
                        None
                    } else {
                        Some(ItemAuditCursor {
                            expires_at: row.try_get("last_expires")?,
                            event_id: row.try_get("last_event")?,
                        })
                    };
                    let expired = ItemAuditExpired {
                        looked_at,
                        deleted: count(row.try_get("deleted")?)?,
                        next,
                    };
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(expired)
                })
            })
            .await
    }

    /// How many expired events come after `after`, at most [`ITEM_AUDIT_WAITING_MAX`].
    pub async fn item_audit_waiting(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        after: Option<ItemAuditCursor>,
    ) -> Result<ItemAuditWaiting, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                let row = sqlx::query(
                    "WITH clock(now) AS MATERIALIZED ( \
                         SELECT floor(extract(epoch FROM statement_timestamp()) * 1000)::bigint) \
                     SELECT count(*) AS events, \
                            COALESCE((SELECT now FROM clock) - min(w.expires_at), 0) AS oldest_ms \
                       FROM (SELECT a.expires_at FROM game_item_audit_outbox a \
                              WHERE a.expires_at <= (SELECT now FROM clock) \
                                AND (a.expires_at, a.event_id) \
                                    > (COALESCE($1::bigint, -1), COALESCE($2::text::uuid, \
                                       '00000000-0000-0000-0000-000000000000'::uuid)) \
                              ORDER BY a.expires_at, a.event_id LIMIT $3) w",
                )
                .bind(after.as_ref().map(|after| after.expires_at))
                .bind(after.as_ref().map(|after| after.event_id.as_str()))
                .bind(i64::from(ITEM_AUDIT_WAITING_MAX))
                .fetch_one(&mut **tx)
                .await?;
                Ok(ItemAuditWaiting {
                    events: count(row.try_get("events")?)?,
                    oldest_ms: count(row.try_get("oldest_ms")?)?,
                })
            })
        })
        .await
    }
}

fn count(value: i64) -> Result<u64, DurabilityError> {
    u64::try_from(value).map_err(|_| DurabilityError::InvalidStoredState)
}
