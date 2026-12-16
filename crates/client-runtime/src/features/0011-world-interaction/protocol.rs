//! Context actions use the existing session commands and codecs.
use crate::imbue::{ImbueResponse, imbuement};
use item_look::{ItemLookIntent, ItemLookSelection, ItemLookTarget};
pub use oteryn_session::EntityRef;
pub use oteryn_session::world_context::{item_look, world_object};
use oteryn_session::{
    CommandStatus, GatedCommandResult, ItemHandle, Session, SessionError, SessionStream,
};
use world_object::WorldObjectTarget;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Position(oteryn_session::ActorPosition),
    Item(ItemHandle),
    Definition(std::num::NonZeroU32),
    Creature(oteryn_session::EntityRef),
    Object(WorldObjectTarget),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    UseWith,
    UseRune,
    UseOn(ItemHandle),
    UseDefinitionOn(std::num::NonZeroU32),
    Look,
    Use,
    Open,
    BedInteract,
    Bed(u8),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub position: oteryn_session::ActorPosition,
    pub binding: Option<([u8; 32], [u8; 32], u64)>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub target: Target,
    pub action: Action,
    pub selection: Option<Selection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Feedback(String),
    FishingRefusal(oteryn_session::refusal_detail::RefusalDetail),
    Imbuement(ImbueResponse),
    PotionUtterance(world_object::PotionUtterance),
    RewardGranted([u8; 16]),
    MultiOfflineTraining,
}

pub fn look_payload(target: &Target) -> Result<Vec<u8>, SessionError> {
    let target = match target {
        Target::Position(_) | Target::Definition(_) => return Err(SessionError::SessionUnusable),
        Target::Item(handle) => ItemLookTarget::Item(*handle),
        Target::Creature(entity) => ItemLookTarget::Creature(*entity),
        Target::Object(object) => ItemLookTarget::WorldObject(object.clone()),
    };
    item_look::encode_item_look_intent_for(
        ItemLookIntent { target },
        ItemLookSelection { extended: true },
    )
    .map_err(|_| SessionError::SessionUnusable)
}

pub fn bed_payload(handle: ItemHandle, skill: u8) -> Result<Vec<u8>, SessionError> {
    if !(1..=6).contains(&skill) {
        return Err(SessionError::SessionUnusable);
    }
    // Existing BedSleepIntentV1: nested ItemTargetV1 followed by training_skill.
    let target = oteryn_session::item_view::encode_item_target(handle);
    let mut payload = vec![
        10,
        u8::try_from(target.len()).map_err(|_| SessionError::SessionUnusable)?,
    ];
    payload.extend(target);
    payload.extend([16, skill]);
    Ok(payload)
}

pub use crate::item_use::use_with_payload;

/// A native position in the raw domain-1 wire frame.
pub(super) const fn wire_floor(
    position: oteryn_session::ActorPosition,
) -> oteryn_session::ActorPosition {
    oteryn_session::ActorPosition {
        floor: position.floor.saturating_neg(),
        ..position
    }
}

#[path = "state.rs"]
mod state;
pub use state::item_current;

pub async fn send<S: SessionStream>(
    session: &mut Session<S>,
    command: &Command,
) -> Result<String, SessionError> {
    send_framed(session, command, false).await
}

pub async fn send_framed<S: SessionStream>(
    session: &mut Session<S>,
    command: &Command,
    raw_wire: bool,
) -> Result<String, SessionError> {
    Ok(
        match send_framed_response(session, command, raw_wire).await? {
            Response::Feedback(text) => text,
            Response::FishingRefusal(reason) => reason.reference_message().into(),
            Response::Imbuement(_) => "Imbuement shrine opened".into(),
            Response::PotionUtterance(utterance) => utterance.text().into(),
            Response::MultiOfflineTraining => "Choose characters for offline training".into(),
            Response::RewardGranted(_) => "You found a reward.".into(),
        },
    )
}

// Names for the shared USE result come from the dispatched source, since its
// handle can disappear from the inventory when the result commits.
fn item_use_feedback<S: SessionStream>(
    session: &Session<S>,
    command: &Command,
) -> Option<(&'static str, &'static str)> {
    match (&command.target, command.action) {
        (Target::Object(_) | Target::Item(_), Action::UseOn(handle))
            if command.selection.is_some()
                && session
                    .is_selected(oteryn_session::world_context::fishing::CAPABILITY_FISHING_V1)
                && matches!(
                    state::carried_item(session, handle)?.appearance_id,
                    3483 | 9306
                ) =>
        {
            Some(("Fishing", "you caught a fish"))
        }
        (Target::Item(handle), Action::Use)
            if session.is_selected(
                oteryn_session::world_context::coin_conversion::CAPABILITY_COIN_CONVERSION_V1,
            ) =>
        {
            let item = state::carried_item(session, *handle)?;
            let converted = match (item.appearance_id, item.count.get()) {
                (3031, _) => "100 gold coins became 1 platinum coin",
                (3035, 100) => "100 platinum coins became 1 crystal coin",
                (3035, _) => "1 platinum coin became 100 gold coins",
                (3043, _) => "1 crystal coin became 100 platinum coins",
                _ => return None,
            };
            Some(("Coin conversion", converted))
        }
        _ => None,
    }
}

/// Send a context action and retain any view data returned with its response.
/// With `raw_wire`, the session's domain-1 frame negates floors: spatial entities
/// and position targets use that frame, while map tiles stay native.
pub async fn send_framed_response<S: SessionStream>(
    session: &mut Session<S>,
    command: &Command,
    raw_wire: bool,
) -> Result<Response, SessionError> {
    // The session task continues receiving while the native popup owns the UI loop.
    // Drain already-readable pushes before consulting the session's current stores.
    session
        .service_liveness(std::time::Duration::from_millis(1))
        .await?;
    if !state::current(session, command, raw_wire) {
        return Ok(Response::Feedback("Target changed".into()));
    }
    let item_feedback = item_use_feedback(session, command);
    let label = match command.action {
        Action::UseWith | Action::UseRune | Action::UseOn(_) | Action::UseDefinitionOn(_) => {
            "Use with"
        }
        Action::Look => "Look",
        Action::Use => "Use",
        Action::Open => "Open",
        Action::BedInteract | Action::Bed(_) => "Bed",
    };
    let label = item_feedback.map_or(label, |(label, _)| label);
    let result = match (&command.target, command.action) {
        (_, Action::UseOn(_) | Action::UseDefinitionOn(_)) => {
            if !session.is_selected(15)
                || matches!(command.target, Target::Position(_)) && !session.is_selected(22)
                || matches!(command.target, Target::Item(_) | Target::Object(_))
                    && !session.is_selected(11)
            {
                return Ok(Response::Feedback("Use with unavailable".into()));
            }
            let target = match command.target {
                Target::Position(position) if raw_wire => Target::Position(wire_floor(position)),
                ref other => other.clone(),
            };
            let source = match command.action {
                Action::UseOn(handle) => world_object::UseTarget::Item(handle),
                Action::UseDefinitionOn(definition) => {
                    world_object::UseTarget::ItemByDefinition(definition)
                }
                _ => return Ok(Response::Feedback("Use with unavailable".into())),
            };
            let Ok(payload) = crate::item_use::shortcut_payload(source, Some(&target)) else {
                return Ok(Response::Feedback("Use with: invalid target".into()));
            };
            session.world_context_use(&payload).await?
        }
        (_, Action::Look) => {
            let Ok(payload) = look_payload(&command.target) else {
                return Ok(Response::Feedback("Look unavailable".into()));
            };
            session.gated_command(28, 30, &payload).await?
        }
        (Target::Definition(definition), Action::Use) if session.is_selected(15) => {
            let source = world_object::UseTarget::ItemByDefinition(*definition);
            session
                .world_context_use(&crate::item_use::shortcut_payload(source, None)?)
                .await?
        }
        (Target::Item(handle), Action::Use | Action::Open | Action::BedInteract) => {
            if !session.is_selected(4) {
                return Ok(Response::Feedback(format!("{label} unavailable")));
            }
            session
                .world_context_use(&world_object::encode_use_item_intent(*handle))
                .await?
        }
        (Target::Object(object), Action::Use | Action::Open | Action::BedInteract) => {
            let Ok(payload) = world_object::encode_use_intent(object) else {
                return Ok(Response::Feedback(format!("{label} unavailable")));
            };
            session.world_context_use(&payload).await?
        }
        (Target::Item(handle), Action::Bed(skill @ 1..=6)) => {
            let Ok(payload) = bed_payload(*handle, skill) else {
                return Ok(Response::Feedback("Bed unavailable".into()));
            };
            session.gated_command(11, 31, &payload).await?
        }
        _ => return Ok(Response::Feedback(format!("{label} unavailable"))),
    };
    // The exchange discards delayed replays for earlier command IDs. Present only
    // optional fields on this command's own accepted USE result.
    if !matches!(command.action, Action::Look | Action::Bed(_))
        && result.status == CommandStatus::Accepted
        && let Ok(receipt) = session.decode_use_receipt(&result.payload)
    {
        if let Some(utterance) = receipt.utterance {
            return Ok(Response::PotionUtterance(utterance));
        }
        if let Some(reward) = receipt.reward {
            return Ok(Response::RewardGranted(reward));
        }
    }
    Ok(decode_response(
        command,
        label,
        &result,
        session.selected_capabilities(),
        item_feedback.map(|(_, committed)| committed),
    ))
}

fn decode_response(
    command: &Command,
    label: &str,
    result: &GatedCommandResult,
    selected_capabilities: &[u32],
    item_committed: Option<&str>,
) -> Response {
    if command.action != Action::Look
        && matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::Rejected | CommandStatus::DuplicateReplay
        )
        && let Some(detail) = use_refusal(&result.payload, selected_capabilities)
    {
        use oteryn_session::refusal_detail::RefusalDetail;
        return match detail {
            RefusalDetail::FishingNoCatch | RefusalDetail::FishingMissingBait => {
                Response::FishingRefusal(detail)
            }
            _ => Response::Feedback(detail.reference_message().into()),
        };
    }
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        if item_committed.is_some()
            && result.status == CommandStatus::Rejected
            && world_object::decode_use_result(&result.payload)
                == Ok(world_object::UseDisposition::Rejected)
        {
            return Response::Feedback(format!("{label}: refused"));
        }
        return Response::Feedback(format!("{label} refused"));
    }
    if command.action == Action::Look {
        return Response::Feedback(
            match item_look::decode_item_look_result_for(
                &result.payload,
                ItemLookSelection { extended: true },
            ) {
                Ok(item_look::ItemLookResult::Text(text)) => text,
                Ok(item_look::ItemLookResult::Refused(reason)) => match reason {
                    item_look::ItemLookRefusal::NotAvailable => "Look: target unavailable",
                    item_look::ItemLookRefusal::NotVisible => "Look: target is not visible",
                    item_look::ItemLookRefusal::NotReachable => "Look: target is out of reach",
                    item_look::ItemLookRefusal::RateLimited => {
                        "Look: please wait before looking again"
                    }
                }
                .into(),
                Err(_) => "Look: unknown result".into(),
            },
        );
    }
    use world_object::UseDisposition;
    let Ok((disposition, _)) = world_object::decode_use_result_with_gate(&result.payload) else {
        if matches!(command.target, Target::Object(_))
            && matches!(
                command.action,
                Action::Use | Action::Open | Action::BedInteract
            )
            && selected_capabilities.contains(&imbuement::CAPABILITY_IMBUE_V1)
        {
            let decoded = if selected_capabilities
                .contains(&imbuement::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1)
            {
                imbuement::decode_imbuement_reply_with_success(&result.payload)
            } else {
                imbuement::decode_imbuement_reply(&result.payload).map(|reply| (reply, Vec::new()))
            };
            if let Ok((reply, success)) = decoded
                && reply.window.is_some()
            {
                return Response::Imbuement(ImbueResponse {
                    status: result.status,
                    reply: Some(reply),
                    success,
                });
            }
        }
        return Response::Feedback(format!("{label}: unknown result"));
    };
    if disposition == UseDisposition::MultiOfflineTraining
        && result.status == CommandStatus::Accepted
        && matches!(command.action, Action::Use | Action::Open)
        && matches!(command.target, Target::Object(_))
        && selected_capabilities.contains(&world_object::CAPABILITY_MULTI_OFFLINE_TRAINING_V1)
    {
        return Response::MultiOfflineTraining;
    }
    let text = match disposition {
        UseDisposition::MultiOfflineTraining => "unknown result",
        UseDisposition::Committed => item_committed.unwrap_or("completed"),
        UseDisposition::BedChooseSkill => "choose an offline training skill in the server dialog",
        UseDisposition::BedOccupied => "this bed is occupied",
        UseDisposition::BedWoken => "sleeper woke",
        UseDisposition::OfflineTraining => "offline training started",
        UseDisposition::TooFar => "move closer",
        UseDisposition::StaleState => "target changed",
        UseDisposition::NothingToUse if label == "Fishing" => "nothing caught",
        UseDisposition::NothingToUse => "nothing to use here",
        UseDisposition::RequirementNotMet => "requirements not met",
        UseDisposition::PremiumRequired => {
            return Response::Feedback("You need a premium account.".into());
        }
        UseDisposition::Exhausted => "exhausted",
        UseDisposition::Full => "already full",
        UseDisposition::NoTarget => "no target",
        UseDisposition::TargetIllegal => "illegal target or blocked line of sight",
        UseDisposition::ProtectionZone | UseDisposition::PzBlocked => "protection zone",
        UseDisposition::Locked => "locked",
        UseDisposition::KeyMismatch => "wrong key",
        UseDisposition::Sealed => "sealed",
        UseDisposition::NotMovable => "item cannot move",
        UseDisposition::NoRoom => "no room",
        UseDisposition::NotPossible => "not possible",
        UseDisposition::Occupied => "occupied",
        UseDisposition::Rejected => "refused",
    };
    Response::Feedback(format!("{label}: {text}"))
}

#[cfg(test)]
#[path = "tests/e2e_i03.rs"]
mod e2e_i03;

#[cfg(test)]
#[path = "tests/e2e_s07.rs"]
mod e2e_s07;

#[cfg(test)]
#[path = "tests/shrine_use_tests.rs"]
mod shrine_use_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multi_training_offer_requires_negotiated_accepted_world_use() -> Result<(), SessionError> {
        let command = Command {
            target: Target::Object(WorldObjectTarget {
                placement: vec![1; 40],
                expected_revision: 1,
            }),
            action: Action::Use,
            selection: None,
        };
        let mut result = GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: world_object::encode_use_result(
                world_object::UseDisposition::MultiOfflineTraining,
            )?,
        };
        let capability = world_object::CAPABILITY_MULTI_OFFLINE_TRAINING_V1;
        assert_eq!(
            decode_response(&command, "Use", &result, &[capability], None),
            Response::MultiOfflineTraining
        );
        assert_ne!(
            decode_response(&command, "Use", &result, &[], None),
            Response::MultiOfflineTraining
        );
        for status in [CommandStatus::Rejected, CommandStatus::DuplicateReplay] {
            result.status = status;
            assert_ne!(
                decode_response(&command, "Use", &result, &[capability], None),
                Response::MultiOfflineTraining
            );
        }
        Ok(())
    }

    #[test]
    fn bed_payload_keeps_handle_and_all_six_existing_skills() -> Result<(), SessionError> {
        for skill in 1..=6 {
            let intent = oteryn_session::world_context::bed::decode_bed_sleep_intent(&bed_payload(
                ItemHandle::MAX,
                skill,
            )?)
            .map_err(|_| SessionError::SessionUnusable)?;
            assert_eq!((intent.target, intent.skill), (ItemHandle::MAX, skill));
        }
        assert!(bed_payload(ItemHandle::MIN, 0).is_err());
        assert!(bed_payload(ItemHandle::MIN, 7).is_err());
        Ok(())
    }
    #[test]
    fn look_keeps_native_creature_identity_and_object_revision() -> Result<(), SessionError> {
        for target in [
            Target::Item(ItemHandle::MIN),
            Target::Creature(oteryn_session::EntityRef {
                identity: [9; 16],
                generation: 7,
            }),
            Target::Object(WorldObjectTarget {
                placement: vec![1; 40],
                expected_revision: 42,
            }),
        ] {
            let decoded = item_look::decode_item_look_intent_for(
                &look_payload(&target)?,
                ItemLookSelection { extended: true },
            )
            .map_err(|_| SessionError::SessionUnusable)?;
            assert_eq!(
                decoded.target,
                match target {
                    Target::Position(_) | Target::Definition(_) =>
                        return Err(SessionError::SessionUnusable),
                    Target::Item(handle) => ItemLookTarget::Item(handle),
                    Target::Creature(entity) => ItemLookTarget::Creature(entity),
                    Target::Object(object) => ItemLookTarget::WorldObject(object),
                }
            );
        }
        Ok(())
    }
}

fn use_refusal(
    payload: &[u8],
    selected_capabilities: &[u32],
) -> Option<oteryn_session::refusal_detail::RefusalDetail> {
    use oteryn_session::refusal_detail as wire;
    let (payload, detail) = if wire::command_refusal_detail_selected(selected_capabilities) {
        wire::split_command_refusal_detail(payload)
    } else if selected_capabilities.contains(&wire::CAPABILITY_REFUSAL_DETAIL_V1) {
        wire::split_refusal_detail(payload)
    } else {
        return None;
    }
    .ok()?;
    let (disposition, _) = world_object::decode_use_result_with_gate(payload).ok()?;
    if !wire::use_can_carry_refusal_detail(disposition) {
        return None;
    }
    detail.filter(|detail| {
        !matches!(
            detail,
            wire::RefusalDetail::FishingNoCatch | wire::RefusalDetail::FishingMissingBait
        ) || disposition == world_object::UseDisposition::NothingToUse
    })
}
#[cfg(test)]
mod refusal_tests {
    use super::*;
    #[test]
    fn look_response_presents_each_server_refusal() -> Result<(), SessionError> {
        use item_look::ItemLookRefusal;
        let command = Command {
            target: Target::Item(ItemHandle::MIN),
            action: Action::Look,
            selection: None,
        };
        for (reason, message) in [
            (ItemLookRefusal::NotAvailable, "Look: target unavailable"),
            (ItemLookRefusal::NotVisible, "Look: target is not visible"),
            (
                ItemLookRefusal::NotReachable,
                "Look: target is out of reach",
            ),
            (
                ItemLookRefusal::RateLimited,
                "Look: please wait before looking again",
            ),
        ] {
            let payload = item_look::encode_item_look_result_for(
                &item_look::ItemLookResult::Refused(reason),
                ItemLookSelection { extended: true },
            )
            .map_err(|_| SessionError::SessionUnusable)?;
            let result = GatedCommandResult {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload,
            };
            assert_eq!(
                decode_response(&command, "Look", &result, &[28], None),
                Response::Feedback(message.into())
            );
        }
        Ok(())
    }

    #[test]
    fn use_flow_rejects_house_move_detail() {
        let command = Command {
            target: Target::Item(ItemHandle::MIN),
            action: Action::Use,
            selection: None,
        };
        let result = GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Rejected,
            server_sequence: 1,
            payload: vec![8, 5, 120, 9],
        };
        for selected in [&[66][..], &[66, 740]] {
            assert_eq!(
                decode_response(&command, "Use", &result, selected, None),
                Response::Feedback("Use refused".into())
            );
        }
    }

    #[test]
    fn fishing_refusals_preserve_the_negotiated_reason() {
        use oteryn_session::refusal_detail::RefusalDetail;
        let command = Command {
            target: Target::Item(ItemHandle::MIN),
            action: Action::Use,
            selection: None,
        };
        for detail in [
            RefusalDetail::FishingNoCatch,
            RefusalDetail::FishingMissingBait,
        ] {
            let result = GatedCommandResult {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: vec![
                    8,
                    world_object::UseDisposition::NothingToUse as u8,
                    120,
                    detail as u8,
                ],
            };
            assert_eq!(
                decode_response(&command, "Fishing", &result, &[66, 744], None),
                Response::FishingRefusal(detail)
            );
            let legacy = GatedCommandResult {
                payload: result.payload[..2].to_vec(),
                ..result
            };
            assert_eq!(
                decode_response(&command, "Fishing", &legacy, &[66], None),
                Response::Feedback("Fishing: nothing caught".into())
            );
        }
    }

    #[test]
    fn use_flow_presents_every_negotiated_refusal_detail() {
        use oteryn_session::refusal_detail::{
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        };
        let legacy = [CAPABILITY_REFUSAL_DETAIL_V1];
        for detail in RefusalDetail::ALL {
            let expected = if detail == RefusalDetail::HouseItemMoveDenied {
                RefusalDetail::NotPossible
            } else {
                detail
            };
            let mut payload = vec![8, 5];
            oteryn_session::refusal_detail::append_refusal_detail(
                &mut payload,
                &legacy,
                Some(detail),
            );
            assert_eq!(use_refusal(&payload, &legacy), Some(expected));
            assert_eq!(use_refusal(&payload, &[]), None);
        }
        let selected = [
            CAPABILITY_REFUSAL_DETAIL_V1,
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
        ];
        let busy = [
            8,
            world_object::UseDisposition::Rejected as u8,
            120,
            RefusalDetail::Busy as u8,
        ];
        assert_eq!(use_refusal(&busy, &legacy), None);
        assert_eq!(use_refusal(&busy, &selected), Some(RefusalDetail::Busy));
    }
}
