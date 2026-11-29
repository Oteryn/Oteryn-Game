//! VIP command composition; optional capability 258 adds World presence.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::domain::premium::PremiumStatus;
use crate::durability::vip::VipPrepared;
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
    let presence_selected = admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::vip_presence::CAPABILITY_VIP_PRESENCE_V1);
    let friend_invite = operation == Operation::FriendInvite;
    let growth = matches!(
        operation,
        Operation::Add | Operation::GroupAdd | Operation::GroupRename | Operation::FriendInvite
    );
    let budget = super::AdmissionRetryBudget::for_command(owner.root);
    let prepared = match budget
        .retry_holder(
            async || {
                owner
                    .root
                    .prepare_vip(
                        owner.character,
                        owner.holder,
                        fence,
                        command,
                        request.clone(),
                    )
                    .await
            },
            super::root_holder_busy,
        )
        .await
    {
        Ok(prepared) => prepared,
        // A busy root issued no semantic pass; no new VIP write has started.
        Err(crate::durability::DurabilityError::RootUnavailable) => {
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
        Err(_) => return None,
    };
    let relay_unavailable = || {
        !is_query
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
        VipPrepared::Fresh(write) if !friend_invite && relay_unavailable() => {
            write.refuse_unavailable().await.ok()?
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
                    .await
                    .ok()?
                    .ok()?;
                match result {
                    Ok(result) => break result,
                    Err(pending) => write = pending,
                }
                let pull_error = if refreshed {
                    None
                } else {
                    let now = owner
                        .premium_coordinator
                        .and_then(|coordinator| coordinator.read_now());
                    match owner.premium.refresh_on_demand(account, now).await {
                        Ok(()) => {
                            refreshed = true;
                            continue;
                        }
                        Err(kind) => Some(kind),
                    }
                };
                let class =
                    log_premium_refusal(owner, admitted, account, command, operation, pull_error);
                if matches!(pull_error, Some("backoff" | "fence_unavailable"))
                    && class == PremiumClass::AuthorityUnavailable
                    && owner.premium.consumer().refresh_after_us(account).is_none()
                {
                    return wire::encode_result(9, 0, 0, 0, "").ok();
                }
                return refused();
            }
        }
        VipPrepared::Fresh(write) => write.commit(PremiumStatus::NotCurrent, None).await.ok()?,
    };
    if !is_query && result.get("code").and_then(serde_json::Value::as_u64) == Some(1) {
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
    admitted: AdmittedSession,
    account: [u8; 16],
    command: u64,
    operation: Operation,
    pull_error: Option<&'static str>,
) -> PremiumClass {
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
    let trace =
        super::connection::diagnostic_connection_trace().map(super::format_connection_trace);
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
        .field(
            "game_session_id",
            FieldValue::Owned(super::format_connection_trace(
                *admitted.game_session_id.as_bytes(),
            )),
        )
        .field("premium_class", FieldValue::Owned(format!("{class:?}")))
        .field("command_id", FieldValue::U64(command))
        .field("operation", FieldValue::Owned(format!("{operation:?}")))
        .field("premium_state", FieldValue::Token(state))
        .field(
            "snapshot_age_ms",
            age.map_or(FieldValue::Token("unknown"), FieldValue::U64),
        )
        .field(
            "pull_error",
            FieldValue::Token(pull_error.unwrap_or("none")),
        ),
    );
    class
}
