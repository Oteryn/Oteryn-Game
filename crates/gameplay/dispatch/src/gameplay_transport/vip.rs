//! VIP command composition; optional capability 258 adds World presence.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::domain::premium::PremiumStatus;
use crate::durability::{DurabilityError, item_transfer::CurrentCharacterItemFence, vip::VipPrepared};
use crate::foundation::{CommandId, CommandRef};
use serde_json::Value;
use crate::premium::PremiumClass;
use oteryn_protocol_oteryn::vip::{self as wire, Operation};

macro_rules! authority_methods {
    () => {
        fn vip_presence_refresh(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
        fn vip_command(
            &self,
            _admitted: AdmittedSession,
            _command_id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { oteryn_protocol_oteryn::vip::encode_result(9, 0, 0, 0, "").ok() }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn vip_presence_refresh(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> Option<Vec<u8>> {
            self.refresh_vip_presence(admitted).await
        }
        async fn vip_command(
            &self,
            admitted: AdmittedSession,
            command_id: u64,
            kind: u32,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            crate::gameplay_transport::vip::execute(self, admitted, command_id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command_id: u64,
    kind: u32,
    payload: &[u8],
) -> Option<Vec<u8>> {
    authority
        .vip_command(admitted, command_id, kind, payload)
        .await
}
pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    kind: u32,
    payload: &[u8],
) -> Option<Vec<u8>> {
    let refused = || wire::encode_result(10, 0, 0, 0, "").ok();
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
    let presence_selected = admitted.continuity.selected_capabilities.contains(
        oteryn_protocol_oteryn::vip_presence::CAPABILITY_VIP_PRESENCE_V1,
    );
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
        Err(_) => {
            super::command_write::record_read_failed();
            return refused();
        }
    };
    let reference = CommandRef::new(admitted.game_session_id, CommandId::new(command).ok()?);
    let ingress = &owner.states.command_ingress;
    if !is_query
        && matches!(&prepared, VipPrepared::Fresh(_))
        && ingress.pending(reference)
        && ingress
            .bind_use_receipt(
                reference,
                payload,
                super::session_ingress::UseReceipt::Vip(fence, kind),
            )
            .is_none()
    {
        return refused();
    }
    let relay_unavailable = || {
        !is_query
            && !operation.is_account()
            && presence_selected
            && !owner
                .states
                .chat
                .relay()
                .is_some_and(super::chat_relay::ChatRelay::is_ready)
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
        VipPrepared::Fresh(write) => match write.commit(PremiumStatus::NotCurrent, None).await {
            Ok(result) => result,
            Err(_) if is_query => {
                super::command_write::record_read_failed();
                return refused();
            }
            Err(error) => return write_failure(&error),
        },
    };
    finish(owner, operation, &result)
}

fn write_failure(error: &DurabilityError) -> Option<Vec<u8>> {
    if let Some(busy) = super::checkout_outcome(error) {
        super::park_command(busy);
    } else if super::command_write::record_use_error(error) {
        return None;
    }
    wire::encode_result(10, 0, 0, 0, "").ok()
}

pub(super) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    reference: CommandRef,
    fence: CurrentCharacterItemFence,
    command_type: u32,
    payload: &[u8],
) -> Option<()> {
    let request = wire::decode_request(command_type, payload).ok()?;
    let operation = request.operation;
    let result = owner.root.read_vip_receipt(owner.character, fence, reference, request).await.ok()?;
    let ingress = &owner.states.command_ingress;
    match result {
        Some(result) => ingress.complete_reconciled(reference, false, &finish(owner, operation, &result)?),
        None => ingress.complete_reconciled(reference, true, &[]),
    }
}

fn finish(owner: &ComposedFreshAdmission<'_, '_, '_>, operation: Operation, result: &Value) -> Option<Vec<u8>> {
    if !operation.is_query() && !operation.is_account() && result.get("code").and_then(Value::as_u64) == Some(1) {
        owner.states.chat.vip.invalidate();
    }
    wire::encode_result(
        u8::try_from(result.get("code")?.as_u64()?).ok()?,
        result.get("revision")?.as_u64()?,
        result.get("number")?.as_u64()?,
        u8::try_from(result.get("wait")?.as_u64()?).ok()?,
        &result
            .get("view")
            .map(serde_json::Value::to_string)
            .unwrap_or_default(),
    )
    .ok()
}

fn log_premium_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    account: [u8; 16],
    command: u64,
    operation: Operation,
    pull_error: Option<&'static str>,
) {
    use oteryn_error_codes::{FieldValue, Level, Line, emit};

    let (class, age) = owner.premium.consumer().snapshot_diagnostics(
        account,
        owner.premium_coordinator.and_then(|coordinator| coordinator.read_now()),
    );
    let state = match pull_error {
        Some(kind) if kind != "fresh_floor" => "pull_failed",
        _ if class == PremiumClass::StaleWithinBound => "stale",
        _ => "not_current",
    };
    let trace = super::connection::diagnostic_connection_trace()
        .map(super::format_connection_trace);
    emit(
        "oteryn-game-server",
        &Line::new(Level::Warn, "gameplay_transport", "vip_premium_gate_refused")
            .field("session", FieldValue::Token(trace.as_deref().unwrap_or("none")))
            .field("command_id", FieldValue::U64(command))
            .field("operation", FieldValue::Owned(format!("{operation:?}")))
            .field("premium_state", FieldValue::Token(state))
            .field("class", FieldValue::Owned(format!("{class:?}")))
            .field("snapshot_age_ms", FieldValue::U64(age))
            .field("pull_error", FieldValue::Token(pull_error.unwrap_or("none"))),
    );
}
