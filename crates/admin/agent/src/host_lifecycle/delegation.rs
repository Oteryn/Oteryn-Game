//! ADM-01 authorization of one host transition (migration 5201).

use super::{journal, readiness::RuntimeTarget};
use oteryn_admin_contracts::{HostDelegation, HostId, WireError, signed_bytes};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::time::{Instant, timeout_at};

/// Resolved from the effect ledger, never from the command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Authorization {
    pub binding: HostDelegation,
    pub expires_at: u64,
    pub assigned_world_id: HostId,
}

type Row = (String, String, String, String, Value, i64);

/// The World and Channel come from the current assignment of this supervisor.
pub(super) async fn resolve(
    target: &RuntimeTarget,
    pool: &PgPool,
    delegation: &HostId,
    deadline: Instant,
) -> Result<Option<Authorization>, ()> {
    let row: Option<Row> = timeout_at(
        deadline,
        sqlx::query_as(
            "SELECT host_node_id, world_id, approved_verb, approval_id, envelope, expires_at
             FROM admin_read.host_delegation($1, $2, $3, $4)",
        )
        .bind(target.binding())
        .bind(target.world())
        .bind(target.channel())
        .bind(delegation.as_str())
        .fetch_optional(pool),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())?;
    row.map(|row| authorization(delegation, row))
        .transpose()
        .map_err(|_| ())
}

fn authorization(delegation: &HostId, row: Row) -> Result<Authorization, WireError> {
    let (node, world, verb, approval, envelope, expires_at) = row;
    let operation = envelope["operation"].as_str().unwrap_or_default();
    let binding = serde_json::from_value(json!({
        "delegation_id": delegation,
        "operation": operation.replace('.', "-"),
        "approved_verb": verb,
        "admin_operation_id": envelope["admin_operation_id"],
        "request_digest": journal::hash(&signed_bytes(&envelope)?)?,
        "approval_id": approval,
        "world_id": world,
        "node_id": node,
    }))?;
    Ok(Authorization {
        binding,
        expires_at: u64::try_from(expires_at)?,
        assigned_world_id: HostId::try_from(world)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signed_binding_hashes_the_unsigned_parent_request() -> Result<(), WireError> {
        let unsigned = json!({
            "admin_operation_id": "op-1", "kind": "command", "operation": "world.restart"
        });
        let mut envelope = unsigned.clone();
        envelope["signature"] = json!("signature");
        let id = HostId::try_from(String::from("delegation-1"))?;
        let row = (
            "node".into(),
            "world".into(),
            "restart".into(),
            "approval".into(),
            envelope,
            7,
        );
        let resolved = authorization(&id, row)?;
        let digest = journal::hash(&oteryn_admin_contracts::canonical(&unsigned)?)?;
        assert_eq!(
            serde_json::to_value(&resolved.binding)?,
            json!({
                "delegation_id": "delegation-1", "operation": "world-restart",
                "approved_verb": "restart", "admin_operation_id": "op-1",
                "request_digest": digest, "approval_id": "approval",
                "world_id": "world", "node_id": "node"
            })
        );
        assert_eq!(resolved.expires_at, 7);
        let row = (
            "node".into(),
            "world".into(),
            "restart".into(),
            "approval".into(),
            json!({"admin_operation_id": "op-1", "operation": "world.save_now"}),
            7,
        );
        assert!(authorization(&id, row).is_err());
        Ok(())
    }
}
