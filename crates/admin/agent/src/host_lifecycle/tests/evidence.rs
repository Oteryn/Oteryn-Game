//! The supervisor's own evidence queries, for the PostgreSQL cases.

use super::super::{delegation, readiness::RuntimeTarget, transition};
use super::transitions::NodeRoot;
use oteryn_admin_contracts::{HostDelegation, HostHash, HostId, WireError};
use sqlx::{PgPool, Postgres, Transaction};
use std::time::Duration;
use tokio::time::Instant;
use uuid::Uuid;

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn unavailable(_: ()) -> WireError {
    "the evidence query failed".into()
}

/// The incarnation and saved revision that the receipt covers.
pub(crate) async fn drained(
    target: &RuntimeTarget,
    pool: &PgPool,
    digest: &str,
) -> Result<Option<(Uuid, Uuid)>, WireError> {
    let digest = HostHash::try_from(digest.to_owned())?;
    let evidence = transition::drain(target, pool, &digest, deadline())
        .await
        .map_err(unavailable)?;
    Ok(evidence.map(|evidence| (evidence.node_id, evidence.saved_revision)))
}

pub(crate) async fn fence(
    target: &RuntimeTarget,
    pool: &PgPool,
    digest: &str,
) -> Result<Option<Transaction<'static, Postgres>>, WireError> {
    let digest = HostHash::try_from(digest.to_owned())?;
    let evidence = transition::drain(target, pool, &digest, deadline())
        .await
        .map_err(unavailable)?
        .ok_or("no current drain evidence")?;
    transition::fence(target, pool, &evidence, deadline())
        .await
        .map_err(unavailable)
}

pub(crate) async fn assigned(
    target: &RuntimeTarget,
    pool: &PgPool,
) -> Result<Option<String>, WireError> {
    transition::assigned(target, pool, deadline())
        .await
        .map_err(unavailable)
}

pub(crate) async fn successor(
    target: &RuntimeTarget,
    pool: &PgPool,
) -> Result<Option<String>, WireError> {
    transition::successor(target, pool, deadline())
        .await
        .map_err(unavailable)
}

/// Whether the database accepts a staged authorization with this secret.
pub(crate) async fn accepts(
    target: &RuntimeTarget,
    pool: &PgPool,
    next: &str,
    secret: [u8; 32],
) -> Result<bool, WireError> {
    let staged = NodeRoot::new(&[])?;
    staged.launch_with(next, secret)?;
    let digest = staged
        .configured()?
        .verify_launch(next)
        .map_err(|error| format!("{error:?}"))?;
    transition::accepts(target, pool, next, &digest, deadline())
        .await
        .map_err(unavailable)
}

pub(crate) async fn advance(target: &RuntimeTarget, pool: &PgPool, next: &str) -> bool {
    transition::advance(target, pool, next, deadline())
        .await
        .is_ok()
}

/// The signed binding that a delegated command must carry, and its expiry.
pub(crate) async fn delegated(
    target: &RuntimeTarget,
    pool: &PgPool,
    id: &str,
) -> Result<Option<(HostDelegation, u64)>, WireError> {
    let id = HostId::try_from(id.to_owned())?;
    let authorization = delegation::resolve(target, pool, &id, deadline())
        .await
        .map_err(unavailable)?;
    Ok(authorization.map(|found| (found.binding, found.expires_at)))
}
