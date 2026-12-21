//! Database evidence and fences for a host transition (migration 5200).

use super::readiness::RuntimeTarget;
use oteryn_admin_contracts::{HostError, HostHash};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

/// A runtime drain and save receipt that is current for the installed launch.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DrainEvidence {
    pub receipt_digest: HostHash,
    pub node_id: Uuid,
    pub registration_revision: String,
    pub ownership_generation: String,
    pub admission_revision: Uuid,
    pub saved_revision: Uuid,
}

async fn resolve(
    target: &RuntimeTarget,
    digest: &HostHash,
    lock: bool,
    connection: &mut sqlx::PgConnection,
) -> Result<Option<DrainEvidence>, sqlx::Error> {
    let row: Option<(Uuid, String, String, Uuid, Uuid)> = sqlx::query_as(
        "SELECT node_id, registration_revision, ownership_generation, admission_revision, saved_revision
         FROM admin_read.host_drain_evidence($1, $2, $3, $4, $5)",
    )
    .bind(target.binding())
    .bind(target.world())
    .bind(target.channel())
    .bind(digest.as_str())
    .bind(lock)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(
        |(
            node_id,
            registration_revision,
            ownership_generation,
            admission_revision,
            saved_revision,
        )| {
            DrainEvidence {
                receipt_digest: digest.clone(),
                node_id,
                registration_revision,
                ownership_generation,
                admission_revision,
                saved_revision,
            }
        },
    ))
}

pub(super) async fn drain(
    target: &RuntimeTarget,
    pool: &PgPool,
    digest: &HostHash,
    deadline: Instant,
) -> Result<Option<DrainEvidence>, ()> {
    timeout_at(deadline, async {
        resolve(target, digest, false, &mut *pool.acquire().await?).await
    })
    .await
    .map_err(|_| ())?
    .map_err(|_| ())
}

/// Hold World admission closed and the host assignment unchanged for the
/// lifetime of the returned transaction. `None` means the evidence changed.
pub(super) async fn fence(
    target: &RuntimeTarget,
    pool: &PgPool,
    expected: &DrainEvidence,
    deadline: Instant,
) -> Result<Option<Transaction<'static, Postgres>>, ()> {
    timeout_at(deadline, async {
        let mut tx = pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE")
            .await?;
        let current = resolve(target, &expected.receipt_digest, true, &mut tx).await?;
        Ok::<_, sqlx::Error>((current.as_ref() == Some(expected)).then_some(tx))
    })
    .await
    .map_err(|_| ())?
    .map_err(|_| ())
}

pub(super) async fn assigned(
    target: &RuntimeTarget,
    pool: &PgPool,
    deadline: Instant,
) -> Result<Option<String>, ()> {
    timeout_at(
        deadline,
        sqlx::query_scalar("SELECT admin_read.host_assigned_launch($1, $2)")
            .bind(target.world())
            .bind(target.channel())
            .fetch_one(pool),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())
}

pub(super) async fn successor(
    target: &RuntimeTarget,
    pool: &PgPool,
    deadline: Instant,
) -> Result<Option<String>, ()> {
    timeout_at(
        deadline,
        sqlx::query_scalar("SELECT admin_read.host_successor_launch($1)")
            .bind(target.binding())
            .fetch_one(pool),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())
}

/// Whether the database would register `next` with this authorization digest.
pub(super) async fn accepts(
    target: &RuntimeTarget,
    pool: &PgPool,
    next: &str,
    digest: &[u8; 32],
    deadline: Instant,
) -> Result<bool, ()> {
    timeout_at(
        deadline,
        sqlx::query_scalar("SELECT admin_read.host_successor_accepts($1, $2, $3)")
            .bind(target.binding())
            .bind(next)
            .bind(digest.as_slice())
            .fetch_one(pool),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())
}

pub(super) enum AdvanceError {
    NotIssued(HostError),
    CommitUnknown,
}

/// Move the supervisor's assignment to the superseding launch.
pub(super) async fn advance(
    target: &RuntimeTarget,
    pool: &PgPool,
    next: &str,
    deadline: Instant,
) -> Result<(), AdvanceError> {
    let Ok(Ok((tx, advanced))) = timeout_at(deadline, async {
        let mut tx = pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE")
            .await?;
        let advanced: bool =
            sqlx::query_scalar("SELECT admin_read.advance_host_start_assignment($1, $2)")
                .bind(target.binding())
                .bind(next)
                .fetch_one(&mut *tx)
                .await?;
        Ok::<_, sqlx::Error>((tx, advanced))
    })
    .await
    else {
        return Err(AdvanceError::NotIssued(HostError::TargetUnavailable));
    };
    if !advanced {
        return Err(AdvanceError::NotIssued(HostError::PreconditionFailed));
    }
    match timeout_at(deadline, tx.commit()).await {
        Ok(Ok(())) => {
            target.set_binding(next.into());
            Ok(())
        }
        _ => Err(AdvanceError::CommitUnknown),
    }
}
