//! Commands and confirmed views share the session's capability, ordering and replay checks.
use oteryn_session::{
    CharacterId, wheel_presentation,
    world_context::world_object::CAPABILITY_GAMEPLAY_OCCURRENCES_V1,
};
pub use oteryn_session::{CommandStatus, atelier, wheel};
use oteryn_session::{GatedCommandResult, Session, SessionError, SessionStream};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WheelCommand {
    pub kind: u32,
    pub payload: Vec<u8>,
    pub mutation: bool,
}

impl WheelCommand {
    /// Keep raw command construction inside the registered feature codecs.
    pub fn new(kind: u32, payload: Vec<u8>) -> Option<Self> {
        let mutation = match kind {
            wheel::COMMAND_TYPE_WHEEL_ALLOCATION => {
                wheel::decode_wheel_request(&payload).ok()?.action != 0
            }
            atelier::COMMAND_TYPE_ATELIER_QUERY => {
                atelier::decode_query(&payload).ok()?;
                false
            }
            atelier::COMMAND_TYPE_ATELIER_SET_LOCK => {
                atelier::decode_set_lock(&payload).ok()?;
                true
            }
            atelier::COMMAND_TYPE_ATELIER_MUTATE => {
                atelier::decode_mutate(&payload).ok()?;
                true
            }
            atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY => {
                atelier::v2::decode_query(&payload).ok()?;
                false
            }
            atelier::v2::COMMAND_TYPE_ATELIER_V2_SET_LOCK => {
                atelier::v2::decode_set_lock(&payload).ok()?;
                true
            }
            atelier::v2::COMMAND_TYPE_ATELIER_V2_MUTATE => {
                atelier::v2::decode_mutate(&payload).ok()?;
                true
            }
            atelier::v2::COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL => {
                atelier::v2::decode_replace_vessel(&payload).ok()?;
                true
            }
            atelier::v2::COMMAND_TYPE_ATELIER_V2_RESHAPE => {
                atelier::v2::decode_reshape(&payload).ok()?;
                true
            }
            atelier::v2::COMMAND_TYPE_RESOLVE_RESHAPE => {
                atelier::v2::decode_resolve(&payload).ok()?;
                true
            }
            wheel_presentation::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER => {
                CharacterId::decode(&payload).ok()?;
                false
            }
            wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS if payload.is_empty() => {
                false
            }
            _ => return None,
        };
        Some(Self {
            kind,
            payload,
            mutation,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WheelResponse {
    pub kind: u32,
    pub status: CommandStatus,
    /// The operation's receipt answer may describe historical state.
    pub payload: Vec<u8>,
    /// Current queries issued after the operation, including after receipt replay.
    pub wheel: Option<Vec<u8>>,
    pub atelier: Option<Vec<u8>>,
    /// Separately negotiated live balances; never part of a mutation receipt.
    pub resources: Option<Result<Vec<u8>, CommandStatus>>,
    pub gift_activation: Option<wheel::GiftActivationReply>,
}

fn accepted_payload(result: GatedCommandResult) -> Option<Vec<u8>> {
    matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
    .then_some(result.payload)
}

fn refresh_result<T>(
    result: Result<GatedCommandResult, SessionError>,
    preserve_receipt: bool,
    project: impl FnOnce(GatedCommandResult) -> T,
) -> Result<Option<T>, SessionError> {
    match result {
        Ok(result) => Ok(Some(project(result))),
        Err(
            error @ (SessionError::ActivityScopeChanged
            | SessionError::ScopeChanged
            | SessionError::LogoutInterrupted { .. }),
        ) => Err(error),
        // A failed read cannot undo a received mutation. The session still owns
        // transport failure handling and rejects further traffic if poisoned.
        Err(_) if preserve_receipt => Ok(None),
        Err(error) => Err(error),
    }
}

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    request: &WheelCommand,
) -> Result<WheelResponse, SessionError> {
    send_with_refresh(session, request, || true).await
}

/// Keep the operation receipt even when the play owner has stopped follow-up requests.
pub async fn send_with_refresh<S: SessionStream>(
    session: &mut Session<S>,
    request: &WheelCommand,
    refresh_allowed: impl Fn() -> bool,
) -> Result<WheelResponse, SessionError> {
    let checked = WheelCommand::new(request.kind, request.payload.clone());
    if checked.as_ref() != Some(request) {
        return Err(SessionError::CapabilityNotSelected {
            capability: wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
        });
    }
    let v2 = (atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY
        ..=atelier::v2::COMMAND_TYPE_ATELIER_V2_RESHAPE)
        .contains(&request.kind);
    let request_capability = if request.kind == atelier::v2::COMMAND_TYPE_RESOLVE_RESHAPE {
        atelier::v2::CAPABILITY_GEM_RESHAPE_CHOICE
    } else if v2 {
        atelier::v2::CAPABILITY_GEM_ATELIER_V2
    } else {
        wheel::CAPABILITY_WHEEL_ALLOCATION_V1
    };
    let result = session
        .gated_command(request_capability, request.kind, &request.payload)
        .await?;
    let mut response = WheelResponse {
        kind: request.kind,
        status: result.status,
        payload: result.payload,
        wheel: None,
        atelier: None,
        resources: None,
        gift_activation: None,
    };
    if matches!(
        request.kind,
        wheel_presentation::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER
            | wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
    ) {
        if request.kind == wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
            && session.is_selected(CAPABILITY_GAMEPLAY_OCCURRENCES_V1)
            && refresh_allowed()
        {
            response.gift_activation = session.wheel_gift_activation().await?;
        }
        return Ok(response);
    }
    if refresh_allowed() {
        let wheel = session
            .gated_command(
                wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
                wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
                &[8, 0],
            )
            .await;
        response.wheel = refresh_result(wheel, request.mutation, accepted_payload)?.flatten();
    }
    if refresh_allowed() {
        // With 483 the live Atelier view is the v2 reply.
        let atelier = if session.is_selected(atelier::v2::CAPABILITY_GEM_ATELIER_V2) {
            session
                .gated_command(
                    atelier::v2::CAPABILITY_GEM_ATELIER_V2,
                    atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY,
                    &atelier::v2::encode_query(),
                )
                .await
        } else {
            session
                .gated_command(
                    wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
                    atelier::COMMAND_TYPE_ATELIER_QUERY,
                    &[],
                )
                .await
        };
        response.atelier = refresh_result(atelier, request.mutation, accepted_payload)?.flatten();
    }
    if session.is_selected(atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1) && refresh_allowed()
    {
        let result = session
            .gated_command(
                atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
                atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
                &atelier::resources::encode_query(),
            )
            .await;
        response.resources =
            refresh_result(result, request.mutation, |result| match result.status {
                CommandStatus::Accepted | CommandStatus::DuplicateReplay => Ok(result.payload),
                status => Err(status),
            })?;
    }
    Ok(response)
}

#[cfg(test)]
#[path = "tests/resources.rs"]
mod resource_tests;
