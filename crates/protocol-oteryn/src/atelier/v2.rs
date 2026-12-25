//! Gem Atelier v2 (Winter Update 2026): gems without a domain, the ordered Gem Vessel
//! slots and Replace Vessel. Lock and paid requests keep the v1 bytes; Switch Domain is gone.
use super::{
    GradeQuote, GradeView, SetLockRequest, decode_grade, decode_quote_fields, encode_quote_fields,
    read_bool, read_id,
};
use crate::charm_wire::{
    CyclopediaWireError as Error, push_message_field, push_varint_field, read_bytes, read_varint,
    set_once,
};

use crate::refusal_detail::{
    MAX_REFUSAL_DETAIL_BYTES, REFUSAL_DETAIL_FIELD, RefusalDetail, split_command_refusal_detail,
};

const REFUSAL_TAG: u64 = REFUSAL_DETAIL_FIELD << 3;
pub const CAPABILITY_GEM_ATELIER_V2: u32 = 483;
pub const CAPABILITY_GEM_RESHAPE_CHOICE: u32 = 733;
pub const COMMAND_TYPE_RESOLVE_RESHAPE: u32 = 6475;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReshapeOffer {
    pub id: [u8; 16],
    pub gem: [u8; 16],
    pub position: u8,
    pub current: u16,
    pub draw: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolveReshape {
    pub offer: [u8; 16],
    pub take: bool,
}

pub fn encode_resolve(value: ResolveReshape) -> Vec<u8> {
    let mut bytes = value.offer.to_vec();
    bytes.push(u8::from(value.take));
    bytes
}

pub fn decode_resolve(bytes: &[u8]) -> Result<ResolveReshape, Error> {
    let (choice, offer) = bytes.split_last().ok_or(Error::Malformed)?;
    Ok(ResolveReshape {
        offer: offer.try_into().map_err(|_| Error::Malformed)?,
        take: match choice {
            0 => false,
            1 => true,
            _ => return Err(Error::Malformed),
        },
    })
}

impl ReshapeOffer {
    fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let &[ref id @ .., a, b, c, d, position] = bytes else {
            return Err(Error::Malformed);
        };
        if id.len() != 32 || !(1..=3).contains(&position) {
            return Err(Error::Malformed);
        }
        let (id, gem) = id.split_at(16);
        let offer = Self {
            id: id.try_into().map_err(|_| Error::Malformed)?,
            gem: gem.try_into().map_err(|_| Error::Malformed)?,
            position,
            current: u16::from_be_bytes([a, b]),
            draw: u16::from_be_bytes([c, d]),
        };
        if offer.current == offer.draw {
            return Err(Error::Malformed);
        }
        Ok(offer)
    }
}

pub const COMMAND_TYPE_ATELIER_V2_QUERY: u32 = 6210;
pub const COMMAND_TYPE_ATELIER_V2_SET_LOCK: u32 = 6211;
pub const COMMAND_TYPE_ATELIER_V2_MUTATE: u32 = 6212;
pub const COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL: u32 = 6213;
/// Mod Reshaping (WU26-10): paid through fee cause 483 with its fragment BURNs.
pub const COMMAND_TYPE_ATELIER_V2_RESHAPE: u32 = 6214;
pub const MAX_REQUEST_BYTES: usize = super::MAX_REQUEST_BYTES;
pub const MAX_REPLY_BYTES: usize = 16_384;
/// Maximum wire slot count, including historical twelve-slot boards.
pub const GEM_VESSEL_SLOTS: usize = 12;
const EIGHT_VESSEL_SLOTS: usize = 8;

/// Paid Atelier intent. Action tags are the v1 tags; tag 2 (Switch Domain) is malformed and tag
/// 4 is reserved for Mod Reshaping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    Reveal { quality: u8 },
    Dismantle { gem: [u8; 16] },
    GradeUp { kind: u8, mod_id: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutateRequest {
    pub occurrence: [u8; 16],
    pub expected_revision: u64,
    pub mutation: Mutation,
}

/// Replace Vessel: puts `gem` into `slot` in one Wheel write, moving it out of any other slot
/// and returning the slot's occupant to the gem list; `None` empties the slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceVesselRequest {
    pub occurrence: [u8; 16],
    pub expected_wheel_revision: u64,
    pub slot: u8,
    pub gem: Option<[u8; 16]>,
}

/// Mod Reshaping: redraws the modifier at `position` (1-3) of `gem` from that position's pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReshapeRequest {
    pub occurrence: [u8; 16],
    pub expected_revision: u64,
    pub gem: [u8; 16],
    pub position: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GemView {
    pub id: [u8; 16],
    pub quality: u8,
    pub locked: bool,
    /// The Gem Vessel slot (0..=11) holding this gem.
    pub slot: Option<u8>,
    pub modifiers: Vec<u16>,
}

/// One Gem Vessel slot, in slot order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VesselSlotView {
    pub quality: u8,
    pub open: bool,
    pub gem: Option<[u8; 16]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualityQuote {
    pub quality: u8,
    pub reveal_gold: u64,
    pub fragment_kind: u8,
    pub fragment_min: u32,
    pub fragment_max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtelierReply {
    pub refused: bool,
    pub revision: u64,
    pub wheel_revision: u64,
    /// The Character stands where the Atelier's location-bound actions are permitted.
    pub in_temple: bool,
    pub premium: bool,
    pub gems: Vec<GemView>,
    pub grades: Vec<GradeView>,
    pub quality_quotes: Vec<QualityQuote>,
    pub grade_quotes: Vec<GradeQuote>,
    /// Empty, or all eight or twelve slots in slot order.
    pub vessels: Vec<VesselSlotView>,
    /// The Wheel slots (1..=36) of the vocation's Gem Vessel nodes, in slot order.
    pub vessel_nodes: Vec<u8>,
    /// Flat damage and healing each fully allocated Gem Vessel node grants.
    pub vessel_node_bonus: u32,
    /// The socketed gems' summed resistance against at least one element exceeds the 30%
    /// cap; the excess has no effect.
    pub resistance_capped: bool,
}

pub fn encode_query() -> Vec<u8> {
    Vec::new()
}

pub fn decode_query(bytes: &[u8]) -> Result<(), Error> {
    super::decode_query(bytes)
}

pub fn encode_set_lock(value: &SetLockRequest) -> Result<Vec<u8>, Error> {
    super::encode_set_lock(value)
}

pub fn decode_set_lock(bytes: &[u8]) -> Result<SetLockRequest, Error> {
    super::decode_set_lock(bytes)
}

fn v1_mutation(mutation: &Mutation) -> super::Mutation {
    match *mutation {
        Mutation::Reveal { quality } => super::Mutation::Reveal { quality },
        Mutation::Dismantle { gem } => super::Mutation::Dismantle { gem },
        Mutation::GradeUp { kind, mod_id } => super::Mutation::GradeUp { kind, mod_id },
    }
}

pub fn encode_mutate(value: &MutateRequest) -> Result<Vec<u8>, Error> {
    super::encode_mutate(&super::MutateRequest {
        occurrence: value.occurrence,
        expected_revision: value.expected_revision,
        mutation: v1_mutation(&value.mutation),
    })
}

pub fn decode_mutate(bytes: &[u8]) -> Result<MutateRequest, Error> {
    let request = super::decode_mutate(bytes)?;
    let mutation = match request.mutation {
        super::Mutation::Reveal { quality } => Mutation::Reveal { quality },
        super::Mutation::Dismantle { gem } => Mutation::Dismantle { gem },
        super::Mutation::GradeUp { kind, mod_id } => Mutation::GradeUp { kind, mod_id },
        super::Mutation::SwitchDomain { .. } => return Err(Error::Malformed),
    };
    Ok(MutateRequest {
        occurrence: request.occurrence,
        expected_revision: request.expected_revision,
        mutation,
    })
}

pub fn encode_replace_vessel(value: &ReplaceVesselRequest) -> Result<Vec<u8>, Error> {
    if usize::from(value.slot) >= GEM_VESSEL_SLOTS {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    push_message_field(&mut out, 1, &value.occurrence);
    push_varint_field(&mut out, 2, value.expected_wheel_revision);
    push_varint_field(&mut out, 3, u64::from(value.slot));
    if let Some(gem) = &value.gem {
        push_message_field(&mut out, 4, gem);
    }
    if out.len() > MAX_REQUEST_BYTES {
        Err(Error::LimitExceeded)
    } else {
        Ok(out)
    }
}

pub fn encode_reshape(value: &ReshapeRequest) -> Result<Vec<u8>, Error> {
    if !(1..=3).contains(&value.position) {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    push_message_field(&mut out, 1, &value.occurrence);
    push_varint_field(&mut out, 2, value.expected_revision);
    push_message_field(&mut out, 3, &value.gem);
    push_varint_field(&mut out, 4, u64::from(value.position));
    if out.len() > MAX_REQUEST_BYTES {
        Err(Error::LimitExceeded)
    } else {
        Ok(out)
    }
}

pub fn decode_reshape(bytes: &[u8]) -> Result<ReshapeRequest, Error> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut occurrence, mut revision, mut gem, mut position) = (None, None, None, None);
    let mut at = 0;
    while at < bytes.len() {
        match read_varint(bytes, &mut at)? {
            10 => read_id(bytes, &mut at, &mut occurrence)?,
            16 => set_once(&mut revision, read_varint(bytes, &mut at)?)?,
            26 => read_id(bytes, &mut at, &mut gem)?,
            32 => set_once(
                &mut position,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            _ => return Err(Error::Malformed),
        }
    }
    let value = ReshapeRequest {
        occurrence: occurrence.ok_or(Error::Malformed)?,
        expected_revision: revision.ok_or(Error::Malformed)?,
        gem: gem.ok_or(Error::Malformed)?,
        position: position.ok_or(Error::Malformed)?,
    };
    encode_reshape(&value)?;
    Ok(value)
}

pub fn decode_replace_vessel(bytes: &[u8]) -> Result<ReplaceVesselRequest, Error> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut occurrence, mut revision, mut slot, mut gem) = (None, None, None, None);
    let mut at = 0;
    while at < bytes.len() {
        match read_varint(bytes, &mut at)? {
            10 => read_id(bytes, &mut at, &mut occurrence)?,
            16 => set_once(&mut revision, read_varint(bytes, &mut at)?)?,
            24 => set_once(
                &mut slot,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            34 => read_id(bytes, &mut at, &mut gem)?,
            _ => return Err(Error::Malformed),
        }
    }
    let value = ReplaceVesselRequest {
        occurrence: occurrence.ok_or(Error::Malformed)?,
        expected_wheel_revision: revision.ok_or(Error::Malformed)?,
        slot: slot.ok_or(Error::Malformed)?,
        gem,
    };
    encode_replace_vessel(&value)?;
    Ok(value)
}

pub fn encode_reply(value: &AtelierReply) -> Result<Vec<u8>, Error> {
    let slot_limit = match value.vessels.len() {
        0 | GEM_VESSEL_SLOTS => GEM_VESSEL_SLOTS,
        EIGHT_VESSEL_SLOTS => EIGHT_VESSEL_SLOTS,
        _ => return Err(Error::LimitExceeded),
    };
    if value.gems.len() > super::MAX_GEMS
        || value.grades.len() > super::MAX_GRADE_ENTRIES
        || value.quality_quotes.len() > 3
        || value.grade_quotes.len() > 6
        || value.vessel_nodes.len() > slot_limit
    {
        return Err(Error::LimitExceeded);
    }
    let mut out = Vec::new();
    push_varint_field(&mut out, 1, u64::from(value.refused));
    push_varint_field(&mut out, 2, value.revision);
    for gem in &value.gems {
        if gem.quality > 2
            || gem.slot.is_some_and(|slot| usize::from(slot) >= slot_limit)
            || (!gem.modifiers.is_empty() && gem.modifiers.len() != usize::from(gem.quality) + 1)
        {
            return Err(Error::Malformed);
        }
        let mut row = Vec::new();
        push_message_field(&mut row, 1, &gem.id);
        push_varint_field(&mut row, 2, u64::from(gem.quality));
        push_varint_field(&mut row, 3, u64::from(gem.locked));
        if let Some(slot) = gem.slot {
            push_varint_field(&mut row, 4, u64::from(slot));
        }
        for modifier in &gem.modifiers {
            push_varint_field(&mut row, 5, u64::from(*modifier));
        }
        push_message_field(&mut out, 3, &row);
    }
    for grade in &value.grades {
        if grade.kind > 1 || grade.grade > 3 {
            return Err(Error::Malformed);
        }
        let row = encode_quote_fields([
            u64::from(grade.kind),
            u64::from(grade.mod_id),
            u64::from(grade.grade),
        ]);
        push_message_field(&mut out, 4, &row);
    }
    for quote in &value.quality_quotes {
        if quote.quality > 2
            || quote.fragment_kind > 1
            || quote.fragment_min == 0
            || quote.fragment_min > quote.fragment_max
        {
            return Err(Error::Malformed);
        }
        let row = encode_quote_fields([
            u64::from(quote.quality),
            quote.reveal_gold,
            u64::from(quote.fragment_kind),
            u64::from(quote.fragment_min),
            u64::from(quote.fragment_max),
        ]);
        push_message_field(&mut out, 5, &row);
    }
    for quote in &value.grade_quotes {
        if quote.kind > 1 || !(1..=3).contains(&quote.grade) || quote.fragments == 0 {
            return Err(Error::Malformed);
        }
        let row = encode_quote_fields([
            u64::from(quote.kind),
            u64::from(quote.grade),
            quote.gold,
            u64::from(quote.fragments),
        ]);
        push_message_field(&mut out, 6, &row);
    }
    for vessel in &value.vessels {
        if vessel.quality > 2 {
            return Err(Error::Malformed);
        }
        let mut row = Vec::new();
        push_varint_field(&mut row, 1, u64::from(vessel.quality));
        push_varint_field(&mut row, 2, u64::from(vessel.open));
        if let Some(gem) = &vessel.gem {
            push_message_field(&mut row, 3, gem);
        }
        push_message_field(&mut out, 7, &row);
    }
    push_varint_field(&mut out, 8, value.wheel_revision);
    push_varint_field(&mut out, 9, u64::from(value.in_temple));
    push_varint_field(&mut out, 10, u64::from(value.premium));
    let mut previous = 0;
    for node in &value.vessel_nodes {
        if !(1..=36).contains(node) || *node <= previous {
            return Err(Error::Malformed);
        }
        previous = *node;
        push_varint_field(&mut out, 11, u64::from(*node));
    }
    push_varint_field(&mut out, 12, u64::from(value.vessel_node_bonus));
    push_varint_field(&mut out, 13, u64::from(value.resistance_capped));
    if out.len() > MAX_REPLY_BYTES {
        Err(Error::LimitExceeded)
    } else {
        Ok(out)
    }
}

pub fn encode_choice_reply(
    value: &AtelierReply,
    offer: Option<&ReshapeOffer>,
) -> Result<Vec<u8>, Error> {
    let mut out = encode_reply(value)?;
    if let Some(offer) = offer {
        let mut row = offer.id.to_vec();
        row.extend_from_slice(&offer.gem);
        row.extend_from_slice(&offer.current.to_be_bytes());
        row.extend_from_slice(&offer.draw.to_be_bytes());
        row.push(offer.position);
        ReshapeOffer::decode(&row)?;
        push_message_field(&mut out, 14, &row);
        if out.len() > MAX_REPLY_BYTES {
            return Err(Error::LimitExceeded);
        }
    }
    Ok(out)
}

pub fn decode_reply(bytes: &[u8]) -> Result<AtelierReply, Error> {
    let (reply, offer) = decode_choice_reply(bytes)?;
    if offer.is_some() {
        return Err(Error::Malformed);
    }
    Ok(reply)
}

pub fn decode_choice_reply(bytes: &[u8]) -> Result<(AtelierReply, Option<ReshapeOffer>), Error> {
    decode_reply_for_session(bytes, true)
}

pub fn decode_reply_for_session(
    bytes: &[u8],
    reshape_choice_selected: bool,
) -> Result<(AtelierReply, Option<ReshapeOffer>), Error> {
    let (reply, offer, _) = decode_board_result(bytes, reshape_choice_selected, false)?;
    Ok((reply, offer))
}

/// Decode the board and its negotiated trailing refusal field in the top-level parser.
pub fn decode_board_result(
    bytes: &[u8],
    reshape_choice_selected: bool,
    refusal_detail_selected: bool,
) -> Result<(AtelierReply, Option<ReshapeOffer>, Option<RefusalDetail>), Error> {
    if bytes.len() > MAX_REPLY_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut refused, mut revision, mut wheel_revision) = (None, None, None);
    let (mut in_temple, mut premium, mut bonus) = (None, None, None);
    let (mut resistance_capped, mut offer) = (None, None);
    let mut detail = None;
    let (mut gems, mut grades, mut vessels, mut vessel_nodes) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut quality_quotes, mut grade_quotes) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        match read_varint(bytes, &mut at)? {
            8 => set_once(&mut refused, read_bool(bytes, &mut at)?)?,
            16 => set_once(&mut revision, read_varint(bytes, &mut at)?)?,
            26 if gems.len() < super::MAX_GEMS => {
                gems.push(decode_gem(read_bytes(bytes, &mut at)?)?);
            }
            34 if grades.len() < super::MAX_GRADE_ENTRIES => {
                grades.push(decode_grade(read_bytes(bytes, &mut at)?)?);
            }
            42 if quality_quotes.len() < 3 => {
                let [
                    quality,
                    reveal_gold,
                    fragment_kind,
                    fragment_min,
                    fragment_max,
                ] = decode_quote_fields(read_bytes(bytes, &mut at)?)?;
                quality_quotes.push(QualityQuote {
                    quality: u8::try_from(quality).map_err(|_| Error::Malformed)?,
                    reveal_gold,
                    fragment_kind: u8::try_from(fragment_kind).map_err(|_| Error::Malformed)?,
                    fragment_min: u32::try_from(fragment_min).map_err(|_| Error::Malformed)?,
                    fragment_max: u32::try_from(fragment_max).map_err(|_| Error::Malformed)?,
                });
            }
            50 if grade_quotes.len() < 6 => {
                let [kind, grade, gold, fragments] =
                    decode_quote_fields(read_bytes(bytes, &mut at)?)?;
                grade_quotes.push(GradeQuote {
                    kind: u8::try_from(kind).map_err(|_| Error::Malformed)?,
                    grade: u8::try_from(grade).map_err(|_| Error::Malformed)?,
                    gold,
                    fragments: u32::try_from(fragments).map_err(|_| Error::Malformed)?,
                });
            }
            58 if vessels.len() < GEM_VESSEL_SLOTS => {
                vessels.push(decode_vessel(read_bytes(bytes, &mut at)?)?);
            }
            64 => set_once(&mut wheel_revision, read_varint(bytes, &mut at)?)?,
            72 => set_once(&mut in_temple, read_bool(bytes, &mut at)?)?,
            80 => set_once(&mut premium, read_bool(bytes, &mut at)?)?,
            88 if vessel_nodes.len() < GEM_VESSEL_SLOTS => vessel_nodes
                .push(u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?),
            96 => set_once(
                &mut bonus,
                u32::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            104 => set_once(&mut resistance_capped, read_bool(bytes, &mut at)?)?,
            114 if reshape_choice_selected => set_once(
                &mut offer,
                ReshapeOffer::decode(read_bytes(bytes, &mut at)?)?,
            )?,
            114 => {
                read_bytes(bytes, &mut at)?;
            }
            REFUSAL_TAG if refusal_detail_selected => {
                detail = decode_outer_refusal(&bytes[start..], true)?;
                break;
            }
            _ => return Err(Error::Malformed),
        }
    }
    let value = AtelierReply {
        refused: refused.ok_or(Error::Malformed)?,
        revision: revision.ok_or(Error::Malformed)?,
        wheel_revision: wheel_revision.ok_or(Error::Malformed)?,
        in_temple: in_temple.ok_or(Error::Malformed)?,
        premium: premium.ok_or(Error::Malformed)?,
        gems,
        grades,
        quality_quotes,
        grade_quotes,
        vessels,
        vessel_nodes,
        vessel_node_bonus: bonus.ok_or(Error::Malformed)?,
        resistance_capped: resistance_capped.ok_or(Error::Malformed)?,
    };
    encode_reply(&value)?;
    if detail.is_some() && !value.refused {
        return Err(Error::Malformed);
    }
    Ok((value, offer, detail))
}

/// An outer rejection has the empty legacy body and may carry only field 15.
pub fn decode_outer_refusal(
    bytes: &[u8],
    refusal_detail_selected: bool,
) -> Result<Option<RefusalDetail>, Error> {
    if bytes.is_empty() {
        return Ok(None);
    }
    if !refusal_detail_selected || bytes.len() != MAX_REFUSAL_DETAIL_BYTES {
        return Err(Error::Malformed);
    }
    let (body, detail) = split_command_refusal_detail(bytes)?;
    if !body.is_empty() || detail.is_none() {
        return Err(Error::Malformed);
    }
    Ok(detail)
}

/// The resolution result retains its one-byte inner disposition.
pub fn decode_resolution_result(
    bytes: &[u8],
    refusal_detail_selected: bool,
) -> Result<(bool, Option<RefusalDetail>), Error> {
    match bytes {
        [0] => Ok((false, None)),
        [1, suffix @ ..] => Ok((true, decode_outer_refusal(suffix, refusal_detail_selected)?)),
        _ => Err(Error::Malformed),
    }
}

fn decode_gem(bytes: &[u8]) -> Result<GemView, Error> {
    let (mut id, mut quality, mut locked, mut slot) = (None, None, None, None);
    let mut modifiers = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match read_varint(bytes, &mut at)? {
            10 => read_id(bytes, &mut at, &mut id)?,
            16 => set_once(
                &mut quality,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            24 => set_once(&mut locked, read_bool(bytes, &mut at)?)?,
            32 => set_once(
                &mut slot,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            40 if modifiers.len() < 3 => modifiers
                .push(u16::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?),
            _ => return Err(Error::Malformed),
        }
    }
    Ok(GemView {
        id: id.ok_or(Error::Malformed)?,
        quality: quality.ok_or(Error::Malformed)?,
        locked: locked.ok_or(Error::Malformed)?,
        slot,
        modifiers,
    })
}

fn decode_vessel(bytes: &[u8]) -> Result<VesselSlotView, Error> {
    let (mut quality, mut open, mut gem) = (None, None, None);
    let mut at = 0;
    while at < bytes.len() {
        match read_varint(bytes, &mut at)? {
            8 => set_once(
                &mut quality,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            16 => set_once(&mut open, read_bool(bytes, &mut at)?)?,
            26 => read_id(bytes, &mut at, &mut gem)?,
            _ => return Err(Error::Malformed),
        }
    }
    Ok(VesselSlotView {
        quality: quality.ok_or(Error::Malformed)?,
        open: open.ok_or(Error::Malformed)?,
        gem,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply() -> AtelierReply {
        let mut vessels: Vec<VesselSlotView> = (0..GEM_VESSEL_SLOTS)
            .map(|slot| VesselSlotView {
                quality: (slot % 3) as u8,
                open: slot < 4,
                gem: None,
            })
            .collect();
        vessels[1].gem = Some([5; 16]);
        AtelierReply {
            refused: false,
            revision: 7,
            wheel_revision: 3,
            in_temple: true,
            premium: true,
            gems: vec![
                GemView {
                    id: [5; 16],
                    quality: 1,
                    locked: true,
                    slot: Some(1),
                    modifiers: vec![12, 40],
                },
                GemView {
                    id: [6; 16],
                    quality: 0,
                    locked: false,
                    slot: None,
                    modifiers: vec![3],
                },
            ],
            grades: vec![GradeView {
                kind: 0,
                mod_id: 12,
                grade: 2,
            }],
            quality_quotes: vec![QualityQuote {
                quality: 2,
                reveal_gold: 6_000_000,
                fragment_kind: 1,
                fragment_min: 1,
                fragment_max: 3,
            }],
            grade_quotes: vec![GradeQuote {
                kind: 1,
                grade: 3,
                gold: 75_000_000,
                fragments: 30,
            }],
            vessels,
            vessel_nodes: vec![3, 5, 7, 10, 15, 18, 19, 22, 27, 30, 32, 34],
            vessel_node_bonus: 1,
            resistance_capped: true,
        }
    }

    #[test]
    fn reshape_choice_preserves_legacy_reply_golden() -> Result<(), Error> {
        let legacy = [8, 0, 16, 7, 64, 3, 72, 1, 80, 1, 96, 1, 104, 1];
        let reply = decode_reply(&legacy)?;
        let offer = ReshapeOffer {
            id: [4; 16],
            gem: [5; 16],
            position: 1,
            current: 12,
            draw: 40,
        };
        assert_eq!(encode_choice_reply(&reply, None)?, legacy);
        let bytes = encode_choice_reply(&reply, Some(&offer))?;
        assert_eq!(decode_choice_reply(&bytes)?, (reply, Some(offer)));
        assert!(decode_reply(&bytes).is_err());
        Ok(())
    }

    #[test]
    fn atelier_v2_reply_round_trips_vessel_slots_and_flags() -> Result<(), Error> {
        let value = reply();
        assert_eq!(decode_reply(&encode_reply(&value)?)?, value);
        let refusal = AtelierReply {
            refused: true,
            revision: 0,
            wheel_revision: 0,
            in_temple: false,
            premium: false,
            gems: Vec::new(),
            grades: Vec::new(),
            quality_quotes: Vec::new(),
            grade_quotes: Vec::new(),
            vessels: Vec::new(),
            vessel_nodes: Vec::new(),
            vessel_node_bonus: 1,
            resistance_capped: false,
        };
        assert_eq!(decode_reply(&encode_reply(&refusal)?)?, refusal);
        let mut partial = value.clone();
        partial.vessels.pop();
        assert!(encode_reply(&partial).is_err());
        let mut unordered = value;
        unordered.vessel_nodes.swap(0, 1);
        assert!(encode_reply(&unordered).is_err());
        Ok(())
    }

    #[test]
    fn atelier_v2_refusal_detail_requires_a_negotiated_final_field_and_refused_result()
    -> Result<(), Error> {
        let mut refused = reply();
        refused.refused = true;
        let legacy = encode_reply(&refused)?;
        let detail = RefusalDetail::GemLocked;
        let field = [REFUSAL_TAG as u8, detail as u8];
        let detailed = [legacy.as_slice(), &field].concat();
        assert_eq!(
            decode_board_result(&legacy, false, true)?,
            (refused.clone(), None, None)
        );
        assert_eq!(
            decode_board_result(&detailed, false, true)?,
            (refused, None, Some(detail))
        );
        assert_eq!(
            decode_resolution_result(&[1, field[0], field[1]], true)?,
            (true, Some(detail))
        );
        assert_eq!(decode_resolution_result(&[0], true)?, (false, None));
        assert!(decode_board_result(&detailed, false, false).is_err());
        let mut success = reply();
        success.refused = false;
        for bad in [
            [encode_reply(&success)?.as_slice(), &field].concat(),
            [detailed.as_slice(), &field].concat(),
            [legacy.as_slice(), &[field[0], 0]].concat(),
            [legacy.as_slice(), &[field[0]]].concat(),
            [field.as_slice(), legacy.as_slice()].concat(),
        ] {
            assert!(decode_board_result(&bad, false, true).is_err());
        }
        assert!(decode_resolution_result(&[0, field[0], field[1]], true).is_err());
        assert!(decode_resolution_result(&[1, field[0], field[1]], false).is_err());
        Ok(())
    }

    #[test]
    fn atelier_v2_round_trips_eight_ordered_slots_without_truncation() -> Result<(), Error> {
        let mut value = reply();
        value.vessels = [0, 1, 2, 0, 2, 1, 2, 2]
            .into_iter()
            .map(|quality| VesselSlotView {
                quality,
                open: true,
                gem: None,
            })
            .collect();
        value.vessel_nodes = vec![3, 5, 7, 10, 15, 18, 19, 22];
        value.gems[0].quality = 2;
        value.gems[0].slot = Some(7);
        value.gems[0].modifiers.push(41);
        value.vessels[7].gem = Some(value.gems[0].id);

        assert_eq!(decode_reply(&encode_reply(&value)?)?, value);
        value.gems[0].slot = Some(8);
        assert!(encode_reply(&value).is_err());
        Ok(())
    }

    #[test]
    fn atelier_v2_decodes_original_twelve_slot_bytes() -> Result<(), Error> {
        // Literal capability 483 payload with an occupied final slot.
        let bytes: &[u8] = &[
            8, 0, 16, 7, 26, 24, 10, 16, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 16, 2, 24,
            0, 32, 11, 58, 4, 8, 0, 16, 1, 58, 4, 8, 1, 16, 1, 58, 4, 8, 2, 16, 1, 58, 4, 8, 0, 16,
            1, 58, 4, 8, 1, 16, 1, 58, 4, 8, 2, 16, 1, 58, 4, 8, 0, 16, 1, 58, 4, 8, 1, 16, 1, 58,
            4, 8, 2, 16, 1, 58, 4, 8, 0, 16, 1, 58, 4, 8, 1, 16, 1, 58, 22, 8, 2, 16, 1, 26, 16, 5,
            5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 64, 3, 72, 1, 80, 1, 88, 3, 88, 5, 88, 7,
            88, 10, 88, 15, 88, 18, 88, 19, 88, 22, 88, 27, 88, 30, 88, 32, 88, 34, 96, 1, 104, 0,
        ];
        let value = decode_reply(bytes)?;
        assert_eq!(value.vessels.len(), 12);
        assert_eq!(value.vessel_nodes.len(), 12);
        assert_eq!(value.gems[0].slot, Some(11));
        assert_eq!(value.vessels[11].gem, Some([5; 16]));
        assert_eq!(encode_reply(&value)?, bytes);
        Ok(())
    }

    #[test]
    fn atelier_v2_reply_has_no_domain_field() -> Result<(), Error> {
        let bytes = encode_reply(&reply())?;
        let mut at = 0;
        let mut gem_fields = Vec::new();
        while at < bytes.len() {
            let tag = read_varint(&bytes, &mut at)?;
            if tag & 7 == 2 {
                let row = read_bytes(&bytes, &mut at)?;
                if tag >> 3 == 3 {
                    let mut inner = 0;
                    while inner < row.len() {
                        let field = read_varint(row, &mut inner)?;
                        gem_fields.push(field >> 3);
                        if field & 7 == 2 {
                            read_bytes(row, &mut inner)?;
                        } else {
                            read_varint(row, &mut inner)?;
                        }
                    }
                }
            } else {
                read_varint(&bytes, &mut at)?;
            }
        }
        // id, quality, locked, slot, modifiers; the v1 domain (field 3, a value 0..=3) is gone.
        assert_eq!(gem_fields, [1, 2, 3, 4, 5, 5, 1, 2, 3, 5]);
        // A v1 reader cannot mistake a v2 reply for a v1 one.
        assert!(super::super::decode_reply(&bytes).is_err());
        Ok(())
    }

    #[test]
    fn atelier_v2_requests_round_trip_and_switch_domain_is_gone() -> Result<(), Error> {
        for mutation in [
            Mutation::Reveal { quality: 2 },
            Mutation::Dismantle { gem: [2; 16] },
            Mutation::GradeUp {
                kind: 1,
                mod_id: 93,
            },
        ] {
            let request = MutateRequest {
                occurrence: [7; 16],
                expected_revision: 4,
                mutation,
            };
            let bytes = encode_mutate(&request)?;
            assert_eq!(decode_mutate(&bytes)?, request);
            // The same bytes as the v1 request, so one Atelier writer serves both.
            assert!(super::super::decode_mutate(&bytes).is_ok());
        }
        let switch = super::super::encode_mutate(&super::super::MutateRequest {
            occurrence: [7; 16],
            expected_revision: 4,
            mutation: super::super::Mutation::SwitchDomain { gem: [2; 16] },
        })?;
        assert!(
            super::super::decode_mutate(&switch).is_ok(),
            "v1 still decodes"
        );
        assert_eq!(decode_mutate(&switch), Err(Error::Malformed));
        for request in [
            ReplaceVesselRequest {
                occurrence: [1; 16],
                expected_wheel_revision: u64::MAX,
                slot: 11,
                gem: Some([9; 16]),
            },
            ReplaceVesselRequest {
                occurrence: [1; 16],
                expected_wheel_revision: 0,
                slot: 0,
                gem: None,
            },
        ] {
            let bytes = encode_replace_vessel(&request)?;
            assert_eq!(decode_replace_vessel(&bytes)?, request);
            let mut repeated = bytes.clone();
            repeated.extend_from_slice(&[24, 1]);
            assert!(decode_replace_vessel(&repeated).is_err());
        }
        let mut beyond = vec![10, 16];
        beyond.extend([1; 16]);
        beyond.extend([16, 0, 24, 12]);
        assert!(
            decode_replace_vessel(&beyond).is_err(),
            "slot 12 does not exist"
        );
        assert!(decode_query(&[]).is_ok());
        Ok(())
    }

    #[test]
    fn atelier_v2_reshape_request_round_trips_positions_one_to_three() -> Result<(), Error> {
        for position in 1..=3 {
            let request = ReshapeRequest {
                occurrence: [1; 16],
                expected_revision: 9,
                gem: [4; 16],
                position,
            };
            let bytes = encode_reshape(&request)?;
            assert_eq!(decode_reshape(&bytes)?, request);
            let mut repeated = bytes.clone();
            repeated.extend_from_slice(&[32, 1]);
            assert!(decode_reshape(&repeated).is_err());
        }
        for position in [0, 4] {
            let request = ReshapeRequest {
                occurrence: [1; 16],
                expected_revision: 9,
                gem: [4; 16],
                position,
            };
            assert_eq!(encode_reshape(&request), Err(Error::Malformed));
        }
        let mut missing_gem = vec![10, 16];
        missing_gem.extend([1; 16]);
        missing_gem.extend([16, 9, 32, 1]);
        assert_eq!(decode_reshape(&missing_gem), Err(Error::Malformed));
        Ok(())
    }
}
