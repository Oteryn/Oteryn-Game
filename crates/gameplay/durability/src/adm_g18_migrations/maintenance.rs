use super::MigrationBatchError;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use tokio::time::{Instant, timeout_at};

/// The maintenance approval is bound to these exact World revisions and bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaintenanceWindow {
    database_id: String,
    window_id: String,
    opens_at: String,
    closes_at: String,
    worlds: Vec<(String, String)>,
    assignment_fence_digest: String,
}

impl MaintenanceWindow {
    pub fn opens_at(&self) -> &str {
        &self.opens_at
    }

    pub fn closes_at(&self) -> &str {
        &self.closes_at
    }

    pub fn worlds(&self) -> &[(String, String)] {
        &self.worlds
    }

    pub fn assignment_fence_digest(&self) -> &str {
        &self.assignment_fence_digest
    }
}

pub async fn preview_maintenance_window(
    pool: &PgPool,
    database: &str,
    window: &str,
    deadline: Instant,
) -> Result<MaintenanceWindow, MigrationBatchError> {
    super::check_deadline(deadline)?;
    timeout_at(deadline, async {
        let mut tx = pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await?;
        read_window(&mut tx, database, window, false).await
    })
    .await
    .map_err(|_| MigrationBatchError::Expired)?
}

pub(super) async fn lock_window(
    tx: &mut Transaction<'static, Postgres>,
    approved: &MaintenanceWindow,
    operation_id: &[u8; 16],
    credential_expires: &str,
    deadline: Instant,
) -> Result<(), MigrationBatchError> {
    super::check_deadline(deadline)?;
    timeout_at(deadline, async {
        let live = lock_and_read(tx, &approved.database_id, &approved.window_id).await?;
        if live != *approved {
            return Err(MigrationBatchError::StalePlan);
        }
        sqlx::query(
            "INSERT INTO admin_g18_migration_window_receipts (operation_id, window_id, closes_at)
             SELECT encode($1, 'hex')::uuid, window_id, LEAST(closes_at, $3::text::timestamptz)
             FROM admin_g18_maintenance_windows WHERE window_id = $2",
        )
        .bind(operation_id.as_slice())
        .bind(&live.window_id)
        .bind(credential_expires)
        .execute(&mut **tx)
        .await?;
        Ok(())
    })
    .await
    .map_err(|_| MigrationBatchError::Expired)?
}

pub(super) async fn lock_and_read(
    tx: &mut Transaction<'static, Postgres>,
    database: &str,
    window: &str,
) -> Result<MaintenanceWindow, MigrationBatchError> {
    // The normal world admission writer takes the session relation first.
    sqlx::query(
        "LOCK TABLE game_durability_reconnect_sessions, admin_world_admission,
                    game_runtime_scope_assignments IN SHARE MODE NOWAIT",
    )
    .execute(&mut **tx)
    .await?;
    read_window(tx, database, window, true).await
}

async fn read_window(
    connection: &mut PgConnection,
    database: &str,
    window: &str,
    hold: bool,
) -> Result<MaintenanceWindow, MigrationBatchError> {
    let window_sql = "SELECT
         to_char(opens_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
         to_char(closes_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
         clock_timestamp() >= opens_at, clock_timestamp() >= closes_at
         FROM admin_g18_maintenance_windows WHERE window_id = $1 AND database_id = $2";
    let (opens_at, closes_at, opened, expired): (String, String, bool, bool) = if hold {
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{window_sql} FOR SHARE NOWAIT"
        )))
    } else {
        sqlx::query_as(window_sql)
    }
    .bind(window)
    .bind(database)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(MigrationBatchError::NotInMaintenance)?;
    if expired {
        return Err(MigrationBatchError::Expired);
    }
    if !opened {
        return Err(MigrationBatchError::NotInMaintenance);
    }

    let busy: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_durability_reconnect_sessions WHERE session_state IN (1, 2))
          OR EXISTS (SELECT FROM game_runtime_scope_assignments x WHERE x.state = 1
                     AND NOT EXISTS (SELECT FROM admin_world_admission w
                                     WHERE w.world_id = x.world_id AND w.state = 'maintenance'))",
    )
    .fetch_one(&mut *connection)
    .await?;
    if busy {
        return Err(MigrationBatchError::NotInMaintenance);
    }
    let worlds: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT world_id::text, revision::text, state = 'maintenance'
         FROM admin_world_admission
         WHERE state = 'maintenance' OR EXISTS (
             SELECT FROM game_runtime_scope_assignments x
             WHERE x.world_id = admin_world_admission.world_id AND x.state = 1
         )
         ORDER BY world_id LIMIT 65",
    )
    .fetch_all(&mut *connection)
    .await?;
    if worlds.len() > 64 || worlds.iter().any(|(_, _, maintenance)| !maintenance) {
        return Err(MigrationBatchError::NotInMaintenance);
    }
    let active_assignments: Vec<String> = sqlx::query_scalar(
        "SELECT jsonb_build_array(encode(scope_key, 'hex'), ownership_generation::text,
                    source_revision::text, holder_node_id::text, holder_registration_revision::text)::text
         FROM game_runtime_scope_assignments WHERE state = 1 ORDER BY scope_key LIMIT 1025",
    )
    .fetch_all(connection)
    .await?;
    if active_assignments.len() > 1024 {
        return Err(MigrationBatchError::NotInMaintenance);
    }
    // scope_key already binds the scope discriminator and typed World and
    // Channel/instance IDs in the assignment owner's canonical representation.
    let mut digest = Sha256::new();
    for assignment in active_assignments {
        digest.update(assignment.as_bytes());
        digest.update(b"\n");
    }
    Ok(MaintenanceWindow {
        database_id: database.to_owned(),
        window_id: window.to_owned(),
        opens_at,
        closes_at,
        assignment_fence_digest: super::lower_hex(&digest.finalize()),
        worlds: worlds
            .into_iter()
            .map(|(world, revision, _)| (world, revision))
            .collect(),
    })
}
