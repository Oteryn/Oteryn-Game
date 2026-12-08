//! Preview and stage the pinned schema batch for the ADM migration owner.
mod maintenance;

pub use maintenance::{MaintenanceWindow, preview_maintenance_window};

use crate::GAME_MIGRATOR;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{
    PgConnection, PgPool, Postgres, Transaction,
    migrate::{Migrate, MigrateError, Migration},
};
use std::fmt::Write;
use std::{collections::BTreeSet, error::Error, fmt};
use tokio::time::{Instant, timeout_at};

#[derive(Debug)]
pub enum MigrationBatchError {
    Expired,
    Busy,
    LedgerMismatch,
    NotInMaintenance,
    StalePlan,
    NonTransactional,
    Database(MigrateError),
}

impl fmt::Display for MigrationBatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expired => f.write_str("migration batch deadline expired"),
            Self::Busy => f.write_str("migration owner lock is busy"),
            Self::LedgerMismatch => f.write_str("applied ledger does not match pinned migrations"),
            Self::NotInMaintenance => {
                f.write_str("database maintenance window or admission fence is absent")
            }
            Self::StalePlan => f.write_str("pending migration plan changed"),
            Self::NonTransactional => {
                f.write_str("pending migration requires an independent commit")
            }
            Self::Database(error) => error.fmt(f),
        }
    }
}

impl Error for MigrationBatchError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for MigrationBatchError {
    fn from(error: sqlx::Error) -> Self {
        MigrateError::from(error).into()
    }
}

impl From<MigrateError> for MigrationBatchError {
    fn from(error: MigrateError) -> Self {
        let database = match &error {
            MigrateError::Execute(error) | MigrateError::ExecuteMigration(error, _) => {
                error.as_database_error()
            }
            _ => None,
        };
        match database
            .and_then(sqlx::error::DatabaseError::code)
            .as_deref()
        {
            Some("55P03") => Self::Busy,
            Some("42P01") if matches!(error, MigrateError::Execute(_)) => Self::LedgerMismatch,
            _ => Self::Database(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingMigration {
    version: i64,
    checksum: Vec<u8>,
}

impl PendingMigration {
    pub fn version(&self) -> i64 {
        self.version
    }

    pub fn checksum(&self) -> &[u8] {
        &self.checksum
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationPlan {
    applied_head: Option<i64>,
    pending: Vec<PendingMigration>,
}

impl MigrationPlan {
    pub fn applied_head(&self) -> Option<i64> {
        self.applied_head
    }

    pub fn pending(&self) -> &[PendingMigration] {
        &self.pending
    }

    /// SHA-256 of the canonical wire plan, with version and checksum encoded
    /// as strings in ascending version order.
    pub fn digest(&self) -> Result<[u8; 32], serde_json::Error> {
        #[derive(Serialize)]
        struct Entry {
            checksum: String,
            version: String,
        }

        let rows: Vec<_> = self
            .pending
            .iter()
            .map(|migration| Entry {
                checksum: lower_hex(migration.checksum()),
                version: migration.version().to_string(),
            })
            .collect();
        Ok(Sha256::digest(serde_json::to_vec(&rows)?).into())
    }
}

fn lower_hex(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

/// Inspect the current schema without blocking the migration owner or executing DDL.
pub async fn pending_migrations(
    pool: &PgPool,
    deadline: Instant,
) -> Result<MigrationPlan, MigrationBatchError> {
    check_deadline(deadline)?;
    timeout_at(deadline, async {
        let mut connection = pool.acquire().await?;
        read_plan(&mut connection).await
    })
    .await
    .map_err(|_| MigrationBatchError::Expired)?
}

/// The SQLx migration lock and the outer transaction share this dedicated checkout.
pub struct MigrationBatch {
    transaction: Transaction<'static, Postgres>,
    plan: MigrationPlan,
    deadline: Instant,
}

impl MigrationBatch {
    pub async fn begin(pool: &PgPool, deadline: Instant) -> Result<Self, MigrationBatchError> {
        check_deadline(deadline)?;
        timeout_at(deadline, async {
            let mut connection = pool.acquire().await?;
            // SQLx's migration lock is session scoped, including when acquired
            // inside a transaction. Never return that session to the pool.
            connection.close_on_drop();
            let mut transaction = Transaction::<Postgres>::begin(connection, None).await?;
            sqlx::query("SET LOCAL lock_timeout = '100ms'")
                .execute(&mut *transaction)
                .await?;
            transaction.lock().await?;
            sqlx::query("LOCK TABLE public._sqlx_migrations IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *transaction)
                .await?;
            // Match the existing public ledger location and make it the creation
            // schema even if the migration login has a same-named schema.
            sqlx::query("SET LOCAL search_path = public")
                .execute(&mut *transaction)
                .await?;
            let plan = read_plan(&mut transaction).await?;
            Ok(Self {
                transaction,
                plan,
                deadline,
            })
        })
        .await
        .map_err(|_| MigrationBatchError::Expired)?
    }

    pub fn plan(&self) -> &MigrationPlan {
        &self.plan
    }

    pub async fn observe_maintenance(
        &mut self,
        database: &str,
        window: &str,
    ) -> Result<MaintenanceWindow, MigrationBatchError> {
        check_deadline(self.deadline)?;
        timeout_at(
            self.deadline,
            maintenance::lock_and_read(&mut self.transaction, database, window),
        )
        .await
        .map_err(|_| MigrationBatchError::Expired)?
    }

    /// Return the locked transaction for an authorized preview with no DDL.
    pub fn into_preview_transaction(self) -> Transaction<'static, Postgres> {
        self.transaction
    }

    /// Hold operation-owned maintenance fences in the same transaction as DDL.
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.transaction
    }

    /// Stage the maintenance fence and its commit-time expiry check.
    pub async fn lock_maintenance(
        &mut self,
        approved: &MaintenanceWindow,
        operation_id: &[u8; 16],
        credential_expires: &str,
    ) -> Result<(), MigrationBatchError> {
        maintenance::lock_window(
            &mut self.transaction,
            approved,
            operation_id,
            credential_expires,
            self.deadline,
        )
        .await
    }

    /// Apply only the approved plan. The ADM owner adds its receipt and makes
    /// the commit decision on the returned transaction.
    pub async fn stage(
        mut self,
        approved: &MigrationPlan,
    ) -> Result<Transaction<'static, Postgres>, MigrationBatchError> {
        check_deadline(self.deadline)?;
        if self.plan != *approved {
            return Err(MigrationBatchError::StalePlan);
        }
        timeout_at(self.deadline, async {
            let migrations = pinned_migrations();
            for expected in self.plan.pending {
                let index = migrations
                    .binary_search_by_key(&expected.version, |migration| migration.version)
                    .map_err(|_| MigrationBatchError::StalePlan)?;
                self.transaction
                    .apply("public._sqlx_migrations", migrations[index])
                    .await?;
            }
            if !read_plan(&mut self.transaction).await?.pending.is_empty() {
                return Err(MigrationBatchError::LedgerMismatch);
            }
            check_deadline(self.deadline)?;
            Ok(self.transaction)
        })
        .await
        .map_err(|_| MigrationBatchError::Expired)?
    }
}

fn check_deadline(deadline: Instant) -> Result<(), MigrationBatchError> {
    if Instant::now() >= deadline {
        return Err(MigrationBatchError::Expired);
    }
    Ok(())
}

fn pinned_migrations() -> Vec<&'static Migration> {
    GAME_MIGRATOR
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .collect()
}

async fn read_plan(connection: &mut PgConnection) -> Result<MigrationPlan, MigrationBatchError> {
    let migrations = pinned_migrations();
    let versions: Vec<_> = migrations
        .iter()
        .map(|migration| migration.version)
        .collect();
    let checksum_lengths = migrations
        .iter()
        .map(|migration| i64::try_from(migration.checksum.len()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| MigrationBatchError::LedgerMismatch)?;
    let limit = i64::try_from(migrations.len())
        .map_err(|_| MigrationBatchError::LedgerMismatch)?
        .saturating_add(1);
    let rows = sqlx::query_as::<_, (i64, bool, Option<Vec<u8>>)>(
        "SELECT m.version, m.success,
                CASE WHEN octet_length(m.checksum)::bigint = p.checksum_len THEN m.checksum END
         FROM public._sqlx_migrations AS m
         LEFT JOIN unnest($1::bigint[], $2::bigint[]) AS p(version, checksum_len) USING (version)
         ORDER BY m.version
         LIMIT $3",
    )
    .bind(versions)
    .bind(checksum_lengths)
    .bind(limit)
    .fetch_all(connection)
    .await?;
    plan_from_ledger(&migrations, rows)
}

fn plan_from_ledger(
    migrations: &[&Migration],
    rows: Vec<(i64, bool, Option<Vec<u8>>)>,
) -> Result<MigrationPlan, MigrationBatchError> {
    let mut applied = BTreeSet::new();
    for (version, success, checksum) in rows {
        let index = migrations
            .binary_search_by_key(&version, |migration| migration.version)
            .map_err(|_| MigrationBatchError::LedgerMismatch)?;
        if !success
            || checksum.as_deref() != Some(migrations[index].checksum.as_ref())
            || !applied.insert(version)
        {
            return Err(MigrationBatchError::LedgerMismatch);
        }
    }
    let pending = migrations
        .iter()
        .filter(|migration| !applied.contains(&migration.version))
        .map(|migration| {
            if migration.no_tx {
                return Err(MigrationBatchError::NonTransactional);
            }
            Ok(PendingMigration {
                version: migration.version,
                checksum: migration.checksum.to_vec(),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(MigrationPlan {
        applied_head: applied.last().copied(),
        pending,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_g18_migration_plan_orders_missing_pinned_versions_and_retains_checksums()
    -> Result<(), MigrationBatchError> {
        let migrations = pinned_migrations();
        let first = migrations[0];
        let next = migrations[1];
        let plan = plan_from_ledger(
            &migrations[..2],
            vec![(next.version, true, Some(next.checksum.to_vec()))],
        )?;
        assert_eq!(plan.applied_head(), Some(next.version));
        assert_eq!(plan.pending().len(), 1);
        assert_eq!(plan.pending()[0].version(), first.version);
        assert_eq!(plan.pending()[0].checksum(), first.checksum.as_ref());
        Ok(())
    }

    #[test]
    fn adm_g18_migration_digest_binds_version_and_checksum() -> Result<(), serde_json::Error> {
        let plan = MigrationPlan {
            applied_head: None,
            pending: vec![PendingMigration {
                version: 42,
                checksum: vec![0x0c, 0xab],
            }],
        };
        let expected: [u8; 32] = Sha256::digest(br#"[{"checksum":"0cab","version":"42"}]"#).into();
        assert_eq!(plan.digest()?, expected);
        Ok(())
    }

    #[test]
    fn adm_g18_migration_plan_rejects_unpinned_dirty_and_changed_history() {
        let migrations = pinned_migrations();
        let first = migrations[0];
        for row in [
            (i64::MAX, true, Some(first.checksum.to_vec())),
            (first.version, false, Some(first.checksum.to_vec())),
            (first.version, true, Some(vec![0])),
            (first.version, true, None),
        ] {
            assert!(matches!(
                plan_from_ledger(&migrations, vec![row]),
                Err(MigrationBatchError::LedgerMismatch)
            ));
        }
    }

    #[test]
    fn adm_g18_migration_plan_refuses_nontransactional_pending_sql() {
        let mut migration = pinned_migrations()[0].clone();
        migration.no_tx = true;
        assert!(matches!(
            plan_from_ledger(&[&migration], Vec::new()),
            Err(MigrationBatchError::NonTransactional)
        ));
    }
}
