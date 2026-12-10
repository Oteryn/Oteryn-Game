#![allow(clippy::expect_used)]

use super::*;
use crate::item_view::{
    ItemMoveSelection, MAX_ITEM_MOVE_RESULT_BYTES, decode_item_move_result_for,
    encode_item_move_result_for,
};
use crate::world_object::{
    MAX_USE_RESULT_BYTES, decode_use_result_with_gate, encode_use_result_with_gate,
};
use crate::world_spatial::{MAX_STEP_RESULT_BYTES, decode_step_result, encode_step_outcome};

const WITH: &[u32] = &[CAPABILITY_REFUSAL_DETAIL_V1];
const WITH_HOUSE: &[u32] = &[
    crate::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    crate::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_REFUSAL_DETAIL_V1,
    CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1,
];

/// Canary 47dfd51f `getReturnMessage` (`src/utils/tools.cpp`) and `key_door.lua:32`.
#[test]
fn refusal_detail_reference_messages_match_canary() {
    let expected = [
        (1, "Sorry, not possible."),
        (2, "Too far away."),
        (3, "There is not enough room."),
        (4, "This object is too heavy for you to carry."),
        (5, "You cannot take this object."),
        (6, "First go upstairs."),
        (7, "First go downstairs."),
        (8, "It is locked."),
        (9, "You are not invited to move items in this house."),
    ];
    assert_eq!(RefusalDetail::ALL.len(), expected.len());
    for (detail, (wire, text)) in RefusalDetail::ALL.into_iter().zip(expected) {
        assert_eq!(detail as u64, wire);
        assert_eq!(RefusalDetail::from_wire(wire), Some(detail));
        assert_eq!(detail.reference_message(), text);
    }
    assert_eq!(RefusalDetail::from_wire(0), None);
    assert_eq!(RefusalDetail::from_wire(u64::MAX), None);
}

/// The golden bytes: without capability 66 every result is the exact pre-66 payload; with it
/// field 15 follows.
#[test]
fn refusal_detail_golden_result_bytes() {
    let item = |selected: &[u32], outcome| {
        let mut bytes =
            encode_item_move_result_for(outcome, ItemMoveSelection::default()).expect("encodes");
        append_refusal_detail(&mut bytes, selected, RefusalDetail::of_item_move(outcome));
        bytes
    };
    assert_eq!(item(&[], ItemMoveOutcome::TooFar), [0x08, 0x03]);
    assert_eq!(item(&[61, 12], ItemMoveOutcome::NoRoom), [0x08, 0x05]);
    assert_eq!(
        item(WITH, ItemMoveOutcome::TooFar),
        [0x08, 0x03, 0x78, 0x02]
    );
    assert_eq!(
        item(WITH, ItemMoveOutcome::NoRoom),
        [0x08, 0x05, 0x78, 0x03]
    );
    assert_eq!(item(WITH, ItemMoveOutcome::Moved), [0x08, 0x01]);
    let used = |selected: &[u32], disposition| {
        let mut bytes = encode_use_result_with_gate(disposition, None).expect("encodes");
        append_refusal_detail(&mut bytes, selected, RefusalDetail::of_use(disposition));
        bytes
    };
    assert_eq!(used(&[], UseDisposition::TooFar), [0x08, 0x05]);
    assert_eq!(used(&[11], UseDisposition::Locked), [0x08, 0x0b]);
    assert_eq!(used(WITH, UseDisposition::Locked), [0x08, 0x0b, 0x78, 0x08]);
    assert_eq!(used(WITH, UseDisposition::Committed), [0x08, 0x01]);
    let step = |selected: &[u32], disposition| {
        let mut bytes = encode_step_outcome(selected, disposition, 0);
        append_refusal_detail(&mut bytes, selected, RefusalDetail::of_step(disposition));
        bytes
    };
    assert_eq!(step(&[], StepDisposition::Blocked), [0x08, 0x02]);
    assert_eq!(
        step(WITH, StepDisposition::Blocked),
        [0x08, 0x02, 0x78, 0x01]
    );
    assert_eq!(step(WITH, StepDisposition::Moved), [0x08, 0x01]);
}

/// `REFUSAL-DETAIL-RL-01`: the suffix is two bytes, unique, last and a known code; the rest
/// still decodes with the result's own strict decoder, which refuses field 15.
#[test]
fn refusal_detail_strict_suffix() {
    for detail in RefusalDetail::ALL {
        let mut bytes = vec![0x08, 0x03];
        let selected = if detail == RefusalDetail::HouseItemMoveDenied {
            WITH_HOUSE
        } else {
            WITH
        };
        append_refusal_detail(&mut bytes, selected, Some(detail));
        assert_eq!(bytes.len(), 2 + MAX_REFUSAL_DETAIL_BYTES);
        assert!(bytes.len() <= MAX_ITEM_MOVE_RESULT_BYTES + MAX_REFUSAL_DETAIL_BYTES);
        let (rest, split) = split_item_move_refusal_detail(&bytes).expect("splits");
        assert_eq!(split, Some(detail));
        assert_eq!(
            decode_item_move_result_for(rest, ItemMoveSelection::default()),
            Ok(ItemMoveOutcome::TooFar)
        );
    }
    assert_eq!(
        split_refusal_detail(&[0x08, 0x05]),
        Ok((&[0x08, 0x05][..], None))
    );
    assert_eq!(
        decode_use_result_with_gate(&[0x08, 0x05, 0x78, 0x02]),
        Err(crate::world_object::WorldObjectError::Malformed)
    );
    assert!(decode_step_result(&[0x08, 0x02, 0x78, 0x01]).is_err());
    assert!([0x08, 0x02, 0x78, 0x01].len() <= MAX_STEP_RESULT_BYTES + MAX_REFUSAL_DETAIL_BYTES);
    let largest = [0x08, 0x0d, 0x10, 0x7f, 0x78, 0x08];
    assert_eq!(
        largest.len(),
        MAX_USE_RESULT_BYTES + MAX_REFUSAL_DETAIL_BYTES
    );
    let (rest, detail) = split_refusal_detail(&largest).expect("splits");
    assert_eq!(detail, Some(RefusalDetail::DoorLocked));
    assert!(decode_use_result_with_gate(rest).is_ok());
    for refused in [
        &[0x08, 0x03, 0x78, 0x02, 0x78, 0x02][..],
        &[0x78, 0x02, 0x08, 0x03],
        &[0x08, 0x03, 0x78, 0x00],
        &[0x08, 0x03, 0x78, 0x0a],
        &[0x08, 0x03, 0x7a, 0x01, 0x00],
        &[0x08, 0x03, 0x78],
        &[0x08, 0x03, 0x78, 0x82],
    ] {
        assert_eq!(
            split_refusal_detail(refused),
            Err(CyclopediaWireError::Malformed),
            "{refused:02x?}"
        );
    }
}

#[test]
fn refusal_detail_maps_only_refusals() {
    assert_eq!(RefusalDetail::of_item_move(ItemMoveOutcome::Moved), None);
    assert_eq!(
        RefusalDetail::of_item_move(ItemMoveOutcome::NotPickupable),
        Some(RefusalDetail::CannotPickup)
    );
    assert_eq!(
        RefusalDetail::of_item_move(ItemMoveOutcome::Stale),
        Some(RefusalDetail::NotPossible)
    );
    assert_eq!(RefusalDetail::of_use(UseDisposition::Committed), None);
    assert_eq!(RefusalDetail::of_use(UseDisposition::Sealed), None);
    assert_eq!(RefusalDetail::of_step(StepDisposition::TooEarly), None);
    assert_eq!(RefusalDetail::of_step(StepDisposition::Rejected), None);
}

#[test]
fn command_refusal_detail_keeps_the_existing_legacy_codec() -> WireResult<()> {
    const WITH_COMMAND: &[u32] = &[
        CAPABILITY_REFUSAL_DETAIL_V1,
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
    ];
    for (reason, code) in [
        (RefusalDetail::Busy, 10),
        (RefusalDetail::InvalidRequest, 11),
        (RefusalDetail::AuthorityChanged, 12),
        (RefusalDetail::Unavailable, 13),
        (RefusalDetail::NoUsableMount, 14),
        (RefusalDetail::NoPlayerControl, 15),
        (RefusalDetail::RateLimited, 16),
        (RefusalDetail::BlackSkullModeRestricted, 17),
        (RefusalDetail::Pacified, 18),
        (RefusalDetail::TargetNotAllowed, 19),
        (RefusalDetail::NotInParty, 20),
        (RefusalDetail::NotPartyLeader, 21),
        (RefusalDetail::InvalidValuationItem, 22),
        (RefusalDetail::ValuationUnavailable, 23),
        (RefusalDetail::UnknownItem, 24),
        (RefusalDetail::CatalogueUnavailable, 25),
        (RefusalDetail::InvalidCursor, 26),
        (RefusalDetail::PendingAction, 27),
        (RefusalDetail::ContentUnavailable, 28),
        (RefusalDetail::FishingNoCatch, 29),
        (RefusalDetail::FishingMissingBait, 30),
        (RefusalDetail::Exhausted, 31),
        (RefusalDetail::PremiumRequired, 32),
        (RefusalDetail::AtelierIneligible, 33),
        (RefusalDetail::LocationRestricted, 34),
        (RefusalDetail::StaleRevision, 35),
        (RefusalDetail::ContentChanged, 36),
        (RefusalDetail::ResolvePendingChoice, 37),
        (RefusalDetail::GemUnavailable, 38),
        (RefusalDetail::GemLocked, 39),
        (RefusalDetail::GemInVessel, 40),
        (RefusalDetail::AtelierFull, 41),
        (RefusalDetail::MaxGrade, 42),
        (RefusalDetail::RequiredItemsUnavailable, 43),
        (RefusalDetail::InsufficientFunds, 44),
        (RefusalDetail::SlotLocked, 45),
        (RefusalDetail::WrongSlotState, 46),
        (RefusalDetail::NotOffered, 47),
        (RefusalDetail::AlreadySelected, 48),
        (RefusalDetail::QuoteChanged, 49),
        (RefusalDetail::InsufficientPreyCards, 50),
        (RefusalDetail::ReplayConflict, 51),
        (RefusalDetail::NotHouseOwner, 52),
        (RefusalDetail::InvalidNoticeWindow, 53),
        (RefusalDetail::MoveOutAlreadyPending, 54),
        (RefusalDetail::NoCancellableNotice, 55),
        (RefusalDetail::HouseSalePending, 56),
        (RefusalDetail::AccessDenied, 57),
    ] {
        let mut empty_reply = Vec::new();
        append_command_refusal_detail(&mut empty_reply, WITH, reason);
        append_command_refusal_detail(
            &mut empty_reply,
            &[CAPABILITY_COMMAND_REFUSAL_DETAIL_V1],
            reason,
        );
        assert!(empty_reply.is_empty());
        append_command_refusal_detail(&mut empty_reply, WITH_COMMAND, reason);
        assert_eq!(empty_reply, [0x78, code]);
        assert_eq!(
            split_command_refusal_detail(&empty_reply)?,
            (&[][..], Some(reason))
        );
        assert!(split_refusal_detail(&empty_reply).is_err());
        assert!(split_item_move_refusal_detail(&empty_reply).is_err());
    }

    for (disposition, expected) in [
        (UseDisposition::Rejected, &[0x08, 0x06, 0x78, 0x01][..]),
        (UseDisposition::NothingToUse, &[0x08, 0x02][..]),
    ] {
        let mut legacy = encode_use_result_with_gate(disposition, None)
            .map_err(|_| CyclopediaWireError::Malformed)?;
        let mut extended = legacy.clone();
        append_use_refusal_detail(&mut legacy, WITH, disposition, Some(RefusalDetail::Busy));
        assert_eq!(legacy, expected);
        append_use_refusal_detail(
            &mut extended,
            WITH_COMMAND,
            disposition,
            Some(RefusalDetail::Busy),
        );
        assert_eq!(
            split_command_refusal_detail(&extended)?,
            (&[0x08, disposition as u8][..], Some(RefusalDetail::Busy)),
        );
    }
    let mut committed = vec![0x08, 0x01];
    append_use_refusal_detail(
        &mut committed,
        WITH_COMMAND,
        UseDisposition::Committed,
        Some(RefusalDetail::Busy),
    );
    assert_eq!(committed, [0x08, 0x01]);
    for malformed in [
        &[0x78, 0x09][..],
        &[0x78, 0x7f],
        &[0x78, 0x00],
        &[0x78, 0x8a, 0x00],
        &[0x78, 0x0a, 0x78, 0x0b],
        &[0x78, 0x0a, 0x08, 0x06],
        &[0x7a, 0x01, 0x0a],
        &[0x78],
    ] {
        assert_eq!(
            split_command_refusal_detail(malformed),
            Err(CyclopediaWireError::Malformed)
        );
    }
    Ok(())
}

#[test]
fn ordinary_refusal_decoder_rejects_house_item_move_detail() {
    // Hotkey equip and other generic refusal consumers use this decoder.
    assert_eq!(
        split_refusal_detail(&[0x08, 0x0a, 0x78, 0x09]),
        Err(CyclopediaWireError::Malformed)
    );
}

#[test]
fn house_item_move_denied_detail_round_trips() -> WireResult<()> {
    let detail = Some(RefusalDetail::HouseItemMoveDenied);
    let mut bytes = vec![0x08, 0x09];
    append_refusal_detail(&mut bytes, &[], detail);
    assert_eq!(bytes, [0x08, 0x09]);

    let mut legacy = bytes.clone();
    append_refusal_detail(&mut legacy, WITH, detail);
    assert_eq!(legacy, [0x08, 0x09, 0x78, 0x01]);

    append_refusal_detail(&mut bytes, WITH_HOUSE, detail);
    assert_eq!(bytes, [0x08, 0x09, 0x78, 0x09]);
    let (payload, detail) = split_item_move_refusal_detail(&bytes)?;
    assert_eq!(payload, [0x08, 0x09]);
    assert_eq!(detail, Some(RefusalDetail::HouseItemMoveDenied));
    assert_eq!(RefusalDetail::from_wire(9), detail);
    Ok(())
}

/// Canary `actions.cpp:183`: `playerPos.z > pos.z` (the target is above) is `FIRSTGOUPSTAIRS`.
/// Native floors grow upwards, so an actor below the target has the smaller floor.
#[test]
fn refusal_detail_floor_split_follows_canary_can_use() {
    assert_eq!(
        RefusalDetail::of_floors(-1, 0),
        Some(RefusalDetail::FirstGoUpstairs)
    );
    assert_eq!(
        RefusalDetail::of_floors(0, -1),
        Some(RefusalDetail::FirstGoDownstairs)
    );
    assert_eq!(RefusalDetail::of_floors(-7, -7), None);
}

#[test]
fn refusal_detail_needs_capability_66() {
    let mut bytes = vec![0x08, 0x02];
    append_refusal_detail(
        &mut bytes,
        &[1, 2, 13, 61],
        Some(RefusalDetail::NotPossible),
    );
    assert_eq!(bytes, [0x08, 0x02]);
    append_refusal_detail(&mut bytes, WITH, None);
    assert_eq!(bytes, [0x08, 0x02]);
}

#[test]
fn negotiated_refusal_detail_check_follows_the_selected_carrier() {
    let native = [
        CAPABILITY_REFUSAL_DETAIL_V1,
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
    ];
    let legacy = [CAPABILITY_REFUSAL_DETAIL_V1];
    assert!(check_negotiated_refusal_detail(&[], &[]).is_ok());
    assert!(check_negotiated_refusal_detail(&[0x08, 0x01], &[]).is_ok());
    assert!(check_negotiated_refusal_detail(&[0x78, 0x1a], &native).is_ok());
    assert!(check_negotiated_refusal_detail(&[0x78, 0x1a], &legacy).is_err());
    assert!(check_negotiated_refusal_detail(&[0x78, 0x01], &legacy).is_ok());
    assert!(check_negotiated_refusal_detail(&[0x78, 0x01], &[]).is_err());
    assert!(check_negotiated_refusal_detail(&[0x78, 0x09], &legacy).is_err());
    assert!(check_negotiated_refusal_detail(&[0x78, 0x7f], &native).is_err());
    assert!(check_negotiated_refusal_detail(&[0x78, 0x1a, 0x08, 0x01], &native).is_err());
    // Another wire type belongs to the command's own decoder.
    assert!(check_negotiated_refusal_detail(&[0x0a, 0x01, 0x78], &[]).is_ok());
}

#[test]
fn negotiated_refusal_check_rejects_truncated_field_15() {
    for payload in [&[0x78][..], &[0x08, 0x03, 0x78, 0x82], &[0x7a, 0x00]] {
        assert_eq!(
            check_negotiated_refusal_detail(
                payload,
                &[
                    CAPABILITY_REFUSAL_DETAIL_V1,
                    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1
                ],
            ),
            Err(CyclopediaWireError::Malformed),
            "{payload:02x?}"
        );
    }
}
