//! Private native HOUSE-1b bridge. Receipts are data, never current authority.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::observe_item_only_fence;
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::house_hireling::fence::observe_active_house_session;
use super::house_scope_handoff::HouseId;
use super::item_transfer::{CurrentCharacterItemFence, character_item_fence_is_current};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::{CommandRef, RuntimeScopeRefV1};
use oteryn_gameplay_housing::house_move_out::{HouseMoveOutCommand, valid_deadline};
use oteryn_protocol_oteryn::house_move_out::{
    HouseMoveOutReply, decode_house_move_out_reply, encode_house_move_out_reply,
};
use serde_json::Value;
use sqlx::{Postgres, Transaction};

mod adm_g12;
mod audit;
mod guildhall;
mod jobs;

#[derive(Debug)]
pub enum HouseDispositionError {
    Rejected,
    InvalidRequest,
    AuthorityChanged,
    NotHouseOwner,
    InvalidNoticeWindow,
    MoveOutAlreadyPending,
    NoCancellableNotice,
    HouseSalePending,
    Conflict,
    Unavailable(DurabilityError),
}
impl From<DurabilityError> for HouseDispositionError {
    fn from(e: DurabilityError) -> Self {
        Self::Unavailable(e)
    }
}
impl From<sqlx::Error> for HouseDispositionError {
    fn from(e: sqlx::Error) -> Self {
        Self::Unavailable(e.into())
    }
}
type Result<T> = std::result::Result<T, HouseDispositionError>;

impl DurabilityRoot {
    /// One original CommandRef and full fence bind the immutable original notice/cancel outcome.
    /// Exact replay precedes current ownership/clock reads; a successor command uses current fences.
    pub async fn apply_house_move_out_command(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        house: HouseId,
        action: HouseMoveOutCommand,
    ) -> Result<HouseMoveOutReply> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseDispositionError::AuthorityChanged)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let result = execute(&mut tx, &node, fence, &house, (command, action)).await;
                    match result {
                        Ok(reply) => {
                            super::db::house_command_commit_issued(command);
                            commit_semantic_transaction(tx, deadline).await?;
                            Ok(Ok(reply))
                        }
                        Err(HouseDispositionError::Unavailable(e)) => Err(e),
                        Err(e) => Ok(Err(e)),
                    }
                })
            })
            .await?
    }

    /// Inspect the exact original command without entering the move-out writer.
    pub async fn read_house_move_out_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        house: HouseId,
        action: HouseMoveOutCommand,
    ) -> Result<Option<HouseMoveOutReply>> {
        let p = command_binding(fence, &house, command, action)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseDispositionError::AuthorityChanged)?;
        let node = node.clone();
        self.issue_ready_semantic_pass()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let value = port(&mut tx, &node, "receipt", &p).await?;
                    let result = if value.is_null() {
                        Ok(None)
                    } else if value.get("refusal").is_some() {
                        Err(HouseDispositionError::Conflict)
                    } else {
                        reply(&value).map(Some)
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await?
    }

    /// Single-property owner projection. No player identity comes from the request payload.
    pub async fn read_house_move_out_owner(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
        command: CommandRef,
    ) -> Result<HouseMoveOutReply> {
        // The CommandRef only names the session; no command is consumed.
        if house.world_id() != fence.runtime_scope.world_id()
            || command.game_session_id() != fence.game_session_id
        {
            return Err(HouseDispositionError::AuthorityChanged);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseDispositionError::AuthorityChanged)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                let current = match fence.runtime_scope {
                    RuntimeScopeRefV1::Channel { .. } => {
                        observe_item_only_fence(tx, &fence, &node).await?.is_ok()
                    }
                    RuntimeScopeRefV1::Instance { .. } => {
                        observe_active_house_session(tx, &node, &fence).await?
                    }
                };
                if !current {
                    return Ok(Err(HouseDispositionError::AuthorityChanged));
                }
                let value: Value = sqlx::query_scalar(
                    "SELECT game_house_move_out_observed(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
                )
                .bind(house.world_id().as_bytes().as_slice())
                .bind(house.house_key())
                .bind(fence.character_id.as_bytes().as_slice())
                .fetch_one(&mut **tx)
                .await?;
                Ok(match value.get("refusal") {
                    Some(refusal) => Err(house_move_out_refusal(refusal.as_str())),
                    None => reply(&value),
                })
            })
        })
        .await?
    }
}

async fn execute(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterItemFence,
    house: &HouseId,
    (command, action): (CommandRef, HouseMoveOutCommand),
) -> Result<HouseMoveOutReply> {
    let p = command_binding(fence, house, command, action)?;
    let value = port(tx, node, "command_detailed", &p).await?;
    if let Some(refusal) = value.get("refusal") {
        return Err(house_move_out_refusal(refusal.as_str()));
    }
    // Fresh House calls have already passed the named scope and attached-session proof
    // in SQL. A fresh Channel call also keeps the shared Character item fence.
    if let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
        && value.get("new").and_then(Value::as_bool) == Some(true)
        && !character_item_fence_is_current(
            tx,
            node,
            &fence,
            command,
            fence.character_id,
            *world_id.as_bytes(),
            *channel_id.as_bytes(),
        )
        .await?
    {
        return Err(HouseDispositionError::AuthorityChanged);
    }
    if let HouseMoveOutCommand::Notice { due_at_unix_ms } = action {
        let now =
            value
                .get("now")
                .and_then(Value::as_i64)
                .ok_or(HouseDispositionError::Unavailable(
                    DurabilityError::InvalidStoredState,
                ))?;
        if !valid_deadline(now, due_at_unix_ms) {
            return Err(HouseDispositionError::Unavailable(
                DurabilityError::InvalidStoredState,
            ));
        }
    }
    let result = reply(&value)?;
    if value.get("new").and_then(Value::as_bool) == Some(true) {
        let operation = value.get("operation").and_then(Value::as_str).ok_or(
            HouseDispositionError::Unavailable(DurabilityError::InvalidStoredState),
        )?;
        audit::write(tx, node, &p, operation).await?;
    }
    Ok(result)
}

fn command_binding(
    fence: CurrentCharacterItemFence,
    house: &HouseId,
    command: CommandRef,
    action: HouseMoveOutCommand,
) -> Result<Value> {
    if house.world_id() != fence.runtime_scope.world_id()
        || command.game_session_id() != fence.game_session_id
    {
        return Err(HouseDispositionError::AuthorityChanged);
    }
    let (kind, due) = match action {
        HouseMoveOutCommand::Notice { due_at_unix_ms } => (1, due_at_unix_ms),
        HouseMoveOutCommand::Cancel => (2, 0),
    };
    let generation = fence.scope_ownership_generation.get();
    let mut p = match fence.runtime_scope {
        RuntimeScopeRefV1::Channel { .. } => scope_payload(fence.runtime_scope, generation)?,
        RuntimeScopeRefV1::Instance {
            world_id,
            instance_id,
        } => serde_json::json!({
            "world": hex(world_id.as_bytes()),
            "channel": null,
            "generation": generation.to_string(),
            "instance": hex(&instance_id),
        }),
    };
    p["house"] = house.house_key().into();
    p["session"] = hex(fence.game_session_id.as_bytes()).into();
    p["character"] = hex(fence.character_id.as_bytes()).into();
    p["command"] = command.command_id().get().to_string().into();
    p["connection"] = fence.connection_generation.get().to_string().into();
    p["lease"] = fence.character_lease_generation.to_string().into();
    p["action"] = kind.into();
    p["due"] = due.into();
    Ok(p)
}

fn hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn house_move_out_refusal(refusal: Option<&str>) -> HouseDispositionError {
    use HouseDispositionError as Error;
    match refusal {
        Some("invalid_request") => Error::InvalidRequest,
        Some("authority_changed") => Error::AuthorityChanged,
        Some("not_house_owner") => Error::NotHouseOwner,
        Some("invalid_notice_window") => Error::InvalidNoticeWindow,
        Some("move_out_already_pending") => Error::MoveOutAlreadyPending,
        Some("no_cancellable_notice") => Error::NoCancellableNotice,
        Some("house_sale_pending") => Error::HouseSalePending,
        Some("replay_conflict") => Error::Conflict,
        _ => Error::Unavailable(DurabilityError::InvalidStoredState),
    }
}

pub(in crate::durability) async fn write_disposition_audit(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: RuntimeScopeRefV1,
    generation: u64,
    operation: &str,
) -> std::result::Result<(), DurabilityError> {
    let p = scope_payload(scope, generation).map_err(|_| DurabilityError::Unavailable)?;
    audit::write(tx, node, &p, operation).await
}

/// Current named-House actor proofs accompany the exact physical disposition audit.
pub(in crate::durability) async fn write_actor_disposition_audit(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    actor: &Value,
    operation: &str,
) -> std::result::Result<(), DurabilityError> {
    let mut p = serde_json::json!({});
    for key in [
        "world",
        "channel",
        "generation",
        "instance",
        "session",
        "character",
        "connection",
        "lease",
    ] {
        if let Some(value) = actor.get(key) {
            p[key] = value.clone();
        }
    }
    audit::write(tx, node, &p, operation).await
}

pub(super) fn scope_payload(scope: RuntimeScopeRefV1, generation: u64) -> Result<Value> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Err(HouseDispositionError::Rejected);
    };
    Ok(
        serde_json::json!({"world":hex(world_id.as_bytes()),"channel":hex(channel_id.as_bytes()),"generation":generation.to_string()}),
    )
}
async fn port(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    mode: &str,
    p: &Value,
) -> std::result::Result<Value, DurabilityError> {
    let result: Option<Value> = sqlx::query_scalar(
        "SELECT game_house_move_out_port($1,$2,encode($3,'hex')::uuid,$4::text::numeric,$5)",
    )
    .bind(mode)
    .bind(p)
    .bind(node.fact().node_id().as_bytes().as_slice())
    .bind(node.fact().registration_revision().to_string())
    .bind(node.sql_possession_secret())
    .fetch_one(&mut **tx)
    .await?;
    Ok(result.unwrap_or(Value::Null))
}

fn reply(v: &Value) -> Result<HouseMoveOutReply> {
    let bad = || HouseDispositionError::Unavailable(DurabilityError::InvalidStoredState);
    if v.get("state").and_then(Value::as_u64) == Some(0) {
        return Ok(HouseMoveOutReply {
            operation: None,
            state: 0,
            due_at_unix_ms: 0,
            census_count: 0,
            delivered: 0,
        });
    }
    let operation = v
        .get("operation")
        .and_then(Value::as_str)
        .map(super::character_progression::uuid_text)
        .transpose()?
        .ok_or_else(bad)?;
    let r = HouseMoveOutReply {
        operation: Some(operation),
        state: v
            .get("state")
            .and_then(Value::as_u64)
            .and_then(|n| u8::try_from(n).ok())
            .ok_or_else(bad)?,
        due_at_unix_ms: v.get("due").and_then(Value::as_i64).ok_or_else(bad)?,
        census_count: v
            .get("count")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(bad)?,
        delivered: v
            .get("delivered")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(bad)?,
    };
    let bytes = encode_house_move_out_reply(&r).map_err(|_| bad())?;
    decode_house_move_out_reply(&bytes).map_err(|_| bad())
}

#[cfg(test)]
mod refusal_tests {
    use super::{HouseDispositionError, house_move_out_refusal};

    #[test]
    fn house_move_out_refusal_codes_map_to_their_domain_errors() {
        for (code, expected) in [
            ("invalid_request", "InvalidRequest"),
            ("authority_changed", "AuthorityChanged"),
            ("not_house_owner", "NotHouseOwner"),
            ("invalid_notice_window", "InvalidNoticeWindow"),
            ("move_out_already_pending", "MoveOutAlreadyPending"),
            ("no_cancellable_notice", "NoCancellableNotice"),
            ("house_sale_pending", "HouseSalePending"),
            ("replay_conflict", "Conflict"),
        ] {
            assert_eq!(
                format!("{:?}", house_move_out_refusal(Some(code))),
                expected
            );
        }
        assert!(matches!(
            house_move_out_refusal(Some("unknown")),
            HouseDispositionError::Unavailable(_)
        ));
    }
}
