//! Transactional publication of an already verified, disconnected PostgreSQL candidate.
mod receipts;
mod reconciliation;

pub use receipts::{CUTOVER_RECEIPT_SCHEMA, CutoverBinding, CutoverReceipt, lookup_cutover};
pub use reconciliation::{CutoverNoticeError, publish_reconciled_cutover_notice};

use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use std::{error::Error, fmt};
use tokio::time::{Instant, timeout_at};

#[derive(Debug)]
pub enum CutoverError {
    InvalidInventory,
    InvalidBinding,
    IdempotencyConflict,
    CandidateMissing,
    RequiresQuarantine,
    RetiredNameInUse,
    StalePlan,
    Busy,
    Expired,
    Database(sqlx::Error),
}

impl fmt::Display for CutoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInventory => f.write_str("cutover database inventory is invalid"),
            Self::InvalidBinding => f.write_str("cutover effect binding is invalid"),
            Self::IdempotencyConflict => {
                f.write_str("cutover operation ID already binds another intent")
            }
            Self::CandidateMissing => f.write_str("cutover source or destination is missing"),
            Self::RequiresQuarantine => f.write_str("cutover requires two quarantined databases"),
            Self::RetiredNameInUse => f.write_str("cutover archive name is in use"),
            Self::StalePlan => f.write_str("cutover database identity changed"),
            Self::Busy => f.write_str("cutover owner is busy"),
            Self::Expired => f.write_str("cutover deadline expired"),
            Self::Database(error) => error.fmt(f),
        }
    }
}

impl Error for CutoverError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for CutoverError {
    fn from(error: sqlx::Error) -> Self {
        match error
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref()
        {
            Some("55P03" | "55006" | "40001" | "40P01") => Self::Busy,
            _ => Self::Database(error),
        }
    }
}

/// Names come from the cutover owner's local inventory after artifact verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutoverInventory {
    active: String,
    staged: String,
    retired: String,
}

impl CutoverInventory {
    pub fn new(active: String, staged: String, retired: String) -> Result<Self, CutoverError> {
        let valid = |name: &str| {
            let mut bytes = name.bytes();
            name.len() <= 63
                && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
                && bytes
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
                && !matches!(name, "postgres" | "template0" | "template1")
        };
        if [&active, &staged, &retired]
            .into_iter()
            .any(|name| !valid(name))
            || active == staged
            || active == retired
            || staged == retired
        {
            return Err(CutoverError::InvalidInventory);
        }
        Ok(Self {
            active,
            staged,
            retired,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutoverPlan {
    inventory: CutoverInventory,
    active_oid: i64,
    candidate_oid: i64,
}

impl CutoverPlan {
    pub fn active_oid(&self) -> i64 {
        self.active_oid
    }

    pub fn candidate_oid(&self) -> i64 {
        self.candidate_oid
    }
}

type CatalogRow = (String, i64, bool, bool);

async fn inspect_catalog(
    connection: &mut PgConnection,
    inventory: &CutoverInventory,
) -> Result<Vec<CatalogRow>, CutoverError> {
    let names = [&inventory.active, &inventory.staged, &inventory.retired];
    Ok(sqlx::query_as(
        "SELECT datname::text, oid::bigint, datallowconn, datistemplate
         FROM pg_catalog.pg_database WHERE datname::text = ANY($1)",
    )
    .bind(names.map(String::as_str).as_slice())
    .fetch_all(connection)
    .await?)
}

fn quarantined_oid(rows: &[CatalogRow], name: &str) -> Result<i64, CutoverError> {
    let row = rows
        .iter()
        .find(|row| row.0 == name)
        .ok_or(CutoverError::CandidateMissing)?;
    if row.2 || row.3 {
        return Err(CutoverError::RequiresQuarantine);
    }
    Ok(row.1)
}

async fn read_plan(
    connection: &mut PgConnection,
    inventory: &CutoverInventory,
) -> Result<CutoverPlan, CutoverError> {
    let current: String = sqlx::query_scalar("SELECT current_database()::text")
        .fetch_one(&mut *connection)
        .await?;
    if [&inventory.active, &inventory.staged, &inventory.retired].contains(&&current) {
        return Err(CutoverError::InvalidInventory);
    }
    let rows = inspect_catalog(connection, inventory).await?;
    if rows.iter().any(|row| row.0 == inventory.retired) {
        return Err(CutoverError::RetiredNameInUse);
    }
    Ok(CutoverPlan {
        inventory: inventory.clone(),
        active_oid: quarantined_oid(&rows, &inventory.active)?,
        candidate_oid: quarantined_oid(&rows, &inventory.staged)?,
    })
}

pub async fn preview_cutover(
    control: &PgPool,
    inventory: &CutoverInventory,
    deadline: Instant,
) -> Result<CutoverPlan, CutoverError> {
    if Instant::now() >= deadline {
        return Err(CutoverError::Expired);
    }
    timeout_at(deadline, async {
        let mut connection = control.acquire().await?;
        read_plan(&mut connection, inventory).await
    })
    .await
    .map_err(|_| CutoverError::Expired)?
}

/// Stage the atomic alias switch and leave both databases quarantined.
/// The physical receipt is staged in the same control-store transaction. The
/// caller verifies live maintenance authority and commits. The control database survives
/// either outcome and is the source for receipt lookup after ambiguous delivery.
pub async fn stage_cutover(
    control: &PgPool,
    approved: &CutoverPlan,
    binding: &CutoverBinding,
    deadline: Instant,
) -> Result<StagedCutover, CutoverError> {
    if Instant::now() >= deadline {
        return Err(CutoverError::Expired);
    }
    timeout_at(deadline, async {
        let mut transaction = control.begin().await?;
        // A replay or refusal must release the operation's transaction-scoped
        // advisory lock before it returns: a dropped transaction only queues
        // its rollback, so an immediate retry would otherwise see Busy.
        match stage_locked(&mut transaction, approved, binding, deadline).await {
            Ok(LockedStage::Fresh(receipt)) => Ok(StagedCutover::Prepared {
                transaction,
                receipt,
            }),
            Ok(LockedStage::Replay(receipt)) => {
                transaction.rollback().await?;
                Ok(StagedCutover::Recorded(receipt))
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(error)
            }
        }
    })
    .await
    .map_err(|_| CutoverError::Expired)?
}

enum LockedStage {
    Fresh(CutoverReceipt),
    Replay(CutoverReceipt),
}

async fn stage_locked(
    transaction: &mut PgConnection,
    approved: &CutoverPlan,
    binding: &CutoverBinding,
    deadline: Instant,
) -> Result<LockedStage, CutoverError> {
    let remaining_ms = i64::try_from(
        deadline
            .saturating_duration_since(Instant::now())
            .as_millis(),
    )
    .map_err(|_| CutoverError::Expired)?;
    let effect_deadline: String = sqlx::query_scalar(
        "SELECT (clock_timestamp() + $1::bigint * interval '1 millisecond')::text",
    )
    .bind(remaining_ms)
    .fetch_one(&mut *transaction)
    .await?;
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *transaction)
        .await?;
    receipts::lock_operation(transaction, binding).await?;
    if let Some(receipt) = receipts::read_bound_receipt(transaction, binding).await? {
        return Ok(LockedStage::Replay(receipt));
    }
    let inventory = &approved.inventory;
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("adm-db-cutover:{}", inventory.active))
            .fetch_one(&mut *transaction)
            .await?;
    if !locked {
        return Err(CutoverError::Busy);
    }
    if read_plan(transaction, inventory).await? != *approved {
        return Err(CutoverError::StalePlan);
    }
    // PostgreSQL takes database object locks and refuses rename while a
    // backend remains connected. All names are validated and quoted.
    rename(transaction, &inventory.active, &inventory.retired).await?;
    rename(transaction, &inventory.staged, &inventory.active).await?;
    let rows = inspect_catalog(transaction, inventory).await?;
    if rows.len() != 2
        || quarantined_oid(&rows, &inventory.active)? != approved.candidate_oid
        || quarantined_oid(&rows, &inventory.retired)? != approved.active_oid
    {
        return Err(CutoverError::StalePlan);
    }
    if Instant::now() >= deadline {
        return Err(CutoverError::Expired);
    }
    let receipt =
        receipts::record_receipt(transaction, binding, approved, &effect_deadline).await?;
    if Instant::now() >= deadline {
        return Err(CutoverError::Expired);
    }
    Ok(LockedStage::Fresh(receipt))
}

pub enum StagedCutover {
    Recorded(CutoverReceipt),
    Prepared {
        transaction: Transaction<'static, Postgres>,
        receipt: CutoverReceipt,
    },
}

async fn rename(connection: &mut PgConnection, from: &str, to: &str) -> Result<(), CutoverError> {
    let statement = format!("ALTER DATABASE \"{from}\" RENAME TO \"{to}\"");
    sqlx::query(sqlx::AssertSqlSafe(statement))
        .execute(connection)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_g18_cutover_rejects_unsafe_reserved_and_aliased_database_names() {
        for active in [
            "",
            "postgres",
            "template1",
            "Template",
            "live; drop database game",
            "candidate",
            "retired",
        ] {
            assert!(matches!(
                CutoverInventory::new(active.into(), "candidate".into(), "retired".into()),
                Err(CutoverError::InvalidInventory)
            ));
        }
        assert!(
            CutoverInventory::new("game_live".into(), "candidate_2".into(), "retired_1".into())
                .is_ok()
        );
    }

    #[test]
    fn adm_g18_cutover_quarantine_requires_matching_closed_database() {
        let rows = vec![
            ("active".into(), 10, false, false),
            ("open".into(), 20, true, false),
            ("template".into(), 30, false, true),
        ];
        assert_eq!(quarantined_oid(&rows, "active").ok(), Some(10));
        for name in ["open", "template"] {
            assert!(matches!(
                quarantined_oid(&rows, name),
                Err(CutoverError::RequiresQuarantine)
            ));
        }
        assert!(matches!(
            quarantined_oid(&rows, "missing"),
            Err(CutoverError::CandidateMissing)
        ));
    }
}
