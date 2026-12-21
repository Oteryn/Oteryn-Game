use oteryn_admin_contracts::{HostError, HostId, WireError};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use std::sync::{Mutex, PoisonError};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

/// Installed alongside the game unit's one-use bootstrap authorization.
/// The logical ADM-03 node selects this route; the runtime mints the actual
/// incarnation ID on boot.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeTarget {
    world_id: Uuid,
    channel_id: Uuid,
    launch_binding: Mutex<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct Readiness {
    pub(super) node_id: Uuid,
    registration_revision: String,
    ownership_generation: String,
    publication_revision: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) enum Launch {
    Unavailable,
    Available,
    Registered,
    Ready(Readiness),
}

pub(super) async fn observe(
    target: &RuntimeTarget,
    pool: &PgPool,
    deadline: Instant,
) -> Result<Launch, ()> {
    type Row = (
        bool,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let launch: Option<Row> = timeout_at(
        deadline,
        sqlx::query_as(
            "SELECT authorization_available, node_id, registration_revision, ownership_generation, publication_revision
             FROM admin_read.host_start_readiness($1, $2, $3)",
        )
        .bind(target.binding())
        .bind(target.world_id)
        .bind(target.channel_id)
        .fetch_optional(pool),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())?;
    Ok(match launch {
        None => Launch::Unavailable,
        Some((true, None, None, None, None)) => Launch::Available,
        Some((
            false,
            Some(node_id),
            Some(registration_revision),
            Some(ownership_generation),
            Some(publication_revision),
        )) => Launch::Ready(Readiness {
            node_id,
            registration_revision,
            ownership_generation,
            publication_revision,
        }),
        Some((false, Some(_), Some(_), _, None)) => Launch::Registered,
        Some(_) => Launch::Unavailable,
    })
}

pub(super) enum ReservationError {
    NotIssued(HostError),
    CommitUnknown,
}

pub(super) async fn reserve_launch(
    target: &RuntimeTarget,
    pool: &PgPool,
    attempt: Uuid,
    deadline: Instant,
    commit: impl AsyncFnOnce(Transaction<'static, Postgres>) -> Result<(), sqlx::Error>,
) -> Result<(), ReservationError> {
    let Ok(Ok((tx, reserved))) = timeout_at(deadline, async {
        let mut tx = pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE")
            .await?;
        sqlx::query("SET LOCAL synchronous_commit = on")
            .execute(&mut *tx)
            .await?;
        let reserved: bool = sqlx::query_scalar("SELECT admin_read.lock_host_start_launch($1, $2)")
            .bind(target.binding())
            .bind(attempt)
            .fetch_one(&mut *tx)
            .await?;
        Ok::<_, sqlx::Error>((tx, reserved))
    })
    .await
    else {
        return Err(ReservationError::NotIssued(HostError::TargetUnavailable));
    };
    if !reserved {
        return Err(ReservationError::NotIssued(HostError::PreconditionFailed));
    }
    commit_reservation(deadline, commit(tx)).await
}

pub(super) async fn commit_reservation(
    deadline: Instant,
    commit: impl Future<Output = Result<(), sqlx::Error>>,
) -> Result<(), ReservationError> {
    // A transport error or timeout can follow a durable COMMIT.
    match timeout_at(deadline, commit).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(ReservationError::CommitUnknown),
    }
}

pub(super) async fn release_launch(
    target: &RuntimeTarget,
    pool: &PgPool,
    attempt: Uuid,
    deadline: Instant,
) -> bool {
    matches!(
        timeout_at(deadline, async {
            let mut tx = pool.begin_with("BEGIN READ WRITE").await?;
            let released =
                sqlx::query_scalar("SELECT admin_read.release_host_start_launch($1, $2)")
                    .bind(target.binding())
                    .bind(attempt)
                    .fetch_one(&mut *tx)
                    .await?;
            tx.commit().await?;
            Ok::<_, sqlx::Error>(released)
        })
        .await,
        Ok(Ok(true))
    )
}

impl RuntimeTarget {
    pub(super) fn validate(&self) -> Result<(), WireError> {
        let binding = self.binding();
        if self.world_id.get_version_num() != 7
            || self.channel_id.get_version_num() != 7
            || binding.is_empty()
            || binding.len() > 128
            || !binding
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
        {
            return Err("invalid native Game launch binding or scope".into());
        }
        Ok(())
    }

    /// The installed binding, or the superseding one after a transition.
    pub(super) fn binding(&self) -> String {
        self.launch_binding
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn set_binding(&self, binding: String) {
        *self
            .launch_binding
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = binding;
    }

    pub(super) fn world(&self) -> Uuid {
        self.world_id
    }

    pub(super) fn channel(&self) -> Uuid {
        self.channel_id
    }

    pub(super) fn world_id(&self) -> Result<HostId, WireError> {
        Ok(HostId::try_from(self.world_id.to_string())?)
    }
}

pub(super) async fn active_sessions(
    target: &RuntimeTarget,
    pool: &PgPool,
    deadline: Instant,
) -> Result<u64, ()> {
    let active: i64 = timeout_at(
        deadline,
        sqlx::query_scalar("SELECT admin_read.host_start_impact_count($1, $2, $3)")
            .bind(target.binding())
            .bind(target.world_id)
            .bind(target.channel_id)
            .fetch_one(pool),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())?;
    if active > 10_000 {
        return Err(());
    }
    u64::try_from(active).map_err(|_| ())
}
