use super::*;
use crate::gem_atelier;
use oteryn_client_runtime::wheel_presentation as wire;

#[path = "../0272-atelier-resources/protocol.rs"]
mod resource_projection;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    Save,
    Reset,
    Reveal,
    ToggleLock,
    Reshape,
    ResolveReshape(bool),
    Dismantle,
    GradeUp,
    /// Capability 483: put the selected gem into the selected Gem Vessel slot.
    ReplaceVessel,
    /// Capability 483: empty the selected Gem Vessel slot.
    ClearVessel,
    Retry,
}

/// Shown while a Reshape waits for current requirements; a successful refresh keeps it until
/// the review opens.
pub const RESHAPE_REFRESH_HINT: &str =
    "Refreshing reshape requirements. The review opens after the refresh.";

/// All controls use codecs for the selected feature; no cost or random outcome is submitted.
pub fn request(
    panel: &mut WheelPanel,
    intent: Intent,
    occurrence: [u8; 16],
) -> Option<WheelCommand> {
    let result = prepare(panel, intent, occurrence);
    match result {
        Ok(command) => {
            panel.pending = Some(command.clone());
            panel.feedback = None;
            panel.atelier_feedback = None;
            Some(command)
        }
        Err(message) => {
            panel.feedback = Some(message);
            None
        }
    }
}

fn prepare(
    panel: &WheelPanel,
    intent: Intent,
    occurrence: [u8; 16],
) -> Result<WheelCommand, &'static str> {
    if !panel.selected {
        return Err(tr!("Wheel and Atelier are unavailable in this session"));
    }
    if panel.pending.is_some() {
        return Err(tr!("Waiting for the server"));
    }
    if intent == Intent::Retry {
        return panel.retry.clone().ok_or(tr!("No request needs retrying"));
    }
    if intent == Intent::Refresh {
        return WheelCommand::new(wheel::COMMAND_TYPE_WHEEL_ALLOCATION, vec![8, 0])
            .ok_or(tr!("Could not refresh the Wheel"));
    }
    if panel.retry.is_some() {
        return Err(tr!(
            "Retry the unresolved request before making another change"
        ));
    }
    if let Intent::ResolveReshape(take) = intent {
        let offer = panel.reshape_offer.ok_or("No pending reshape offer")?;
        // The reply replaces the allocation, so unsaved points would be lost.
        if panel.dirty() {
            return Err(tr!("Save or refresh your pending Wheel edits first"));
        }
        return gem_atelier::resolve(offer, take).ok_or("Could not send reshape choice");
    }
    if !panel.synchronized {
        return Err(tr!("Refresh the current Wheel and Atelier state first"));
    }
    let wheel = panel
        .confirmed_wheel
        .as_ref()
        .ok_or(tr!("Refresh the Wheel first"))?;
    let atelier = panel
        .confirmed_atelier
        .as_ref()
        .ok_or(tr!("Refresh the Atelier first"))?;
    if matches!(intent, Intent::Save | Intent::Reset) {
        let payload = wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
            action: if intent == Intent::Save { 1 } else { 2 },
            occurrence,
            expected_revision: wheel.revision,
            points: if intent == Intent::Save {
                panel.points
            } else {
                [0; 36]
            },
            // With 483 the vessels change through Replace Vessel; an absent field keeps them.
            vessels: (intent == Intent::Save && !panel.atelier_v2).then_some(panel.vessels),
        })
        .map_err(|_| tr!("Wheel edits could not be sent"))?;
        return WheelCommand::new(wheel::COMMAND_TYPE_WHEEL_ALLOCATION, payload)
            .ok_or(tr!("Wheel edits could not be sent"));
    }
    if panel.dirty() {
        return Err(tr!("Save or refresh your pending Wheel edits first"));
    }
    let mutation = match intent {
        Intent::Reveal => {
            atelier
                .quality_quotes
                .iter()
                .find(|quote| quote.quality == panel.quality)
                .ok_or(tr!("Refresh current Atelier prices first"))?;
            atelier::Mutation::Reveal {
                quality: panel.quality,
            }
        }
        Intent::ToggleLock => {
            let gem = panel.selected_gem().ok_or(tr!("Select a gem first"))?;
            if panel.atelier_v2 {
                return gem_atelier::set_lock(occurrence, atelier.revision, gem.id, !gem.locked);
            }
            let payload = atelier::encode_set_lock(&atelier::SetLockRequest {
                occurrence,
                expected_revision: atelier.revision,
                gem: gem.id,
                locked: !gem.locked,
            })
            .map_err(|_| tr!("Gem lock change could not be sent"))?;
            return WheelCommand::new(atelier::COMMAND_TYPE_ATELIER_SET_LOCK, payload)
                .ok_or(tr!("Gem lock change could not be sent"));
        }
        Intent::ReplaceVessel | Intent::ClearVessel => {
            let board = panel
                .vessel_board
                .as_ref()
                .filter(|_| panel.atelier_v2)
                .ok_or("Gem Vessels are unavailable in this session")?;
            let slot = panel.vessel_slot;
            let gem = if intent == Intent::ReplaceVessel {
                let gem = panel.selected_gem().ok_or(tr!("Select a gem first"))?;
                if let Some(block) = gem_atelier::replace_block(board, gem, slot) {
                    return Err(block.reason());
                }
                Some(gem.id)
            } else {
                board
                    .slots
                    .get(usize::from(slot))
                    .and_then(|vessel| vessel.gem)
                    .ok_or("This vessel is already empty")?;
                None
            };
            return gem_atelier::replace_vessel(occurrence, board.wheel_revision, slot, gem);
        }
        Intent::Reshape => {
            if panel.reshape_offer.is_some() {
                return Err("Resolve the pending reshape offer first");
            }
            let gem = panel.selected_gem().ok_or(tr!("Select a gem first"))?;
            if let Some(block) = super::reshape_block(panel, gem) {
                return Err(block.reason());
            }
            if !panel.atelier_v2 {
                return Err(tr!("Mod reshaping is unavailable in this session"));
            }
            let position = super::reshape_position(panel, gem)
                .and_then(|position| u8::try_from(position).ok())
                .ok_or(tr!("Select a modifier of the gem first"))?;
            return gem_atelier::reshape(occurrence, atelier.revision, gem.id, position);
        }
        Intent::Dismantle => {
            let gem = panel.selected_gem().ok_or(tr!("Select a gem first"))?;
            if gem.vessel {
                return Err(tr!("Remove the gem from its vessel and save first"));
            }
            if gem.locked {
                return Err(tr!("Unlock the gem first"));
            }
            atelier
                .quality_quotes
                .iter()
                .find(|quote| quote.quality == gem.quality)
                .ok_or(tr!("Refresh current Atelier prices first"))?;
            atelier::Mutation::Dismantle { gem: gem.id }
        }
        Intent::GradeUp => {
            let (kind, mod_id) = panel
                .modifier
                .filter(|id| panel.modifiers().contains(id))
                .ok_or(tr!("Select a Workshop modifier first"))?;
            let grade = panel.grade(kind, mod_id);
            if grade >= 3 {
                return Err(tr!("This modifier is already Grade IV"));
            }
            atelier
                .grade_quotes
                .iter()
                .find(|quote| quote.kind == kind && quote.grade == grade + 1)
                .ok_or(tr!("Refresh current Workshop prices first"))?;
            atelier::Mutation::GradeUp { kind, mod_id }
        }
        _ => return Err(tr!("Unknown Wheel action")),
    };
    if panel.atelier_v2 {
        return gem_atelier::mutate(occurrence, atelier.revision, &mutation);
    }
    let payload = atelier::encode_mutate(&atelier::MutateRequest {
        occurrence,
        expected_revision: atelier.revision,
        mutation,
    })
    .map_err(|_| tr!("Atelier change could not be sent"))?;
    WheelCommand::new(atelier::COMMAND_TYPE_ATELIER_MUTATE, payload)
        .ok_or(tr!("Atelier change could not be sent"))
}

fn operation_refused(response: &WheelResponse) -> Option<bool> {
    match response.kind {
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION => wheel::decode_wheel_reply(&response.payload)
            .ok()
            .map(|v| v.refused),
        atelier::COMMAND_TYPE_ATELIER_QUERY
        | atelier::COMMAND_TYPE_ATELIER_SET_LOCK
        | atelier::COMMAND_TYPE_ATELIER_MUTATE => atelier::decode_reply(&response.payload)
            .ok()
            .map(|v| v.refused),
        _ => None,
    }
}

/// Query another character using the supplied Character UUID.
pub fn inspect_character(panel: &mut WheelPanel, identity: [u8; 16]) -> Option<WheelCommand> {
    presentation_request(
        panel,
        wire::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER,
        identity.to_vec(),
    )
}

/// Refresh the local revelation stage, cooldown and negotiated activation observation.
pub fn gift_status_query(panel: &mut WheelPanel) -> Option<WheelCommand> {
    let command = presentation_request(
        panel,
        wire::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS,
        Vec::new(),
    )?;
    panel.gift_status = None;
    panel.gift_status_refresh_at = None;
    panel.gift_activation = None;
    panel.gift_activation_feedback = None;
    Some(command)
}

fn presentation_request(
    panel: &mut WheelPanel,
    kind: u32,
    payload: Vec<u8>,
) -> Option<WheelCommand> {
    if !panel.selected || panel.pending.is_some() {
        return None;
    }
    let command = WheelCommand::new(kind, payload)?;
    panel.pending = Some(command.clone());
    panel.feedback = None;
    Some(command)
}

fn apply_presentation(panel: &mut WheelPanel, pending: &WheelCommand, response: &WheelResponse) {
    if pending.kind != response.kind {
        panel.feedback = Some("The response did not match this request");
        return;
    }
    if response.kind == wire::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER {
        panel.feedback = if response.status == CommandStatus::Rejected
            && response.payload == wire::WHEEL_INSPECT_REFUSAL
        {
            std::str::from_utf8(wire::WHEEL_INSPECT_REFUSAL).ok()
        } else {
            Some("Wheel inspection is unavailable")
        };
    } else {
        if response.status == CommandStatus::Accepted
            && let Ok(&[stage, millis @ ..]) =
                <&[u8; wire::GIFT_OF_LIFE_STATUS_BYTES]>::try_from(response.payload.as_slice())
            && stage <= 3
        {
            // The server sends the remaining cooldown in milliseconds (wheel_presentation.rs).
            let millis = u64::from_le_bytes(millis);
            panel.gift_status = Some((stage, millis.div_ceil(1000)));
            if stage > 0 {
                // A ready status can change on a hit. Read it again while the UI is open.
                // During a cooldown the next status is needed when it expires.
                let delay = if millis == 0 { 5_000 } else { millis };
                panel.gift_status_refresh_at =
                    std::time::Instant::now().checked_add(std::time::Duration::from_millis(delay));
            }
        } else {
            panel.feedback = Some("Gift of Life status is unavailable");
        }
        panel.gift_activation = response
            .gift_activation
            .as_ref()
            .and_then(|result| wheel::GiftActivationReply::decode(result.as_ref().ok()?));
        panel.gift_activation_feedback = match &response.gift_activation {
            Some(Err(CommandStatus::Rejected)) => {
                Some("Gift of Life activation record unavailable.")
            }
            Some(Err(_)) => {
                Some("Gift of Life activation lookup expired. Refresh status to retry.")
            }
            Some(Ok(_)) if panel.gift_activation.is_none() => {
                Some("The server returned an invalid Gift of Life activation record.")
            }
            _ => None,
        };
    }
}

/// Live queries replace the views. A paid reshape reply can also recover its own pending choice.
pub fn apply_result(panel: &mut WheelPanel, response: &WheelResponse) -> bool {
    let Some(pending) = panel.pending.take() else {
        return false;
    };
    if matches!(
        pending.kind,
        wire::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER | wire::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
    ) {
        apply_presentation(panel, &pending, response);
        return false;
    }
    panel.synchronized = false;
    // An absent or malformed optional query must never leave old balances
    // looking like the current result, or turn an unavailable value into zero.
    panel.confirmed_resources = None;
    panel.resources_rejected = false;
    if pending.kind != response.kind {
        if pending.mutation {
            panel.retry = Some(pending);
        }
        panel.feedback = Some(tr!(
            "The response did not match this request; refresh and retry"
        ));
        return false;
    }
    panel.resources_rejected = matches!(response.resources, Some(Err(CommandStatus::Rejected)));
    let detail_outcome = response.atelier_outcome(panel.reshape_choice_selected);
    let detail = detail_outcome.and_then(|(_, detail)| detail);
    let outcome = match response.status {
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => detail_outcome
            .map(|(refused, _)| refused)
            .or_else(|| operation_refused(response)),
        CommandStatus::Rejected => Some(true),
        CommandStatus::DuplicateOutcomeExpired => None,
    };
    let paid_reshape = (panel.reshape_choice_selected
        && pending.kind == atelier::v2::COMMAND_TYPE_ATELIER_V2_RESHAPE
        && response.status == CommandStatus::Accepted
        && outcome == Some(false))
    .then(|| atelier::v2::decode_reshape(&pending.payload).ok())
    .flatten();
    if pending.mutation
        && pending.kind == wheel::COMMAND_TYPE_WHEEL_ALLOCATION
        && outcome == Some(false)
        && panel.gift_status.take().is_some()
    {
        // The saved allocation can change the revelation stage shown for Gift of Life.
        panel.gift_status_refresh_at = Some(std::time::Instant::now());
    }
    let changed = pending.mutation;
    if pending.mutation {
        panel.retry = outcome.is_none().then_some(pending);
    }
    let resolves_reshape = response.kind == atelier::v2::COMMAND_TYPE_RESOLVE_RESHAPE;
    if resolves_reshape && outcome == Some(false) {
        panel.reshape_offer = None;
    }
    let rejected = response.status == CommandStatus::Rejected;
    let keep_reshape_hint = panel.feedback == Some(RESHAPE_REFRESH_HINT);
    panel.feedback = detail
        .map(|reason| crate::localization::tr(reason.reference_message()))
        .or_else(|| match outcome {
        Some(true) if rejected && !resolves_reshape => Some(tr!("The server refused the request")),
        Some(true) if resolves_reshape => {
            Some("The reshape choice was refused. You can still Keep a pending offer.")
        }
        Some(false) if keep_reshape_hint => Some(RESHAPE_REFRESH_HINT),
        // A read that worked changed nothing, so there is nothing to confirm.
        Some(false) => changed.then(|| tr!("The server confirmed the request")),
        Some(true) => Some(tr!(
            "The server refused the change; check Premium, points, location and resources"
        )),
        None => Some(tr!(
            "The outcome is not confirmed; Retry sends the same request without a second payment"
        )),
    });
    let atelier = response.atelier.as_ref().and_then(|result| {
        let bytes = result.as_ref().ok()?;
        if panel.atelier_v2 {
            let projection = gem_atelier::decode_reply(bytes, panel.reshape_choice_selected)?;
            Some((projection.atelier, Some(projection.board), projection.offer))
        } else {
            Some((atelier::decode_reply(bytes).ok()?, None, None))
        }
    });
    panel.atelier_feedback = match (&response.atelier, &atelier) {
        (Some(Err(CommandStatus::Rejected)), _) => Some("The server refused the Atelier refresh"),
        (Some(Err(_)), _) => Some("The Atelier refresh outcome is unavailable. Refresh again."),
        (Some(Ok(_)), None) => Some("The server returned an invalid Atelier view"),
        (_, Some((reply, _, _))) if reply.refused => {
            Some("Atelier is unavailable for this character. Check level, promotion and Premium.")
        }
        _ => None,
    };
    // A fresh server reply carries only its unresolved offer. A transport-level
    // duplicate can carry cached bytes, so only its live query may supply a choice.
    let paid_choice = atelier
        .is_none()
        .then(|| {
            let request = paid_reshape?;
            let projection =
                gem_atelier::decode_reply(&response.payload, panel.reshape_choice_selected)?;
            let offer = projection
                .offer
                .filter(|offer| offer.id == request.occurrence);
            (offer.is_some()
                || panel
                    .reshape_offer
                    .is_some_and(|old| old.id == request.occurrence))
            .then_some((projection.atelier, None, offer))
        })
        .flatten();
    if let Some((atelier, _, offer)) = atelier.as_ref().or(paid_choice.as_ref())
        && !atelier.refused
        && panel
            .confirmed_atelier
            .as_ref()
            .is_none_or(|old| atelier.revision >= old.revision)
        && panel
            .reshape_offer_grades
            .is_none_or(|(revision, _)| atelier.revision >= revision)
    {
        panel.reshape_offer = *offer;
        let grades = offer.map_or([0; 2], |offer| {
            let kind = u8::from(offer.position == 3);
            [offer.current, offer.draw].map(|id| super::state::atelier_grade(atelier, kind, id))
        });
        panel.reshape_offer_grades = Some((atelier.revision, grades));
    }
    let Some((wheel, (atelier, board, _))) = response
        .wheel
        .as_deref()
        .and_then(|bytes| wheel::decode_wheel_reply(bytes).ok())
        .zip(atelier)
    else {
        if !rejected && detail.is_none() && panel.atelier_feedback.is_none() {
            panel.feedback = Some(tr!(
                "The current view is unavailable; refresh before editing"
            ));
        }
        return false;
    };
    if wheel.refused || atelier.refused {
        if wheel.refused && !rejected && detail.is_none() {
            panel.feedback = Some(tr!(
                "Wheel or Atelier is unavailable for this character; check level, promotion and Premium"
            ));
        }
        return false;
    }
    if panel
        .confirmed_wheel
        .as_ref()
        .is_some_and(|old| wheel.revision < old.revision)
        || panel
            .confirmed_atelier
            .as_ref()
            .is_some_and(|old| atelier.revision < old.revision)
        || panel
            .reshape_offer_grades
            .is_some_and(|(revision, _)| atelier.revision < revision)
    {
        panel.feedback = Some(tr!(
            "The response is older than the current view; refresh again"
        ));
        return false;
    }
    let mut vessels = [None; 4];
    // With 483 the draft vessels mirror the first four Gem Vessel slots; gems carry their slot
    // (0-11) in `domain`.
    if let Some(board) = &board {
        for (draft, slot) in vessels.iter_mut().zip(&board.slots) {
            *draft = slot.gem;
        }
    }
    for gem in atelier.gems.iter().filter(|_| board.is_none()) {
        if gem.vessel {
            let Some(slot) = vessels.get_mut(usize::from(gem.domain)) else {
                return false;
            };
            if slot.replace(gem.id).is_some() {
                return false;
            }
        }
    }
    panel.points = wheel.points;
    panel.vessels = vessels;
    panel.confirmed_wheel = Some(wheel);
    panel.confirmed_atelier = Some(atelier);
    if let Some(board) = board {
        panel.reshape_context_observed_at = Some(std::time::Instant::now());
        panel.in_temple = Some(board.in_temple);
        panel.premium = Some(board.premium);
        panel.vessel_board = Some(board);
    }
    panel.confirmed_resources = response
        .resources
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .and_then(|bytes| resource_projection::decode_reply(bytes));
    panel.synchronized = true;
    if panel.selected_gem().is_none() {
        panel.gem = panel
            .confirmed_atelier
            .as_ref()
            .and_then(|state| state.gems.first())
            .map(|gem| gem.id);
    }
    if !panel
        .modifier
        .is_some_and(|id| panel.modifiers().contains(&id))
    {
        panel.modifier = panel.modifiers().first().copied();
    }
    true
}

/// Read-only executed modifiers from the existing Wheel/Atelier capability.
pub fn gem_presentation_query(
    p: &mut WheelPanel,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    super::gems::query(p)
}

/// Read-only graph and draft projection via the existing Wheel capability.
pub fn wheel_presentation_query(
    p: &mut WheelPanel,
) -> Option<oteryn_client_runtime::raw_feature::FeatureCommand> {
    super::diagram::query(p)
}
