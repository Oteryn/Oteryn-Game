//! VIP command composition; optional capability 258 adds World presence.
use crate::domain::premium::PremiumStatus;
use crate::durability::{
    DurabilityError, item_transfer::CurrentCharacterItemFence, vip::VipPrepared,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::AdmittedSession;
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use crate::premium::PremiumClass;
use oteryn_protocol_oteryn::vip::{self as wire, Operation};
use serde_json::Value;

pub async fn execute(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    admitted: AdmittedSession,
    command: u64,
    kind: u32,
    payload: &[u8],
) -> Option<Vec<u8>> {
    let Ok(request) = wire::decode_request(kind, payload) else {
        return refused();
    };
    let Some(fence) = admitted.item_fence else {
        return refused();
    };
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_VIP_V1)
        || admitted.runtime_actor.is_none()
        || admitted.world_id != fence.runtime_scope.world_id()
        || fence.runtime_scope
            != crate::foundation::RuntimeScopeRefV1::channel(admitted.world_id, admitted.channel_id)
        || fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
    {
        return refused();
    }
    let operation = request.operation;
    let is_query = operation.is_query();
    let presence_selected = admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::vip_presence::CAPABILITY_VIP_PRESENCE_V1);
    let friend_invite = operation == Operation::FriendInvite;
    let growth = matches!(
        operation,
        Operation::Add | Operation::GroupAdd | Operation::GroupRename | Operation::FriendInvite
    );
    let prepared = match owner
        .root
        .prepare_vip(owner.character, owner.holder, fence, command, request)
        .await
    {
        Ok(prepared) => prepared,
        // A busy root issued no semantic pass; no new VIP write has started.
        Err(error) if error.is_holder_unavailable() => {
            crate::gameplay_transport::host::record_prewrite_read_error(&error);
            let detail = if admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_VIP_UNAVAILABLE_DETAIL_V1)
            {
                r#"{"reason":"holder_unavailable"}"#
            } else {
                ""
            };
            return wire::encode_result(9, 0, 0, 0, detail).ok();
        }
        Err(error) => {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::park_cancelled_preparation(&error);
            return refused();
        }
    };
    let reference = CommandRef::new(admitted.game_session_id, CommandId::new(command).ok()?);
    if matches!(&prepared, VipPrepared::Fresh(_))
        && owner.host.command_pending(reference)
        && owner
            .host
            .bind_use_receipt(
                reference,
                payload,
                crate::gameplay_transport::host::UseReceipt::Vip(fence, kind),
            )
            .is_none()
    {
        return refused();
    }
    let relay_unavailable = || {
        !is_query
            && !operation.is_account()
            && presence_selected
            && !owner.host.chat().relay().is_some_and(
                oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::ChatRelay::is_ready,
            )
    };
    let result = match prepared {
        VipPrepared::Replayed(result) => result,
        // Immutable replay above remains available while the relay is down. A new write
        // cannot grant visibility until this node can observe the World relay again.
        VipPrepared::Fresh(write) if relay_unavailable() => {
            match write.refuse_unavailable().await {
                Ok(result) => result,
                Err(error) => return write_failure(&error),
            }
        }
        VipPrepared::Fresh(write) if growth => {
            let account = write.account;
            let mut write = write;
            let mut refreshed = false;
            loop {
                let relay_unavailable = relay_unavailable();
                let result = owner
                    .with_premium_gate(account, move |status, tx| {
                        Box::pin(async move {
                            if friend_invite && status.gate().require().is_err() {
                                return Ok(Err(write));
                            }
                            let result = if relay_unavailable {
                                write.refuse_unavailable().await
                            } else {
                                write.commit(status, tx).await
                            };
                            result.map(Ok)
                        })
                    })
                    .await;
                match result {
                    Ok(Ok(Ok(result))) => break result,
                    Ok(Ok(Err(pending))) => write = pending,
                    Ok(Err(error)) | Err(error) => return write_failure(&error),
                }
                let pull_error = if refreshed {
                    None
                } else {
                    match owner.premium.refresh_on_demand(account).await {
                        Ok(()) => {
                            refreshed = true;
                            continue;
                        }
                        Err(kind) => Some(kind),
                    }
                };
                log_premium_refusal(owner, account, command, operation, pull_error);
                return refused();
            }
        }
        VipPrepared::Fresh(write) => {
            let commit = write.commit(PremiumStatus::NotCurrent, None);
            #[cfg(any(test, feature = "test-support"))]
            let commit = crate::gameplay_transport::host::stall_commit(&STALL_WRITE_COMMIT, commit);
            match commit.await {
                Ok(result) => result,
                Err(error) => return write_failure(&error),
            }
        }
    };
    finish(owner, operation, &result)
}

fn write_failure(error: &DurabilityError) -> Option<Vec<u8>> {
    if let Some(busy) = crate::gameplay_transport::host::checkout_outcome(error) {
        crate::gameplay_transport::host::park_command(busy);
    } else if crate::gameplay_transport::host::record_use_error(error) {
        return None;
    }
    refused()
}

fn refused() -> Option<Vec<u8>> {
    wire::encode_result(10, 0, 0, 0, "").ok()
}

pub async fn recover(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    reference: CommandRef,
    fence: CurrentCharacterItemFence,
    command_type: u32,
    payload: &[u8],
) -> Option<()> {
    let request = wire::decode_request(command_type, payload).ok()?;
    let operation = request.operation;
    let result = owner
        .root
        .read_vip_receipt(owner.character, fence, reference, request)
        .await
        .ok()?;
    match result {
        Some(result) => {
            owner
                .host
                .complete_reconciled(reference, false, &finish(owner, operation, &result)?)
        }
        None => owner.host.complete_reconciled(reference, true, &refused()?),
    }
}

fn finish(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    operation: Operation,
    result: &Value,
) -> Option<Vec<u8>> {
    if !operation.is_query()
        && !operation.is_account()
        && result.get("code").and_then(Value::as_u64) == Some(1)
    {
        owner.host.chat().vip.invalidate();
    }
    crate::durability::vip::encode_receipt(result)
}

fn log_premium_refusal(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    account: [u8; 16],
    command: u64,
    operation: Operation,
    pull_error: Option<&'static str>,
) {
    use oteryn_error_codes::{FieldValue, Level, Line, emit};

    let (class, age) = owner.premium.consumer().snapshot_diagnostics(
        account,
        owner
            .premium_coordinator
            .and_then(|coordinator| coordinator.read_now()),
    );
    let state = match pull_error {
        Some(kind) if kind != "fresh_floor" => "pull_failed",
        _ if class == PremiumClass::StaleWithinBound => "stale",
        _ => "not_current",
    };
    let trace = crate::gameplay_transport::host::diagnostic_connection_trace()
        .map(crate::gameplay_transport::host::format_connection_trace);
    emit(
        "oteryn-game-server",
        &Line::new(
            Level::Warn,
            "gameplay_transport",
            "vip_premium_gate_refused",
        )
        .field(
            "session",
            FieldValue::Token(trace.as_deref().unwrap_or("none")),
        )
        .field("command_id", FieldValue::U64(command))
        .field("operation", FieldValue::Owned(format!("{operation:?}")))
        .field("premium_state", FieldValue::Token(state))
        .field("class", FieldValue::Owned(format!("{class:?}")))
        .field("snapshot_age_ms", FieldValue::U64(age))
        .field(
            "pull_error",
            FieldValue::Token(pull_error.unwrap_or("none")),
        ),
    );
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_WRITE_COMMIT: std::cell::Cell<bool>;
}
