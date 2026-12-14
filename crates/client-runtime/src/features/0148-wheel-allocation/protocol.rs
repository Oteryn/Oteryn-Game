//! Commands and confirmed views share the session's capability, ordering and replay checks.
use oteryn_session::{
    CharacterId, FoundationProtocolError,
    refusal_detail::{REFUSAL_DETAIL_FIELD, RefusalDetail, command_refusal_detail_selected},
    wheel_presentation,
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
    pub atelier: Option<Result<Vec<u8>, CommandStatus>>,
    /// Separately negotiated live balances; never part of a mutation receipt.
    pub resources: Option<Result<Vec<u8>, CommandStatus>>,
    /// Present when the negotiated activation query was sent.
    pub gift_activation: Option<Result<Vec<u8>, CommandStatus>>,
}

impl WheelResponse {
    /// Includes an outer refusal retained in a replay as well as a board or resolution refusal.
    pub fn atelier_outcome(
        &self,
        reshape_choice_selected: bool,
    ) -> Option<(bool, Option<RefusalDetail>)> {
        atelier_outcome(
            self.kind,
            self.status,
            &self.payload,
            reshape_choice_selected,
        )
        .ok()
        .flatten()
    }
}

fn atelier_outcome(
    kind: u32,
    status: CommandStatus,
    payload: &[u8],
    reshape_choice_selected: bool,
) -> Result<Option<(bool, Option<RefusalDetail>)>, SessionError> {
    use atelier::v2;
    let resolve = kind == v2::COMMAND_TYPE_RESOLVE_RESHAPE;
    if !resolve
        && !(v2::COMMAND_TYPE_ATELIER_V2_QUERY..=v2::COMMAND_TYPE_ATELIER_V2_RESHAPE)
            .contains(&kind)
    {
        return Ok(None);
    }
    let outcome = match status {
        CommandStatus::DuplicateOutcomeExpired => return Ok(None),
        // A replay whose original payload cannot be shown has an empty fallback.
        CommandStatus::DuplicateReplay if payload.is_empty() => return Ok(None),
        CommandStatus::Rejected => {
            v2::decode_outer_refusal(payload, true).map(|detail| (true, detail))
        }
        CommandStatus::DuplicateReplay
            if payload.first() == Some(&((REFUSAL_DETAIL_FIELD as u8) << 3)) =>
        {
            v2::decode_outer_refusal(payload, true).map(|detail| (true, detail))
        }
        CommandStatus::Accepted | CommandStatus::DuplicateReplay if resolve => {
            v2::decode_resolution_result(payload, true)
        }
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
            v2::decode_board_result(payload, reshape_choice_selected, true)
                .map(|(reply, _, detail)| (reply.refused, detail))
        }
    };
    outcome
        .map(Some)
        .map_err(|_| SessionError::Protocol(FoundationProtocolError::MalformedEnvelope))
}

fn validate_atelier_result(
    kind: u32,
    result: &GatedCommandResult,
    choice_selected: bool,
    detail_selected: bool,
) -> Result<(), SessionError> {
    let outcome = atelier_outcome(kind, result.status, &result.payload, choice_selected);
    if detail_selected {
        return outcome.map(|_| ());
    }
    // Legacy exchanges leave invalid legacy projections to the panel. A known
    // extension still requires negotiation before the panel can consume it.
    if matches!(outcome, Ok(Some((_, Some(_))))) {
        return Err(SessionError::Protocol(
            FoundationProtocolError::MalformedEnvelope,
        ));
    }
    Ok(())
}

fn query_payload(result: GatedCommandResult) -> Result<Vec<u8>, CommandStatus> {
    match result.status {
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => Ok(result.payload),
        status => Err(status),
    }
}

fn refresh_result(
    result: Result<GatedCommandResult, SessionError>,
    preserve_receipt: bool,
) -> Result<Option<Result<Vec<u8>, CommandStatus>>, SessionError> {
    match result {
        Ok(result) => Ok(Some(query_payload(result))),
        Err(
            error @ (SessionError::ActivityScopeChanged
            | SessionError::ScopeChanged
            | SessionError::LogoutInterrupted { .. }),
        ) => Err(error),
        // A malformed reply is a protocol failure, not a lost read: it ends the session.
        Err(error @ (SessionError::Protocol(_) | SessionError::SessionUnusable)) => Err(error),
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
    let choice_selected = session.is_selected(atelier::v2::CAPABILITY_GEM_RESHAPE_CHOICE);
    let detail_selected = command_refusal_detail_selected(session.selected_capabilities());
    validate_atelier_result(request.kind, &result, choice_selected, detail_selected)?;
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
            response.gift_activation = Some(query_payload(session.wheel_gift_activation().await?));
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
        response.wheel = refresh_result(wheel, request.mutation)?.and_then(Result::ok);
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
                .and_then(|result| {
                    validate_atelier_result(
                        atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY,
                        &result,
                        choice_selected,
                        detail_selected,
                    )?;
                    Ok(result)
                })
        } else {
            session
                .gated_command(
                    wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
                    atelier::COMMAND_TYPE_ATELIER_QUERY,
                    &[],
                )
                .await
        };
        response.atelier = refresh_result(atelier, request.mutation)?;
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
        response.resources = refresh_result(result, request.mutation)?;
    }
    Ok(response)
}

#[cfg(test)]
#[path = "tests/resources.rs"]
mod resource_tests;
