//! `REFUSAL_DETAIL_V1` (PARITY-REFUSAL-DETAIL-1; schema in
//! `docs/contracts/protocol-oteryn/v1/refusal_detail_v1.proto`). Capability 66 owns no command
//! type or domain: it appends field 15, a [`RefusalDetail`], to a refused step, use or item move
//! result. Without capability 66 nothing is appended, so those results keep their bytes. The
//! client decodes with [`split_refusal_detail`] and hands the rest to the result's own strict
//! decoder, which still refuses field 15. Capability 744 extends the carrier to
//! refusal reasons that need a separate negotiation from the legacy details.

use crate::charm_wire::{CyclopediaWireError, WireResult, push_varint_field, read_varint};
use crate::item_view::ItemMoveOutcome;
use crate::world_object::UseDisposition;
use crate::world_spatial::StepDisposition;

/// Registered capability `REFUSAL_DETAIL_V1`; offered only by a node serving a bundle World.
pub const CAPABILITY_REFUSAL_DETAIL_V1: u32 = 66;

/// Allows the House item move denial detail on command 9.
pub const CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1: u32 = 740;
/// Allows command refusal details on results that opt into the extension.
pub const CAPABILITY_COMMAND_REFUSAL_DETAIL_V1: u32 = 744;
pub const CAPABILITY_COMMAND_REFUSAL_DETAIL_V1_REQUIRES: &[u32] = &[CAPABILITY_REFUSAL_DETAIL_V1];
/// The result field that carries the detail.
pub const REFUSAL_DETAIL_FIELD: u64 = 15;
/// `REFUSAL-DETAIL-RL-01`: field 15 is one tag byte and one value byte.
pub const MAX_REFUSAL_DETAIL_BYTES: usize = 2;

/// `RefusalDetailV1`: shared player-action refusals and negotiated command refusal reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalDetail {
    NotPossible = 1,
    TooFarAway = 2,
    NotEnoughRoom = 3,
    NotEnoughCapacity = 4,
    CannotPickup = 5,
    FirstGoUpstairs = 6,
    FirstGoDownstairs = 7,
    DoorLocked = 8,
    /// The actor is not invited to move items owned by this House tile.
    HouseItemMoveDenied = 9,
    Busy = 10,
    InvalidRequest = 11,
    AuthorityChanged = 12,
    Unavailable = 13,
    NoUsableMount = 14,
    NoPlayerControl = 15,
    RateLimited = 16,
    BlackSkullModeRestricted = 17,
    Pacified = 18,
    TargetNotAllowed = 19,
    NotInParty = 20,
    NotPartyLeader = 21,
    InvalidValuationItem = 22,
    ValuationUnavailable = 23,
    UnknownItem = 24,
    CatalogueUnavailable = 25,
    InvalidCursor = 26,
    PendingAction = 27,
    ContentUnavailable = 28,
    FishingNoCatch = 29,
    FishingMissingBait = 30,
    Exhausted = 31,
    PremiumRequired = 32,
    AtelierIneligible = 33,
    LocationRestricted = 34,
    StaleRevision = 35,
    ContentChanged = 36,
    ResolvePendingChoice = 37,
    GemUnavailable = 38,
    GemLocked = 39,
    GemInVessel = 40,
    AtelierFull = 41,
    MaxGrade = 42,
    RequiredItemsUnavailable = 43,
    InsufficientFunds = 44,
    SlotLocked = 45,
    WrongSlotState = 46,
    NotOffered = 47,
    AlreadySelected = 48,
    QuoteChanged = 49,
    InsufficientPreyCards = 50,
    ReplayConflict = 51,
    NotHouseOwner = 52,
    InvalidNoticeWindow = 53,
    MoveOutAlreadyPending = 54,
    NoCancellableNotice = 55,
    HouseSalePending = 56,
    AccessDenied = 57,
}

impl RefusalDetail {
    /// The legacy details selected by capabilities 66 and 740.
    pub const ALL: [Self; 9] = [
        Self::NotPossible,
        Self::TooFarAway,
        Self::NotEnoughRoom,
        Self::NotEnoughCapacity,
        Self::CannotPickup,
        Self::FirstGoUpstairs,
        Self::FirstGoDownstairs,
        Self::DoorLocked,
        Self::HouseItemMoveDenied,
    ];

    pub const fn from_wire(value: u64) -> Option<Self> {
        Some(match value {
            1 => Self::NotPossible,
            2 => Self::TooFarAway,
            3 => Self::NotEnoughRoom,
            4 => Self::NotEnoughCapacity,
            5 => Self::CannotPickup,
            6 => Self::FirstGoUpstairs,
            7 => Self::FirstGoDownstairs,
            8 => Self::DoorLocked,
            9 => Self::HouseItemMoveDenied,
            10 => Self::Busy,
            11 => Self::InvalidRequest,
            12 => Self::AuthorityChanged,
            13 => Self::Unavailable,
            14 => Self::NoUsableMount,
            15 => Self::NoPlayerControl,
            16 => Self::RateLimited,
            17 => Self::BlackSkullModeRestricted,
            18 => Self::Pacified,
            19 => Self::TargetNotAllowed,
            20 => Self::NotInParty,
            21 => Self::NotPartyLeader,
            22 => Self::InvalidValuationItem,
            23 => Self::ValuationUnavailable,
            24 => Self::UnknownItem,
            25 => Self::CatalogueUnavailable,
            26 => Self::InvalidCursor,
            27 => Self::PendingAction,
            28 => Self::ContentUnavailable,
            29 => Self::FishingNoCatch,
            30 => Self::FishingMissingBait,
            31 => Self::Exhausted,
            32 => Self::PremiumRequired,
            33 => Self::AtelierIneligible,
            34 => Self::LocationRestricted,
            35 => Self::StaleRevision,
            36 => Self::ContentChanged,
            37 => Self::ResolvePendingChoice,
            38 => Self::GemUnavailable,
            39 => Self::GemLocked,
            40 => Self::GemInVessel,
            41 => Self::AtelierFull,
            42 => Self::MaxGrade,
            43 => Self::RequiredItemsUnavailable,
            44 => Self::InsufficientFunds,
            45 => Self::SlotLocked,
            46 => Self::WrongSlotState,
            47 => Self::NotOffered,
            48 => Self::AlreadySelected,
            49 => Self::QuoteChanged,
            50 => Self::InsufficientPreyCards,
            51 => Self::ReplayConflict,
            52 => Self::NotHouseOwner,
            53 => Self::InvalidNoticeWindow,
            54 => Self::MoveOutAlreadyPending,
            55 => Self::NoCancellableNotice,
            56 => Self::HouseSalePending,
            57 => Self::AccessDenied,
            _ => return None,
        })
    }

    const fn requires_command_refusal_detail(self) -> bool {
        self as u64 > Self::HouseItemMoveDenied as u64
    }

    /// Default feedback for a refusal. Legacy text follows Canary's return messages.
    pub const fn reference_message(self) -> &'static str {
        match self {
            Self::NotPossible => "Sorry, not possible.",
            Self::TooFarAway => "Too far away.",
            Self::NotEnoughRoom => "There is not enough room.",
            Self::NotEnoughCapacity => "This object is too heavy for you to carry.",
            Self::CannotPickup => "You cannot take this object.",
            Self::FirstGoUpstairs => "First go upstairs.",
            Self::FirstGoDownstairs => "First go downstairs.",
            Self::DoorLocked => "It is locked.",
            Self::HouseItemMoveDenied => "You are not invited to move items in this house.",
            Self::Busy => "The server is busy. Try again shortly.",
            Self::InvalidRequest => "The request was invalid.",
            Self::AuthorityChanged => "You no longer have control for this action.",
            Self::Unavailable => "This action is temporarily unavailable.",
            Self::NoUsableMount => "You have no usable mount.",
            Self::NoPlayerControl => "You do not have control of your character.",
            Self::RateLimited => "You are sending requests too quickly. Try again shortly.",
            Self::BlackSkullModeRestricted => {
                "You cannot change this fight mode while you have a black skull."
            }
            Self::Pacified => "You are pacified.",
            Self::TargetNotAllowed => "You cannot attack this target.",
            Self::NotInParty => "You are not in a party.",
            Self::NotPartyLeader => "Only the party leader can do this.",
            Self::InvalidValuationItem => "This item cannot be used for party valuation.",
            Self::ValuationUnavailable => "Party valuation is temporarily unavailable.",
            Self::UnknownItem => "The requested item is unknown.",
            Self::CatalogueUnavailable => "The catalogue is temporarily unavailable.",
            Self::InvalidCursor => {
                "This page is no longer available. Start again from the first page."
            }
            Self::PendingAction => "Wait for the pending action to finish.",
            Self::ContentUnavailable => "The required content is unavailable.",
            Self::FishingNoCatch => "You did not catch anything.",
            Self::FishingMissingBait => "You do not have the required bait.",
            Self::Exhausted => "You are exhausted.",
            Self::PremiumRequired => "You need a Premium Account to do this.",
            Self::AtelierIneligible => "You do not meet the requirements to use the Atelier.",
            Self::LocationRestricted => "You cannot do this here.",
            Self::StaleRevision => "The displayed state is out of date. Refresh and try again.",
            Self::ContentChanged => "The content has changed. Refresh and try again.",
            Self::ResolvePendingChoice => "Resolve the pending choice first.",
            Self::GemUnavailable => "This gem is no longer available.",
            Self::GemLocked => "This gem is locked.",
            Self::GemInVessel => "This gem is in a vessel.",
            Self::AtelierFull => "The Atelier is full.",
            Self::MaxGrade => "This gem is already at its maximum grade.",
            Self::RequiredItemsUnavailable => "The required items are unavailable.",
            Self::InsufficientFunds => "You do not have enough funds.",
            Self::SlotLocked => "This Prey slot is locked.",
            Self::WrongSlotState => "This action is unavailable in the current Prey slot state.",
            Self::NotOffered => "This choice is not on offer.",
            Self::AlreadySelected => "This creature is already selected in another Prey slot.",
            Self::QuoteChanged => "The price has changed. Review the new quote.",
            Self::InsufficientPreyCards => "You do not have enough Prey cards.",
            Self::ReplayConflict => "This request conflicts with an earlier request.",
            Self::NotHouseOwner => "Only the house owner can do this.",
            Self::InvalidNoticeWindow => {
                "The requested move-out date is outside the notice window."
            }
            Self::MoveOutAlreadyPending => "A move-out notice is already pending.",
            Self::NoCancellableNotice => "There is no move-out notice to cancel.",
            Self::HouseSalePending => "A house sale is pending.",
            Self::AccessDenied => "You do not have permission to do this.",
        }
    }

    /// The detail of an item move result whose outcome names its cause. `NOT_OWNER` and
    /// `REQUIREMENT_NOT_MET` carry no detail: their Canary text depends on state the result
    /// does not hold.
    pub const fn of_item_move(outcome: ItemMoveOutcome) -> Option<Self> {
        match outcome {
            ItemMoveOutcome::TooFar => Some(Self::TooFarAway),
            ItemMoveOutcome::NoRoom | ItemMoveOutcome::NoBackpack => Some(Self::NotEnoughRoom),
            ItemMoveOutcome::NotPickupable => Some(Self::CannotPickup),
            ItemMoveOutcome::Stale
            | ItemMoveOutcome::NotSupported
            | ItemMoveOutcome::Rejected
            | ItemMoveOutcome::SlotMismatch
            | ItemMoveOutcome::Blocked => Some(Self::NotPossible),
            ItemMoveOutcome::Moved
            | ItemMoveOutcome::NotOwner
            | ItemMoveOutcome::RequirementNotMet => None,
        }
    }

    /// The detail of a `USE` result whose disposition names its cause.
    pub const fn of_use(disposition: UseDisposition) -> Option<Self> {
        match disposition {
            UseDisposition::TooFar => Some(Self::TooFarAway),
            UseDisposition::Rejected | UseDisposition::NotPossible => Some(Self::NotPossible),
            UseDisposition::Locked => Some(Self::DoorLocked),
            UseDisposition::NoRoom => Some(Self::NotEnoughRoom),
            _ => None,
        }
    }

    /// The detail of a step result: Canary answers a blocked step `NOTPOSSIBLE`.
    pub const fn of_step(disposition: StepDisposition) -> Option<Self> {
        match disposition {
            StepDisposition::Blocked => Some(Self::NotPossible),
            StepDisposition::Moved | StepDisposition::Rejected | StepDisposition::TooEarly => None,
        }
    }

    /// Canary `canUse`: a target on another floor is `FIRSTGOUPSTAIRS` when it is above the
    /// actor, else `FIRSTGODOWNSTAIRS`. Floors are native (`0` is the surface, higher is up);
    /// `None` on the same floor.
    pub const fn of_floors(actor_floor: i32, target_floor: i32) -> Option<Self> {
        if actor_floor < target_floor {
            Some(Self::FirstGoUpstairs)
        } else if actor_floor > target_floor {
            Some(Self::FirstGoDownstairs)
        } else {
            None
        }
    }
}

/// Appends field 15 for capability 66, using its generic denial unless the House extension
/// is also selected.
pub fn append_refusal_detail(
    output: &mut Vec<u8>,
    selected_capabilities: &[u32],
    detail: Option<RefusalDetail>,
) {
    if let Some(detail) = detail
        && selected_capabilities.contains(&CAPABILITY_REFUSAL_DETAIL_V1)
    {
        let detail = if detail.requires_command_refusal_detail()
            || (detail == RefusalDetail::HouseItemMoveDenied
                && !selected_capabilities.contains(&CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1))
        {
            RefusalDetail::NotPossible
        } else {
            detail
        };
        push_varint_field(output, REFUSAL_DETAIL_FIELD, detail as u64);
    }
}

pub fn command_refusal_detail_selected(selected_capabilities: &[u32]) -> bool {
    selected_capabilities.contains(&CAPABILITY_REFUSAL_DETAIL_V1)
        && selected_capabilities.contains(&CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)
}

/// Adds field 15 to a known refusal whose result contract uses capability 744.
/// The command owner supplies the legacy payload and validates its disposition.
pub fn append_command_refusal_detail(
    output: &mut Vec<u8>,
    selected_capabilities: &[u32],
    detail: RefusalDetail,
) {
    if command_refusal_detail_selected(selected_capabilities)
        && detail != RefusalDetail::HouseItemMoveDenied
    {
        push_varint_field(output, REFUSAL_DETAIL_FIELD, detail as u64);
    }
}

/// Extends a Use refusal while preserving the disposition's legacy detail for older peers.
pub fn append_use_refusal_detail(
    output: &mut Vec<u8>,
    selected_capabilities: &[u32],
    disposition: UseDisposition,
    detail: Option<RefusalDetail>,
) {
    if !use_can_carry_refusal_detail(disposition) {
        return;
    }
    let legacy = || RefusalDetail::of_use(disposition);
    match detail {
        Some(detail) if detail.requires_command_refusal_detail() => {
            if command_refusal_detail_selected(selected_capabilities) {
                append_command_refusal_detail(output, selected_capabilities, detail);
            } else {
                append_refusal_detail(output, selected_capabilities, legacy());
            }
        }
        _ => append_refusal_detail(output, selected_capabilities, detail.or_else(legacy)),
    }
}

pub const fn use_can_carry_refusal_detail(disposition: UseDisposition) -> bool {
    !matches!(
        disposition,
        UseDisposition::Committed
            | UseDisposition::BedChooseSkill
            | UseDisposition::BedWoken
            | UseDisposition::OfflineTraining
            | UseDisposition::MultiOfflineTraining
    )
}

/// Splits a varint-only result into the bytes before field 15 and its detail. Field 15 must be
/// the last field and appear once; a zero or unknown detail, a non-varint field and a malformed
/// varint fail closed. The caller decodes the remaining bytes with the result's own decoder.
pub fn split_refusal_detail(payload: &[u8]) -> WireResult<(&[u8], Option<RefusalDetail>)> {
    split_detail(payload, |detail| {
        detail != RefusalDetail::HouseItemMoveDenied && !detail.requires_command_refusal_detail()
    })
}

/// Splits a command 9 result when capabilities 66 and 740 are selected.
pub fn split_item_move_refusal_detail(
    payload: &[u8],
) -> WireResult<(&[u8], Option<RefusalDetail>)> {
    split_detail(payload, |detail| !detail.requires_command_refusal_detail())
}

/// Splits a varint-only result when 66 and 744 are selected. The command's decoder
/// validates the remaining payload and checks that a detail accompanies a refusal.
pub fn split_command_refusal_detail(payload: &[u8]) -> WireResult<(&[u8], Option<RefusalDetail>)> {
    split_detail(payload, |detail| {
        detail != RefusalDetail::HouseItemMoveDenied
    })
}

/// Checks a refused gated command result against the negotiated detail carriers. A varint-only
/// payload may end in field 15 only with a known detail its selection allows: a command refusal
/// detail needs capabilities 66 and 744, a legacy detail 66 (and 740 for the House item move
/// denial). A payload with another wire type is left to the command's own decoder.
pub fn check_negotiated_refusal_detail(
    payload: &[u8],
    selected_capabilities: &[u32],
) -> WireResult<()> {
    check_refusal_detail(payload, |detail| {
        if detail.requires_command_refusal_detail() {
            command_refusal_detail_selected(selected_capabilities)
        } else {
            selected_capabilities.contains(&CAPABILITY_REFUSAL_DETAIL_V1)
                && (detail != RefusalDetail::HouseItemMoveDenied
                    || selected_capabilities.contains(&CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1))
        }
    })
}

/// Checks a command-only result, whose detail field is negotiated by capability 744.
pub fn check_negotiated_command_refusal_detail(
    payload: &[u8],
    selected_capabilities: &[u32],
) -> WireResult<()> {
    check_refusal_detail(payload, |detail| {
        detail != RefusalDetail::HouseItemMoveDenied
            && command_refusal_detail_selected(selected_capabilities)
    })
}

fn check_refusal_detail(
    payload: &[u8],
    detail_allowed: impl FnOnce(RefusalDetail) -> bool,
) -> WireResult<()> {
    let mut cursor = 0;
    while cursor < payload.len() {
        let start = cursor;
        let Ok(key) = read_varint(payload, &mut cursor) else {
            return Ok(());
        };
        if key >> 3 == REFUSAL_DETAIL_FIELD {
            if key & 0x07 != 0 {
                return Err(CyclopediaWireError::Malformed);
            }
            let value = read_varint(payload, &mut cursor)?;
            let allowed = cursor == payload.len()
                && cursor - start == MAX_REFUSAL_DETAIL_BYTES
                && RefusalDetail::from_wire(value).is_some_and(detail_allowed);
            return if allowed {
                Ok(())
            } else {
                Err(CyclopediaWireError::Malformed)
            };
        }
        if key & 0x07 != 0 || read_varint(payload, &mut cursor).is_err() {
            return Ok(());
        }
    }
    Ok(())
}

fn split_detail(
    payload: &[u8],
    allowed: impl Fn(RefusalDetail) -> bool,
) -> WireResult<(&[u8], Option<RefusalDetail>)> {
    let mut cursor = 0;
    while cursor < payload.len() {
        let start = cursor;
        let key = read_varint(payload, &mut cursor)?;
        if key & 0x07 != 0 {
            return Err(CyclopediaWireError::Malformed);
        }
        let value = read_varint(payload, &mut cursor)?;
        if key >> 3 == REFUSAL_DETAIL_FIELD {
            if cursor != payload.len() || cursor - start != MAX_REFUSAL_DETAIL_BYTES {
                return Err(CyclopediaWireError::Malformed);
            }
            let detail = RefusalDetail::from_wire(value)
                .filter(|detail| allowed(*detail))
                .ok_or(CyclopediaWireError::Malformed)?;
            return Ok((&payload[..start], Some(detail)));
        }
    }
    Ok((payload, None))
}

#[cfg(test)]
#[path = "refusal_detail_tests.rs"]
mod tests;
