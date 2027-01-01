//! Spell cast wire and own-actor vitals typed payloads
//! (`OTERYN_PLAYER_SPELL_CAST_WIRE_AND_VITALS_CONTRACT_CANDIDATE_V1` §3: SPELL-D1, SPELL-D2,
//! SPELL-D6, #162 owner acceptance 5867161696; SPELL-D7, owner decision D89 5875958040; SPELL-D8
//! H-3, #162 comment 5884682203; schema in `docs/contracts/protocol-oteryn/v1/actor_spell_v1.proto`).
//! Command type 3 `WORLD_ACTOR_SPELL_CAST_INTENT` and state domain 3 `ACTOR_VITALS` with delta
//! type 1 and snapshot type 1.
//!
//! Decoding is strict: zero or unknown enum values, unknown or repeated fields, over-bound payloads,
//! a spell index of zero, a floor outside Global z 0..=15, a `target_position` present without the
//! `POSITION` intent (or absent with it), a bool other than 0 or 1, a vital above its SPELL-D8 bound
//! and a Harmony above 5 all fail closed. A standard proto3 encoder omits a scalar field holding its
//! default value, so decoding accepts that omission and defaults the field; semantic presence is
//! validated after decoding, not inferred from wire-default omission (FND-02 §7). Encoding is
//! strict too: a vital above its bound is refused as a server fault before any byte is emitted, so
//! this side never produces a payload a conforming decoder would reject.

// The client-side codecs (intent encode, result and vitals decode) are exercised by the round-trip
// tests; the server composes only its own direction (§9 step 2).
#![cfg_attr(not(test), allow(dead_code))]

use std::num::NonZeroU32;

pub const COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT: u32 = 3;
pub const STATE_DOMAIN_ACTOR_VITALS: u32 = 3;
pub const DELTA_TYPE_ACTOR_VITALS_V1: u32 = 1;
pub const SNAPSHOT_TYPE_ACTOR_VITALS_V1: u32 = 1;
/// WU26-14 `SPELL_AIM_MODE_V1`: with it selected, the cast intent may carry field 5 `aim_mode`.
/// Without it, field 5 fails closed as any unknown field does.
pub const CAPABILITY_SPELL_AIM_MODE_V1: u32 = 480;
/// Enables target intent SELF_ORIGIN without client coordinates.
pub const CAPABILITY_SPELL_SELF_ORIGIN_V1: u32 = 724;
/// Adds the death occurrence id to the lethal ActorVitals delta.
pub const CAPABILITY_DEATH_OCCURRENCE_V1: u32 = 742;

pub const CAPABILITY_ACTOR_LIVE_STATE_V1: u32 = 605;
pub const COMMAND_TYPE_MANA_SHIELD_REMAINING: u32 = 6372;

pub fn decode_mana_shield_remaining(payload: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(payload.try_into().ok()?))
}

/// Command 6372 can opt in to an atomic remaining/maximum sample.
pub const MANA_SHIELD_WITH_MAXIMUM: &[u8] = &[1];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManaShieldStatus {
    pub remaining: u32,
    /// Absent only on the legacy four-byte response.
    pub maximum: Option<u32>,
}

pub fn decode_mana_shield_status(payload: &[u8]) -> Option<ManaShieldStatus> {
    let (amount, tail) = payload.split_at_checked(4)?;
    let remaining = decode_mana_shield_remaining(amount)?;
    let maximum = if tail.is_empty() {
        None
    } else {
        let maximum = decode_mana_shield_remaining(tail)?;
        if remaining > maximum || (remaining == 0 && maximum != 0) {
            return None;
        }
        Some(maximum)
    };
    Some(ManaShieldStatus { remaining, maximum })
}

/// SPELL-D7 bound. The canonical worst case is 26 bytes: `spell` (1 tag + 5-byte uint32 varint = 6),
/// `target` (1 + 1 = 2), `target_position` (1 tag + 1 length + x 6 + y 6 + Global floor 2 = 16) and
/// `aim_at_target` (1 + 1 = 2). WU26-14 `aim_mode` (1 + 1 = 2) excludes `aim_at_target`, so with
/// it the worst case stays 26 bytes.
pub const MAX_SPELL_CAST_INTENT_BYTES: usize = 32;
/// A single small enum field (1 tag + 1 value byte = 2), with the same slack as
/// `MAX_STEP_RESULT_BYTES` in `world_spatial.rs`.
pub const MAX_SPELL_CAST_RESULT_BYTES: usize = 4;
/// SPELL-D8 byte cap for `ActorVitalsV1`. With the value bounds below the canonical worst case is
/// 4 x 5 + 3 + 2 + 2 = 27 bytes.
pub const MAX_ACTOR_VITALS_BYTES: usize = 32;
/// Capability 742 adds an 18-byte field (tag, length, and 16-byte occurrence).
pub const MAX_ACTOR_VITALS_DEATH_OCCURRENCE_BYTES: usize = MAX_ACTOR_VITALS_BYTES + 18;
/// SPELL-D8: `health`, `max_health`, `mana` and `max_mana` are at most 2^28 - 1.
pub const MAX_VITAL_POOL: u32 = (1 << 28) - 1;
/// SPELL-D8: `soul` is at most 16383.
pub const MAX_SOUL: u32 = 16_383;
/// SPELL-D8: monk Harmony is 0..5.
pub const MAX_HARMONY: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorSpellError {
    /// Not a valid encoding of the schema, or a value outside its declared domain (zero or unknown
    /// enum, spell index 0, floor outside 0..=15, Harmony above 5, bool other than 0 or 1).
    Malformed,
    /// The payload is over its byte bound, or a vital is above its SPELL-D8 value bound.
    LimitExceeded,
}

/// SPELL-D7: a position in the actor's own Channel, in the pinned frame's native coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellTargetPosition {
    pub x: i32,
    pub y: i32,
    pub floor: i16,
}

/// `SpellTargetIntent` together with `target_position`: the position exists exactly when the
/// intent is `POSITION`, so the invalid combinations cannot be encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellTarget {
    /// `SPELL_TARGET_INTENT_NONE = 1`.
    None,
    /// `SPELL_TARGET_INTENT_ATTACK_TARGET = 2`.
    AttackTarget,
    /// `SPELL_TARGET_INTENT_POSITION = 3` with its `target_position`.
    Position(SpellTargetPosition),
    /// Resolve the spell origin from the authoritative current caster tile.
    SelfOrigin,
}

impl SpellTarget {
    fn wire_value(self) -> u64 {
        match self {
            Self::None => 1,
            Self::AttackTarget => 2,
            Self::Position(_) => 3,
            Self::SelfOrigin => 4,
        }
    }
}

/// `WorldActorSpellCastIntentV1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellCastIntent {
    /// 1-based index into the spell book of the loaded content generation (SPELL-D1).
    pub spell: NonZeroU32,
    pub target: SpellTarget,
    pub aim_at_target: bool,
}

/// WU26-14 `SpellAimMode`: the target option of the action button or hotkey that casts a wave or
/// beam spell (Winter Update 2026 test server).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellAimMode {
    /// `SPELL_AIM_MODE_FACING = 1`, the default: the character's facing. Sent with `NONE`.
    Facing = 1,
    /// `SPELL_AIM_MODE_CURSOR = 2`: towards `target_position`, the tile under the cursor, without
    /// turning the character. Sent with `POSITION`.
    Cursor = 2,
    /// `SPELL_AIM_MODE_TARGET = 3`: towards the held attack target, or the facing without one.
    /// Sent with `NONE`.
    Target = 3,
}

/// `WorldActorSpellCastIntentV1` from a session holding `SPELL_AIM_MODE_V1`. A present `aim_mode`
/// supersedes `aim_at_target`, which must then be false; FACING and TARGET go with the `NONE`
/// intent and CURSOR with `POSITION`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AimedSpellCastIntent {
    pub intent: SpellCastIntent,
    pub aim_mode: Option<SpellAimMode>,
}

impl AimedSpellCastIntent {
    fn check(&self) -> Result<(), ActorSpellError> {
        let consistent = match self.aim_mode {
            None => self.intent.target != SpellTarget::SelfOrigin || !self.intent.aim_at_target,
            Some(mode) => {
                !self.intent.aim_at_target
                    && matches!(
                        (mode, self.intent.target),
                        (
                            SpellAimMode::Facing | SpellAimMode::Target,
                            SpellTarget::None
                        ) | (SpellAimMode::Cursor, SpellTarget::Position(_))
                    )
            }
        };
        if consistent {
            Ok(())
        } else {
            Err(ActorSpellError::Malformed)
        }
    }

    /// The intent the cast owners resolve: TARGET is `aim_at_target` with `NONE` and CURSOR is
    /// `aim_at_target` with `POSITION`, so the old flag reads as TARGET and an intent without
    /// `aim_mode` resolves exactly as before.
    pub fn resolved(&self) -> SpellCastIntent {
        let aim_at_target = match self.aim_mode {
            None => self.intent.aim_at_target,
            Some(SpellAimMode::Facing) => false,
            Some(SpellAimMode::Cursor | SpellAimMode::Target) => true,
        };
        SpellCastIntent {
            aim_at_target,
            ..self.intent
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellCastDisposition {
    Cast = 1,
    CoolingDown = 2,
    LevelTooLow = 3,
    MagicLevelTooLow = 4,
    NotEnoughMana = 5,
    NotEnoughSoul = 6,
    NotAvailable = 7,
    TargetRequired = 8,
    TargetIllegal = 9,
    Rejected = 10,
}

/// SPELL-PRESENT-0 §8: `WorldActorSpellCastResultV1.detail`, which refusal text the client shows.
/// Sent only to a session holding capability 23 `PRESENTATION_V1`, and never with `Cast`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpellCastRefusalDetail {
    NotLearned = 1,
    Vocation = 2,
    Premium = 3,
    NeedsWeapon = 4,
    NeedsShield = 5,
    ProtectionZone = 6,
    GoUpstairs = 7,
    GoDownstairs = 8,
    OutOfRange = 9,
    NotReachable = 10,
    OnlyCreatures = 11,
    NotEnoughRoom = 12,
    Muted = 13,
}

/// `ActorVitalsV1`: the own actor's live vitals (SPELL-D2, SPELL-D8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActorVitals {
    pub health: u32,
    pub max_health: u32,
    pub mana: u32,
    pub max_mana: u32,
    pub soul: u32,
    pub harmony: u32,
    pub serene: bool,
    /// Present on the authoritative lethal delta when capability 742 was selected.
    pub death_occurrence_id: Option<[u8; 16]>,
}

fn push_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

fn push_tag(output: &mut Vec<u8>, field: u64, wire: u64) {
    push_varint(output, (field << 3) | wire);
}

fn push_varint_field(output: &mut Vec<u8>, field: u64, value: u64) {
    push_tag(output, field, 0);
    push_varint(output, value);
}

/// Omits the field at its proto3 default (0), as a standard encoder does.
fn push_nonzero_varint_field(output: &mut Vec<u8>, field: u64, value: u64) {
    if value != 0 {
        push_varint_field(output, field, value);
    }
}

fn push_sint32(output: &mut Vec<u8>, field: u64, value: i32) {
    let zigzag = ((value << 1) ^ (value >> 31)) as u32;
    push_nonzero_varint_field(output, field, u64::from(zigzag));
}

fn read_varint(input: &[u8], cursor: &mut usize) -> Result<u64, ActorSpellError> {
    let mut value = 0_u64;
    for shift in (0..70).step_by(7) {
        let byte = *input.get(*cursor).ok_or(ActorSpellError::Malformed)?;
        *cursor += 1;
        if shift == 63 && byte > 1 {
            return Err(ActorSpellError::Malformed);
        }
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(ActorSpellError::Malformed)
}

fn read_uint32(input: &[u8], cursor: &mut usize) -> Result<u32, ActorSpellError> {
    u32::try_from(read_varint(input, cursor)?).map_err(|_| ActorSpellError::Malformed)
}

fn read_bool(input: &[u8], cursor: &mut usize) -> Result<bool, ActorSpellError> {
    match read_varint(input, cursor)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(ActorSpellError::Malformed),
    }
}

fn read_bytes<'a>(input: &'a [u8], cursor: &mut usize) -> Result<&'a [u8], ActorSpellError> {
    let len =
        usize::try_from(read_varint(input, cursor)?).map_err(|_| ActorSpellError::Malformed)?;
    let end = cursor
        .checked_add(len)
        .filter(|end| *end <= input.len())
        .ok_or(ActorSpellError::Malformed)?;
    let value = &input[*cursor..end];
    *cursor = end;
    Ok(value)
}

/// Stores a singular field once; a repeated field fails closed.
fn set_once<T>(slot: &mut Option<T>, value: T) -> Result<(), ActorSpellError> {
    if slot.is_some() {
        return Err(ActorSpellError::Malformed);
    }
    *slot = Some(value);
    Ok(())
}

/// Reads exactly one singular enum field 1 (the only field of the cast result).
fn read_single_enum(input: &[u8], maximum: usize) -> Result<u64, ActorSpellError> {
    if input.len() > maximum {
        return Err(ActorSpellError::LimitExceeded);
    }
    let mut cursor = 0;
    let mut value = None;
    while cursor < input.len() {
        let key = read_varint(input, &mut cursor)?;
        if key != (1 << 3) {
            return Err(ActorSpellError::Malformed);
        }
        let read = read_varint(input, &mut cursor)?;
        set_once(&mut value, read)?;
    }
    value.ok_or(ActorSpellError::Malformed)
}

fn decode_sint32(value: u64) -> Result<i32, ActorSpellError> {
    let zigzag = u32::try_from(value).map_err(|_| ActorSpellError::Malformed)?;
    Ok(((zigzag >> 1) as i32) ^ -((zigzag & 1) as i32))
}

/// Also the RUNE-USE-0 §4 `position` arm of USE field 4 (`world_object.rs`), in the same frame.
pub(crate) fn encode_position(position: SpellTargetPosition) -> Vec<u8> {
    let mut output = Vec::with_capacity(16);
    push_sint32(&mut output, 1, position.x);
    push_sint32(&mut output, 2, position.y);
    push_sint32(&mut output, 3, i32::from(position.floor));
    output
}

pub(crate) fn decode_position(input: &[u8]) -> Result<SpellTargetPosition, ActorSpellError> {
    let mut cursor = 0;
    let (mut x, mut y, mut floor) = (None, None, None);
    while cursor < input.len() {
        let key = read_varint(input, &mut cursor)?;
        let slot = match key {
            0x08 => &mut x,
            0x10 => &mut y,
            0x18 => &mut floor,
            _ => return Err(ActorSpellError::Malformed),
        };
        let value = decode_sint32(read_varint(input, &mut cursor)?)?;
        set_once(slot, value)?;
    }
    let floor = floor.unwrap_or(0);
    if !(0..=15).contains(&floor) {
        return Err(ActorSpellError::Malformed);
    }
    Ok(SpellTargetPosition {
        x: x.unwrap_or(0),
        y: y.unwrap_or(0),
        floor: floor as i16,
    })
}

/// `ClientCommand.payload` of command type 3. Fields in field-number order; `target_position` is
/// emitted exactly for the `POSITION` intent (an all-zero position as an empty submessage), and
/// `aim_at_target` only when true.
pub fn encode_spell_cast_intent(intent: &SpellCastIntent) -> Vec<u8> {
    let mut output = Vec::with_capacity(MAX_SPELL_CAST_INTENT_BYTES);
    push_varint_field(&mut output, 1, u64::from(intent.spell.get()));
    push_varint_field(&mut output, 2, intent.target.wire_value());
    if let SpellTarget::Position(position) = intent.target {
        let inner = encode_position(position);
        push_tag(&mut output, 3, 2);
        push_varint(&mut output, inner.len() as u64);
        output.extend_from_slice(&inner);
    }
    if intent.aim_at_target {
        push_varint_field(&mut output, 4, 1);
    }
    output
}

pub fn decode_spell_cast_intent(payload: &[u8]) -> Result<SpellCastIntent, ActorSpellError> {
    decode_intent_fields(payload, false, false).map(|aimed| aimed.intent)
}

/// WU26-14: the intent of a session holding `SPELL_AIM_MODE_V1`, with field 5 `aim_mode` emitted
/// after `aim_at_target` and only when present. An inconsistent combination is refused.
pub fn encode_aimed_spell_cast_intent(
    aimed: &AimedSpellCastIntent,
) -> Result<Vec<u8>, ActorSpellError> {
    aimed.check()?;
    let mut output = encode_spell_cast_intent(&aimed.intent);
    if let Some(mode) = aimed.aim_mode {
        push_varint_field(&mut output, 5, mode as u64);
    }
    Ok(output)
}

/// WU26-14: decodes the intent of a session holding `SPELL_AIM_MODE_V1`. An explicit zero
/// `aim_mode` is the proto3 default and reads as absent; an unknown value, `aim_at_target` with
/// a present `aim_mode`, or a mode with the wrong target intent fails closed.
pub fn decode_aimed_spell_cast_intent(
    payload: &[u8],
) -> Result<AimedSpellCastIntent, ActorSpellError> {
    decode_intent_fields(payload, true, false)
}

/// The command type 3 decoder of the session's negotiated profile, resolved for the cast owners
/// ([`AimedSpellCastIntent::resolved`]).
pub fn decode_spell_cast_intent_selected(
    selected: &[u32],
    payload: &[u8],
) -> Result<SpellCastIntent, ActorSpellError> {
    decode_intent_fields(
        payload,
        selected.contains(&CAPABILITY_SPELL_AIM_MODE_V1),
        selected.contains(&CAPABILITY_SPELL_SELF_ORIGIN_V1),
    )
    .map(|aimed| aimed.resolved())
}

fn decode_intent_fields(
    payload: &[u8],
    aim_mode_selected: bool,
    self_origin_selected: bool,
) -> Result<AimedSpellCastIntent, ActorSpellError> {
    if payload.len() > MAX_SPELL_CAST_INTENT_BYTES {
        return Err(ActorSpellError::LimitExceeded);
    }
    let mut cursor = 0;
    let (mut spell, mut target, mut position, mut aim) = (None, None, None, None);
    let mut aim_mode = None;
    while cursor < payload.len() {
        let key = read_varint(payload, &mut cursor)?;
        match key {
            0x08 => {
                let value = read_uint32(payload, &mut cursor)?;
                set_once(&mut spell, value)?;
            }
            0x10 => {
                let value = read_varint(payload, &mut cursor)?;
                set_once(&mut target, value)?;
            }
            0x1a => {
                let value = decode_position(read_bytes(payload, &mut cursor)?)?;
                set_once(&mut position, value)?;
            }
            0x20 => {
                let value = read_bool(payload, &mut cursor)?;
                set_once(&mut aim, value)?;
            }
            0x28 if aim_mode_selected => {
                let value = read_varint(payload, &mut cursor)?;
                set_once(&mut aim_mode, value)?;
            }
            _ => return Err(ActorSpellError::Malformed),
        }
    }
    // SPELL-D1: the index is 1-based, so zero (or an omitted field) names no spell.
    let spell = spell
        .and_then(NonZeroU32::new)
        .ok_or(ActorSpellError::Malformed)?;
    // SPELL-D7: `target_position` exactly with `POSITION`; zero or unknown intents fail closed.
    let target = match (target, position) {
        (Some(1), None) => SpellTarget::None,
        (Some(2), None) => SpellTarget::AttackTarget,
        (Some(3), Some(position)) => SpellTarget::Position(position),
        (Some(4), None) if self_origin_selected && aim.is_none() && aim_mode.is_none() => {
            SpellTarget::SelfOrigin
        }
        _ => return Err(ActorSpellError::Malformed),
    };
    let aim_mode = match aim_mode {
        None | Some(0) => None,
        Some(1) => Some(SpellAimMode::Facing),
        Some(2) => Some(SpellAimMode::Cursor),
        Some(3) => Some(SpellAimMode::Target),
        Some(_) => return Err(ActorSpellError::Malformed),
    };
    let aimed = AimedSpellCastIntent {
        intent: SpellCastIntent {
            spell,
            target,
            aim_at_target: aim.unwrap_or(false),
        },
        aim_mode,
    };
    aimed.check()?;
    Ok(aimed)
}

pub fn encode_spell_cast_result(disposition: SpellCastDisposition) -> Vec<u8> {
    let mut output = Vec::with_capacity(2);
    push_varint_field(&mut output, 1, disposition as u64);
    output
}

pub fn decode_spell_cast_result(payload: &[u8]) -> Result<SpellCastDisposition, ActorSpellError> {
    cast_disposition(read_single_enum(payload, MAX_SPELL_CAST_RESULT_BYTES)?)
}

fn cast_disposition(value: u64) -> Result<SpellCastDisposition, ActorSpellError> {
    match value {
        1 => Ok(SpellCastDisposition::Cast),
        2 => Ok(SpellCastDisposition::CoolingDown),
        3 => Ok(SpellCastDisposition::LevelTooLow),
        4 => Ok(SpellCastDisposition::MagicLevelTooLow),
        5 => Ok(SpellCastDisposition::NotEnoughMana),
        6 => Ok(SpellCastDisposition::NotEnoughSoul),
        7 => Ok(SpellCastDisposition::NotAvailable),
        8 => Ok(SpellCastDisposition::TargetRequired),
        9 => Ok(SpellCastDisposition::TargetIllegal),
        10 => Ok(SpellCastDisposition::Rejected),
        _ => Err(ActorSpellError::Malformed),
    }
}

/// SPELL-PRESENT-0 §8: the result for a session holding `PRESENTATION_V1`, with the optional
/// `detail` (field 2). A detail with `Cast` is a server fault. Both fields are one-byte varints,
/// so the result stays within 4 bytes.
pub fn encode_spell_cast_result_with_detail(
    disposition: SpellCastDisposition,
    detail: Option<SpellCastRefusalDetail>,
) -> Result<Vec<u8>, ActorSpellError> {
    if detail.is_some() && disposition == SpellCastDisposition::Cast {
        return Err(ActorSpellError::Malformed);
    }
    let mut output = encode_spell_cast_result(disposition);
    if let Some(detail) = detail {
        push_varint_field(&mut output, 2, detail as u64);
    }
    Ok(output)
}

fn refusal_detail(value: u64) -> Result<SpellCastRefusalDetail, ActorSpellError> {
    use SpellCastRefusalDetail as D;
    Ok(match value {
        1 => D::NotLearned,
        2 => D::Vocation,
        3 => D::Premium,
        4 => D::NeedsWeapon,
        5 => D::NeedsShield,
        6 => D::ProtectionZone,
        7 => D::GoUpstairs,
        8 => D::GoDownstairs,
        9 => D::OutOfRange,
        10 => D::NotReachable,
        11 => D::OnlyCreatures,
        12 => D::NotEnoughRoom,
        13 => D::Muted,
        _ => return Err(ActorSpellError::Malformed),
    })
}

/// Decodes the result of a session holding `PRESENTATION_V1`: a zero or unknown detail, or a
/// detail with `Cast`, fails closed. [`decode_spell_cast_result`] still refuses field 2.
pub fn decode_spell_cast_result_with_detail(
    payload: &[u8],
) -> Result<(SpellCastDisposition, Option<SpellCastRefusalDetail>), ActorSpellError> {
    if payload.len() > MAX_SPELL_CAST_RESULT_BYTES {
        return Err(ActorSpellError::LimitExceeded);
    }
    let mut cursor = 0;
    let (mut disposition, mut detail) = (None, None);
    while cursor < payload.len() {
        let slot = match read_varint(payload, &mut cursor)? {
            0x08 => &mut disposition,
            0x10 => &mut detail,
            _ => return Err(ActorSpellError::Malformed),
        };
        let value = read_varint(payload, &mut cursor)?;
        set_once(slot, value)?;
    }
    let disposition = cast_disposition(disposition.ok_or(ActorSpellError::Malformed)?)?;
    let detail = detail.map(refusal_detail).transpose()?;
    if detail.is_some() && disposition == SpellCastDisposition::Cast {
        return Err(ActorSpellError::Malformed);
    }
    Ok((disposition, detail))
}

/// The SPELL-D8 value bounds, shared by both directions.
fn check_vitals(vitals: &ActorVitals) -> Result<(), ActorSpellError> {
    if vitals.harmony > MAX_HARMONY {
        return Err(ActorSpellError::Malformed);
    }
    let pools = [
        vitals.health,
        vitals.max_health,
        vitals.mana,
        vitals.max_mana,
    ];
    if pools.iter().any(|value| *value > MAX_VITAL_POOL) || vitals.soul > MAX_SOUL {
        return Err(ActorSpellError::LimitExceeded);
    }
    Ok(())
}

/// Encodes the domain-3 delta or snapshot payload (identical schemas, distinct registered types).
/// A value above its SPELL-D8 bound is a server fault and is refused before any byte is emitted.
/// Fields at their proto3 default are omitted, so a non-monk's `harmony` 0 and `serene` false
/// never appear on the wire.
pub fn encode_actor_vitals(vitals: &ActorVitals) -> Result<Vec<u8>, ActorSpellError> {
    check_vitals(vitals)?;
    let mut output = Vec::with_capacity(27);
    push_nonzero_varint_field(&mut output, 1, u64::from(vitals.health));
    push_nonzero_varint_field(&mut output, 2, u64::from(vitals.max_health));
    push_nonzero_varint_field(&mut output, 3, u64::from(vitals.mana));
    push_nonzero_varint_field(&mut output, 4, u64::from(vitals.max_mana));
    push_nonzero_varint_field(&mut output, 5, u64::from(vitals.soul));
    push_nonzero_varint_field(&mut output, 6, u64::from(vitals.harmony));
    push_nonzero_varint_field(&mut output, 7, u64::from(vitals.serene));
    Ok(output)
}

/// Encodes an ActorVitals delta using the negotiated capability selection.
pub fn encode_actor_vitals_delta(
    vitals: &ActorVitals,
    death_occurrence_selected: bool,
) -> Result<Vec<u8>, ActorSpellError> {
    let mut output = encode_actor_vitals(vitals)?;
    if death_occurrence_selected && let Some(occurrence) = vitals.death_occurrence_id {
        check_death_occurrence(vitals)?;
        output.extend_from_slice(&[0x42, 16]);
        output.extend_from_slice(&occurrence);
    }
    Ok(output)
}

pub fn decode_actor_vitals(payload: &[u8]) -> Result<ActorVitals, ActorSpellError> {
    decode_actor_vitals_delta(payload, false)
}

pub fn decode_actor_vitals_delta(
    payload: &[u8],
    death_occurrence_selected: bool,
) -> Result<ActorVitals, ActorSpellError> {
    let limit = if death_occurrence_selected {
        MAX_ACTOR_VITALS_DEATH_OCCURRENCE_BYTES
    } else {
        MAX_ACTOR_VITALS_BYTES
    };
    if payload.len() > limit {
        return Err(ActorSpellError::LimitExceeded);
    }
    let mut cursor = 0;
    let mut fields: [Option<u32>; 6] = [None; 6];
    let mut serene = None;
    let mut death_occurrence_id = None;
    while cursor < payload.len() {
        let key = read_varint(payload, &mut cursor)?;
        match key {
            0x08 | 0x10 | 0x18 | 0x20 | 0x28 | 0x30 => {
                // Field numbers 1..=6 index 0..=5.
                let index =
                    usize::try_from((key >> 3) - 1).map_err(|_| ActorSpellError::Malformed)?;
                let value = read_uint32(payload, &mut cursor)?;
                let slot = fields.get_mut(index).ok_or(ActorSpellError::Malformed)?;
                set_once(slot, value)?;
            }
            0x38 => {
                let value = read_bool(payload, &mut cursor)?;
                set_once(&mut serene, value)?;
            }
            0x42 if death_occurrence_selected => {
                let occurrence = read_bytes(payload, &mut cursor)?
                    .try_into()
                    .map_err(|_| ActorSpellError::Malformed)?;
                set_once(&mut death_occurrence_id, occurrence)?;
            }
            _ => return Err(ActorSpellError::Malformed),
        }
    }
    let [health, max_health, mana, max_mana, soul, harmony] = fields.map(|v| v.unwrap_or(0));
    let vitals = ActorVitals {
        health,
        max_health,
        mana,
        max_mana,
        soul,
        harmony,
        serene: serene.unwrap_or(false),
        death_occurrence_id,
    };
    check_vitals(&vitals)?;
    check_death_occurrence(&vitals)?;
    Ok(vitals)
}

fn check_death_occurrence(vitals: &ActorVitals) -> Result<(), ActorSpellError> {
    if vitals.death_occurrence_id.is_some() && (vitals.health != 0 || vitals.max_health == 0) {
        return Err(ActorSpellError::Malformed);
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    #[test]
    fn mana_shield_distinguishes_legacy_capacity_and_expiry() {
        assert_eq!(
            decode_mana_shield_status(&[60, 0, 0, 0]),
            Some(ManaShieldStatus {
                remaining: 60,
                maximum: None
            })
        );
        assert_eq!(
            decode_mana_shield_status(&[60, 0, 0, 0, 80, 0, 0, 0]),
            Some(ManaShieldStatus {
                remaining: 60,
                maximum: Some(80)
            })
        );
        assert_eq!(
            decode_mana_shield_status(&[0; 8]),
            Some(ManaShieldStatus {
                remaining: 0,
                maximum: Some(0)
            })
        );
        for invalid in [
            &[][..],
            &[1; 5],
            &[0; 9],
            &[2, 0, 0, 0, 1, 0, 0, 0],
            &[0, 0, 0, 0, 1, 0, 0, 0],
        ] {
            assert_eq!(decode_mana_shield_status(invalid), None);
        }
    }

    #[test]
    fn self_origin_requires_selection_and_excludes_position_and_aim_fields() {
        let wire = [8, 1, 16, 4];
        let selection = [
            CAPABILITY_SPELL_AIM_MODE_V1,
            CAPABILITY_SPELL_SELF_ORIGIN_V1,
        ];
        let intent = SpellCastIntent {
            spell: NonZeroU32::MIN,
            target: SpellTarget::SelfOrigin,
            aim_at_target: false,
        };
        assert_eq!(encode_spell_cast_intent(&intent), wire);
        assert_eq!(
            decode_spell_cast_intent_selected(&selection, &wire),
            Ok(intent)
        );
        assert_eq!(
            decode_spell_cast_intent_selected(&selection[..1], &wire),
            Err(ActorSpellError::Malformed),
        );
        assert_eq!(
            decode_spell_cast_intent(&wire),
            Err(ActorSpellError::Malformed)
        );
        for suffix in [[26, 0], [32, 0], [32, 1], [40, 0], [40, 1]] {
            let extended = [wire.as_slice(), suffix.as_slice()].concat();
            assert_eq!(
                decode_spell_cast_intent_selected(&selection, &extended),
                Err(ActorSpellError::Malformed),
            );
        }
        let position = SpellCastIntent {
            target: SpellTarget::Position(SpellTargetPosition {
                x: 2,
                y: 3,
                floor: 7,
            }),
            ..intent
        };
        let wire = encode_spell_cast_intent(&position);
        assert_eq!(
            decode_spell_cast_intent_selected(&selection, &wire),
            Ok(position)
        );
        assert_eq!(decode_spell_cast_intent_selected(&[], &wire), Ok(position));
    }

    use super::*;
    use serde_json::Value;

    const PROTOCOL_REGISTRY: &str = crate::PROTOCOL_OTERYN_V1_REGISTRY_JSON;
    const RESOURCE_REGISTRY: &str = crate::RESOURCE_LIMITS_REGISTRY_JSON;
    const SCHEMA: &str =
        include_str!("../../../docs/contracts/protocol-oteryn/v1/actor_spell_v1.proto");

    fn spell(index: u32) -> NonZeroU32 {
        NonZeroU32::new(index).expect("non-zero spell index")
    }

    fn intent(index: u32, target: SpellTarget, aim_at_target: bool) -> SpellCastIntent {
        SpellCastIntent {
            spell: spell(index),
            target,
            aim_at_target,
        }
    }

    fn position(x: i32, y: i32, floor: i16) -> SpellTarget {
        SpellTarget::Position(SpellTargetPosition { x, y, floor })
    }

    /// Hand-computed canonical proto3 bytes (not produced by the encoder under test).
    fn intent_fixtures() -> Vec<(SpellCastIntent, Vec<u8>)> {
        vec![
            // spell 1, NONE: 08 01 | 10 01.
            (
                intent(1, SpellTarget::None, false),
                vec![0x08, 0x01, 0x10, 0x01],
            ),
            // spell 300 = varint AC 02, ATTACK_TARGET, aim_at_target: 20 01.
            (
                intent(300, SpellTarget::AttackTarget, true),
                vec![0x08, 0xac, 0x02, 0x10, 0x02, 0x20, 0x01],
            ),
            // spell 5, POSITION (x 100 -> zigzag 200 = C8 01, y -1 -> zigzag 1, floor 7 -> zigzag
            // 14 = 0E): 1a 07 | 08 C8 01 10 01 18 0E.
            (
                intent(5, position(100, -1, 7), false),
                vec![
                    0x08, 0x05, 0x10, 0x03, 0x1a, 0x07, 0x08, 0xc8, 0x01, 0x10, 0x01, 0x18, 0x0e,
                ],
            ),
            // POSITION at the origin: the present, empty submessage 1a 00.
            (
                intent(1, position(0, 0, 0), false),
                vec![0x08, 0x01, 0x10, 0x03, 0x1a, 0x00],
            ),
            // Largest valid position: spell u32::MAX = FF FF FF FF 0F; x i32::MIN -> zigzag
            // 0xFFFFFFFF = FF FF FF FF 0F; y i32::MAX -> zigzag 0xFFFFFFFE = FE FF FF FF 0F;
            // floor 15 -> zigzag 30 = 1E; inner length 14 = 0x0E; aim 20 01.
            (
                intent(u32::MAX, position(i32::MIN, i32::MAX, 15), true),
                vec![
                    0x08, 0xff, 0xff, 0xff, 0xff, 0x0f, 0x10, 0x03, 0x1a, 0x0e, 0x08, 0xff, 0xff,
                    0xff, 0xff, 0x0f, 0x10, 0xfe, 0xff, 0xff, 0xff, 0x0f, 0x18, 0x1e, 0x20, 0x01,
                ],
            ),
        ]
    }

    /// Hand-computed canonical proto3 bytes (not produced by the encoder under test).
    #[test]
    fn death_occurrence_delta_round_trips_only_with_742() {
        let legacy = [0x10, 150, 1, 0x18, 25, 0x20, 50, 0x28, 5];
        let occurrence = [
            0x71, 0x31, 0x29, 0x26, 0x51, 0x20, 0x7b, 0x4d, 0xbe, 0x37, 0xb4, 0x53, 0x0c, 0x42,
            0x4a, 0x55,
        ];
        let vitals = ActorVitals {
            max_health: 150,
            mana: 25,
            max_mana: 50,
            soul: 5,
            death_occurrence_id: Some(occurrence),
            ..ActorVitals::default()
        };
        assert_eq!(
            encode_actor_vitals_delta(&vitals, false).as_deref(),
            Ok(legacy.as_slice())
        );
        let negotiated = encode_actor_vitals_delta(&vitals, true).expect("negotiated delta");
        assert_eq!(
            negotiated,
            [legacy.as_slice(), &[0x42, 16], &occurrence].concat()
        );
        assert_eq!(decode_actor_vitals_delta(&negotiated, true), Ok(vitals));
        assert_eq!(
            decode_actor_vitals_delta(&negotiated, false),
            Err(ActorSpellError::Malformed)
        );
        assert!(decode_actor_vitals_delta(&negotiated[..negotiated.len() - 1], true).is_err());
        assert!(
            decode_actor_vitals_delta(&[&negotiated[..], &[0x42, 16], &occurrence].concat(), true)
                .is_err()
        );
        let living = ActorVitals {
            health: 1,
            ..vitals
        };
        assert_eq!(
            encode_actor_vitals_delta(&living, true),
            Err(ActorSpellError::Malformed)
        );
    }

    fn vitals_fixtures() -> Vec<(ActorVitals, Vec<u8>)> {
        vec![
            // All zero: every field omitted.
            (ActorVitals::default(), vec![]),
            // A non-monk: 150 = 96 01, 55 = 37, 100 = 64; harmony and serene omitted.
            (
                ActorVitals {
                    health: 150,
                    max_health: 150,
                    mana: 55,
                    max_mana: 55,
                    soul: 100,
                    harmony: 0,
                    serene: false,
                    death_occurrence_id: None,
                },
                vec![
                    0x08, 0x96, 0x01, 0x10, 0x96, 0x01, 0x18, 0x37, 0x20, 0x37, 0x28, 0x64,
                ],
            ),
            // A Serene monk at full Harmony, mana and soul 0 omitted: 30 05 | 38 01.
            (
                ActorVitals {
                    health: 1,
                    max_health: 2,
                    mana: 0,
                    max_mana: 3,
                    soul: 0,
                    harmony: 5,
                    serene: true,
                    death_occurrence_id: None,
                },
                vec![0x08, 0x01, 0x10, 0x02, 0x20, 0x03, 0x30, 0x05, 0x38, 0x01],
            ),
            // SPELL-D8 worst case, 27 bytes: 2^28 - 1 = FF FF FF 7F, 16383 = FF 7F.
            (
                ActorVitals {
                    health: MAX_VITAL_POOL,
                    max_health: MAX_VITAL_POOL,
                    mana: MAX_VITAL_POOL,
                    max_mana: MAX_VITAL_POOL,
                    soul: MAX_SOUL,
                    harmony: MAX_HARMONY,
                    serene: true,
                    death_occurrence_id: None,
                },
                vec![
                    0x08, 0xff, 0xff, 0xff, 0x7f, 0x10, 0xff, 0xff, 0xff, 0x7f, 0x18, 0xff, 0xff,
                    0xff, 0x7f, 0x20, 0xff, 0xff, 0xff, 0x7f, 0x28, 0xff, 0x7f, 0x30, 0x05, 0x38,
                    0x01,
                ],
            ),
        ]
    }

    #[test]
    fn spell_cast_intent_matches_independent_fixtures() {
        for (value, bytes) in intent_fixtures() {
            assert_eq!(encode_spell_cast_intent(&value), bytes, "{value:?}");
            assert!(bytes.len() <= MAX_SPELL_CAST_INTENT_BYTES);
            assert_eq!(decode_spell_cast_intent(&bytes), Ok(value), "{bytes:02x?}");
        }
        // The canonical worst case stays inside the SPELL-D7 bound.
        let worst =
            encode_spell_cast_intent(&intent(u32::MAX, position(i32::MIN, i32::MIN, 15), true));
        assert_eq!(worst.len(), 26);
        // Field order is not significant, and explicit proto3 defaults decode as omitted ones.
        assert_eq!(
            decode_spell_cast_intent(&[0x20, 0x01, 0x10, 0x02, 0x08, 0x07]),
            Ok(intent(7, SpellTarget::AttackTarget, true))
        );
        assert_eq!(
            decode_spell_cast_intent(&[0x08, 0x01, 0x10, 0x01, 0x20, 0x00]),
            Ok(intent(1, SpellTarget::None, false))
        );
        assert_eq!(
            decode_spell_cast_intent(&[
                0x08, 0x01, 0x10, 0x03, 0x1a, 0x06, 0x08, 0x00, 0x10, 0x00, 0x18, 0x00
            ]),
            Ok(intent(1, position(0, 0, 0), false))
        );
        // The deepest Global floor is accepted: 15 -> zigzag 30 = 1E.
        assert_eq!(
            decode_spell_cast_intent(&[0x08, 0x01, 0x10, 0x03, 0x1a, 0x02, 0x18, 0x1e]),
            Ok(intent(1, position(0, 0, 15), false))
        );
    }

    #[test]
    fn spell_cast_intent_refuses_everything_else() {
        let malformed: &[(&str, &[u8])] = &[
            ("empty", &[]),
            ("spell absent", &[0x10, 0x01]),
            ("spell zero", &[0x08, 0x00, 0x10, 0x01]),
            (
                "spell above u32",
                &[0x08, 0x80, 0x80, 0x80, 0x80, 0x10, 0x10, 0x01],
            ),
            ("target absent", &[0x08, 0x01]),
            ("target zero", &[0x08, 0x01, 0x10, 0x00]),
            ("target unknown", &[0x08, 0x01, 0x10, 0x04]),
            ("spell repeated", &[0x08, 0x01, 0x08, 0x02, 0x10, 0x01]),
            ("target repeated", &[0x08, 0x01, 0x10, 0x01, 0x10, 0x01]),
            (
                "aim repeated",
                &[0x08, 0x01, 0x10, 0x01, 0x20, 0x01, 0x20, 0x01],
            ),
            (
                "position repeated",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x00, 0x1a, 0x00],
            ),
            ("unknown field 5", &[0x08, 0x01, 0x10, 0x01, 0x28, 0x01]),
            ("spell wrong wire type", &[0x0a, 0x00, 0x10, 0x01]),
            ("aim not a bool", &[0x08, 0x01, 0x10, 0x01, 0x20, 0x02]),
            ("position with NONE", &[0x08, 0x01, 0x10, 0x01, 0x1a, 0x00]),
            (
                "position with ATTACK_TARGET",
                &[0x08, 0x01, 0x10, 0x02, 0x1a, 0x00],
            ),
            ("POSITION without position", &[0x08, 0x01, 0x10, 0x03]),
            // 32768 -> zigzag 65536 = 80 80 04; -32769 -> zigzag 65537 = 81 80 04.
            (
                "floor above int16",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x04, 0x18, 0x80, 0x80, 0x04],
            ),
            (
                "floor below int16",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x04, 0x18, 0x81, 0x80, 0x04],
            ),
            (
                "x above sint32",
                &[
                    0x08, 0x01, 0x10, 0x03, 0x1a, 0x06, 0x08, 0x80, 0x80, 0x80, 0x80, 0x10,
                ],
            ),
            (
                "position unknown field",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x02, 0x20, 0x01],
            ),
            (
                "position field repeated",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x04, 0x08, 0x02, 0x08, 0x02],
            ),
            (
                "position length past end",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x05, 0x08],
            ),
            ("truncated key", &[0x08]),
            ("truncated varint", &[0x08, 0x81]),
            (
                "varint over 10 bytes",
                &[
                    0x08, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f, 0x10, 0x01,
                ],
            ),
        ];
        for (case, bytes) in malformed {
            assert_eq!(
                decode_spell_cast_intent(bytes),
                Err(ActorSpellError::Malformed),
                "{case}"
            );
        }
        assert_eq!(
            decode_spell_cast_intent(&[0; MAX_SPELL_CAST_INTENT_BYTES + 1]),
            Err(ActorSpellError::LimitExceeded)
        );
    }

    fn aimed(
        index: u32,
        target: SpellTarget,
        aim_mode: Option<SpellAimMode>,
    ) -> AimedSpellCastIntent {
        AimedSpellCastIntent {
            intent: intent(index, target, false),
            aim_mode,
        }
    }

    #[test]
    fn aimed_spell_cast_intent_round_trips_and_old_encoding_still_decodes() {
        // Hand-computed bytes; field 5 `aim_mode` is 28 <mode>.
        let fixtures = [
            (
                aimed(1, SpellTarget::None, Some(SpellAimMode::Facing)),
                vec![0x08, 0x01, 0x10, 0x01, 0x28, 0x01],
                intent(1, SpellTarget::None, false),
            ),
            (
                aimed(7, SpellTarget::None, Some(SpellAimMode::Target)),
                vec![0x08, 0x07, 0x10, 0x01, 0x28, 0x03],
                intent(7, SpellTarget::None, true),
            ),
            (
                aimed(5, position(100, -1, 7), Some(SpellAimMode::Cursor)),
                vec![
                    0x08, 0x05, 0x10, 0x03, 0x1a, 0x07, 0x08, 0xc8, 0x01, 0x10, 0x01, 0x18, 0x0e,
                    0x28, 0x02,
                ],
                intent(5, position(100, -1, 7), true),
            ),
        ];
        let selected = [CAPABILITY_SPELL_AIM_MODE_V1];
        for (value, bytes, resolved) in fixtures {
            assert_eq!(encode_aimed_spell_cast_intent(&value), Ok(bytes.clone()));
            assert_eq!(decode_aimed_spell_cast_intent(&bytes), Ok(value));
            assert_eq!(value.resolved(), resolved);
            assert_eq!(
                decode_spell_cast_intent_selected(&selected, &bytes),
                Ok(resolved)
            );
            // Without the capability field 5 is an unknown field.
            assert_eq!(
                decode_spell_cast_intent_selected(&[], &bytes),
                Err(ActorSpellError::Malformed)
            );
            assert_eq!(
                decode_spell_cast_intent(&bytes),
                Err(ActorSpellError::Malformed)
            );
        }
        // Every old encoding decodes unchanged, with no aim mode, on both profiles.
        for (value, bytes) in intent_fixtures() {
            let old = AimedSpellCastIntent {
                intent: value,
                aim_mode: None,
            };
            assert_eq!(decode_aimed_spell_cast_intent(&bytes), Ok(old));
            assert_eq!(old.resolved(), value);
            assert_eq!(encode_aimed_spell_cast_intent(&old), Ok(bytes.clone()));
            for profile in [&selected[..], &[]] {
                assert_eq!(
                    decode_spell_cast_intent_selected(profile, &bytes),
                    Ok(value)
                );
            }
        }
        // An explicit zero is the proto3 default: no aim mode.
        assert_eq!(
            decode_aimed_spell_cast_intent(&[0x08, 0x01, 0x10, 0x01, 0x28, 0x00]),
            Ok(aimed(1, SpellTarget::None, None))
        );
        // The aimed worst case is 26 bytes, inside the SPELL-D7 bound.
        let worst = encode_aimed_spell_cast_intent(&aimed(
            u32::MAX,
            position(i32::MIN, i32::MIN, 15),
            Some(SpellAimMode::Cursor),
        ))
        .expect("aimed worst case");
        assert_eq!(worst.len(), 26);
        assert!(SCHEMA.contains("SpellAimMode aim_mode = 5;"));
    }

    #[test]
    fn aimed_spell_cast_intent_refuses_inconsistent_options() {
        let malformed: &[(&str, &[u8])] = &[
            ("mode unknown", &[0x08, 0x01, 0x10, 0x01, 0x28, 0x04]),
            (
                "mode repeated",
                &[0x08, 0x01, 0x10, 0x01, 0x28, 0x01, 0x28, 0x01],
            ),
            (
                "mode with aim_at_target",
                &[0x08, 0x01, 0x10, 0x01, 0x20, 0x01, 0x28, 0x03],
            ),
            (
                "FACING with POSITION",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x00, 0x28, 0x01],
            ),
            ("CURSOR with NONE", &[0x08, 0x01, 0x10, 0x01, 0x28, 0x02]),
            (
                "CURSOR with ATTACK_TARGET",
                &[0x08, 0x01, 0x10, 0x02, 0x28, 0x02],
            ),
            (
                "TARGET with ATTACK_TARGET",
                &[0x08, 0x01, 0x10, 0x02, 0x28, 0x03],
            ),
            (
                "TARGET with POSITION",
                &[0x08, 0x01, 0x10, 0x03, 0x1a, 0x00, 0x28, 0x03],
            ),
            ("unknown field 6", &[0x08, 0x01, 0x10, 0x01, 0x30, 0x01]),
        ];
        for (case, bytes) in malformed {
            assert_eq!(
                decode_aimed_spell_cast_intent(bytes),
                Err(ActorSpellError::Malformed),
                "{case}"
            );
        }
        for value in [
            AimedSpellCastIntent {
                intent: intent(1, SpellTarget::None, true),
                aim_mode: Some(SpellAimMode::Target),
            },
            aimed(1, SpellTarget::AttackTarget, Some(SpellAimMode::Target)),
            aimed(1, SpellTarget::None, Some(SpellAimMode::Cursor)),
            aimed(1, position(1, 1, 7), Some(SpellAimMode::Facing)),
        ] {
            assert_eq!(
                encode_aimed_spell_cast_intent(&value),
                Err(ActorSpellError::Malformed),
                "{value:?}"
            );
        }
        assert_eq!(
            decode_aimed_spell_cast_intent(&[0; MAX_SPELL_CAST_INTENT_BYTES + 1]),
            Err(ActorSpellError::LimitExceeded)
        );
    }

    #[test]
    fn spell_cast_result_matches_independent_fixtures_and_refuses_unknown() {
        let fixtures = [
            (SpellCastDisposition::Cast, [0x08, 0x01]),
            (SpellCastDisposition::CoolingDown, [0x08, 0x02]),
            (SpellCastDisposition::LevelTooLow, [0x08, 0x03]),
            (SpellCastDisposition::MagicLevelTooLow, [0x08, 0x04]),
            (SpellCastDisposition::NotEnoughMana, [0x08, 0x05]),
            (SpellCastDisposition::NotEnoughSoul, [0x08, 0x06]),
            (SpellCastDisposition::NotAvailable, [0x08, 0x07]),
            (SpellCastDisposition::TargetRequired, [0x08, 0x08]),
            (SpellCastDisposition::TargetIllegal, [0x08, 0x09]),
            (SpellCastDisposition::Rejected, [0x08, 0x0a]),
        ];
        for (disposition, bytes) in fixtures {
            assert_eq!(encode_spell_cast_result(disposition), bytes);
            assert!(bytes.len() <= MAX_SPELL_CAST_RESULT_BYTES);
            assert_eq!(decode_spell_cast_result(&bytes), Ok(disposition));
        }
        for bad in [
            &[][..],                       // missing disposition
            &[0x08, 0x00][..],             // zero enum
            &[0x08, 0x0b][..],             // unknown enum
            &[0x08, 0x01, 0x08, 0x01][..], // repeated field
            &[0x10, 0x01][..],             // unknown field
            &[0x08][..],                   // truncated
        ] {
            assert_eq!(
                decode_spell_cast_result(bad),
                Err(ActorSpellError::Malformed),
                "{bad:02x?}"
            );
        }
        assert_eq!(
            decode_spell_cast_result(&[0x08, 0x81, 0x80, 0x80, 0x00]),
            Err(ActorSpellError::LimitExceeded)
        );
    }

    #[test]
    fn spell_cast_result_detail_round_trips_and_fails_closed() {
        use SpellCastRefusalDetail as D;
        let details = [
            D::NotLearned,
            D::Vocation,
            D::Premium,
            D::NeedsWeapon,
            D::NeedsShield,
            D::ProtectionZone,
            D::GoUpstairs,
            D::GoDownstairs,
            D::OutOfRange,
            D::NotReachable,
            D::OnlyCreatures,
            D::NotEnoughRoom,
            D::Muted,
        ];
        for (index, detail) in details.into_iter().enumerate() {
            let value = u8::try_from(index + 1).expect("13 values");
            let bytes = [0x08, 0x0a, 0x10, value];
            assert_eq!(
                encode_spell_cast_result_with_detail(SpellCastDisposition::Rejected, Some(detail)),
                Ok(bytes.to_vec())
            );
            assert!(bytes.len() <= MAX_SPELL_CAST_RESULT_BYTES);
            assert_eq!(
                decode_spell_cast_result_with_detail(&bytes),
                Ok((SpellCastDisposition::Rejected, Some(detail)))
            );
            // A peer without PRESENTATION_V1 never accepts field 2.
            assert_eq!(
                decode_spell_cast_result(&bytes),
                Err(ActorSpellError::Malformed)
            );
        }
        assert_eq!(
            encode_spell_cast_result_with_detail(SpellCastDisposition::Cast, None),
            Ok(vec![0x08, 0x01])
        );
        assert_eq!(
            decode_spell_cast_result_with_detail(&[0x10, 0x07, 0x08, 0x07]),
            Ok((SpellCastDisposition::NotAvailable, Some(D::GoUpstairs)))
        );
        assert_eq!(
            encode_spell_cast_result_with_detail(SpellCastDisposition::Cast, Some(D::Muted)),
            Err(ActorSpellError::Malformed)
        );
        for bad in [
            &[0x08, 0x01, 0x10, 0x01][..],       // detail with CAST
            &[0x08, 0x0a, 0x10, 0x00][..],       // zero detail
            &[0x08, 0x0a, 0x10, 0x0e][..],       // unknown detail
            &[0x10, 0x01][..],                   // missing disposition
            &[0x08, 0x0a, 0x10, 0x01, 0x10][..], // repeated detail
            &[0x08, 0x0a, 0x18, 0x01][..],       // unknown field
        ] {
            let expected = if bad.len() > MAX_SPELL_CAST_RESULT_BYTES {
                ActorSpellError::LimitExceeded
            } else {
                ActorSpellError::Malformed
            };
            assert_eq!(
                decode_spell_cast_result_with_detail(bad),
                Err(expected),
                "{bad:02x?}"
            );
        }
        assert!(SCHEMA.contains("SpellCastRefusalDetail detail = 2;"));
    }

    #[test]
    fn actor_vitals_matches_independent_fixtures() {
        for (value, bytes) in vitals_fixtures() {
            assert_eq!(encode_actor_vitals(&value), Ok(bytes.clone()), "{value:?}");
            assert!(bytes.len() <= MAX_ACTOR_VITALS_BYTES);
            assert_eq!(decode_actor_vitals(&bytes), Ok(value), "{bytes:02x?}");
        }
        // Explicit proto3 defaults decode as omitted ones, in any field order.
        assert_eq!(
            decode_actor_vitals(&[0x38, 0x00, 0x30, 0x00, 0x08, 0x00]),
            Ok(ActorVitals::default())
        );
        assert_eq!(
            decode_actor_vitals(&[0x30, 0x03, 0x08, 0x0a]),
            Ok(ActorVitals {
                health: 10,
                harmony: 3,
                ..ActorVitals::default()
            })
        );
    }

    #[test]
    fn actor_vitals_bounds_fail_closed_in_both_directions() {
        let at_bounds = ActorVitals {
            health: MAX_VITAL_POOL,
            max_health: MAX_VITAL_POOL,
            mana: MAX_VITAL_POOL,
            max_mana: MAX_VITAL_POOL,
            soul: MAX_SOUL,
            harmony: MAX_HARMONY,
            serene: true,
            death_occurrence_id: None,
        };
        assert_eq!(encode_actor_vitals(&at_bounds).map(|b| b.len()), Ok(27));
        // The encoder refuses every value one above its bound as a server fault.
        let over: [(&str, ActorVitals, ActorSpellError); 6] = [
            (
                "health",
                ActorVitals {
                    health: MAX_VITAL_POOL + 1,
                    ..at_bounds
                },
                ActorSpellError::LimitExceeded,
            ),
            (
                "max_health",
                ActorVitals {
                    max_health: MAX_VITAL_POOL + 1,
                    ..at_bounds
                },
                ActorSpellError::LimitExceeded,
            ),
            (
                "mana",
                ActorVitals {
                    mana: MAX_VITAL_POOL + 1,
                    ..at_bounds
                },
                ActorSpellError::LimitExceeded,
            ),
            (
                "max_mana",
                ActorVitals {
                    max_mana: u32::MAX,
                    ..at_bounds
                },
                ActorSpellError::LimitExceeded,
            ),
            (
                "soul",
                ActorVitals {
                    soul: MAX_SOUL + 1,
                    ..at_bounds
                },
                ActorSpellError::LimitExceeded,
            ),
            (
                "harmony",
                ActorVitals {
                    harmony: MAX_HARMONY + 1,
                    ..at_bounds
                },
                ActorSpellError::Malformed,
            ),
        ];
        for (case, value, error) in over {
            assert_eq!(encode_actor_vitals(&value), Err(error), "{case}");
        }
        // The decoder rejects the same values: 2^28 = 80 80 80 80 01, 16384 = 80 80 01.
        let rejected: &[(&str, &[u8], ActorSpellError)] = &[
            (
                "health 2^28",
                &[0x08, 0x80, 0x80, 0x80, 0x80, 0x01],
                ActorSpellError::LimitExceeded,
            ),
            (
                "max_health 2^28",
                &[0x10, 0x80, 0x80, 0x80, 0x80, 0x01],
                ActorSpellError::LimitExceeded,
            ),
            (
                "mana 2^28",
                &[0x18, 0x80, 0x80, 0x80, 0x80, 0x01],
                ActorSpellError::LimitExceeded,
            ),
            (
                "max_mana u32::MAX",
                &[0x20, 0xff, 0xff, 0xff, 0xff, 0x0f],
                ActorSpellError::LimitExceeded,
            ),
            (
                "soul 16384",
                &[0x28, 0x80, 0x80, 0x01],
                ActorSpellError::LimitExceeded,
            ),
            ("harmony 6", &[0x30, 0x06], ActorSpellError::Malformed),
            ("serene 2", &[0x38, 0x02], ActorSpellError::Malformed),
            (
                "health above u32",
                &[0x08, 0x80, 0x80, 0x80, 0x80, 0x10],
                ActorSpellError::Malformed,
            ),
            (
                "repeated field",
                &[0x08, 0x01, 0x08, 0x01],
                ActorSpellError::Malformed,
            ),
            (
                "repeated serene",
                &[0x38, 0x01, 0x38, 0x01],
                ActorSpellError::Malformed,
            ),
            ("unknown field 8", &[0x40, 0x01], ActorSpellError::Malformed),
            ("field 0", &[0x00, 0x01], ActorSpellError::Malformed),
            ("wrong wire type", &[0x0a, 0x00], ActorSpellError::Malformed),
            ("truncated", &[0x08], ActorSpellError::Malformed),
        ];
        for (case, bytes, error) in rejected {
            assert_eq!(decode_actor_vitals(bytes), Err(*error), "{case}");
        }
        assert_eq!(
            decode_actor_vitals(&[0; MAX_ACTOR_VITALS_BYTES + 1]),
            Err(ActorSpellError::LimitExceeded)
        );
    }

    #[test]
    fn registries_bind_the_spell_cast_wire_ids_and_limits() {
        let protocol: Value = serde_json::from_str(PROTOCOL_REGISTRY).expect("protocol registry");
        let commands = protocol["command_types"].as_array().expect("command_types");
        let command = commands
            .iter()
            .find(|command| command["id"] == COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT)
            .expect("WORLD_ACTOR_SPELL_CAST_INTENT registered");
        assert_eq!(command["name"], "WORLD_ACTOR_SPELL_CAST_INTENT");
        assert_eq!(
            command["payload_schema"],
            "docs/contracts/protocol-oteryn/v1/actor_spell_v1.proto#WorldActorSpellCastIntentV1"
        );
        assert_eq!(
            command["result_schema"],
            "docs/contracts/protocol-oteryn/v1/actor_spell_v1.proto#WorldActorSpellCastResultV1"
        );
        assert_eq!(
            command["max_payload_bytes"],
            MAX_SPELL_CAST_INTENT_BYTES as u64
        );
        assert_eq!(
            command["max_result_payload_bytes"],
            MAX_SPELL_CAST_RESULT_BYTES as u64
        );

        let domains = protocol["state_domains"].as_array().expect("state_domains");
        let domain = domains
            .iter()
            .find(|domain| domain["id"] == STATE_DOMAIN_ACTOR_VITALS)
            .expect("ACTOR_VITALS registered");
        assert_eq!(domain["name"], "ACTOR_VITALS");
        assert_eq!(domain["owner"], "current ChannelRuntime");
        for (types, id, name, max_bytes) in [
            (
                "delta_types",
                DELTA_TYPE_ACTOR_VITALS_V1,
                "ACTOR_VITALS_DELTA_V1",
                MAX_ACTOR_VITALS_DEATH_OCCURRENCE_BYTES,
            ),
            (
                "snapshot_types",
                SNAPSHOT_TYPE_ACTOR_VITALS_V1,
                "ACTOR_VITALS_SNAPSHOT_V1",
                MAX_ACTOR_VITALS_BYTES,
            ),
        ] {
            let entries = domain[types].as_array().expect(types);
            assert_eq!(entries.len(), 1, "{types}");
            assert_eq!(entries[0]["id"], id);
            assert_eq!(entries[0]["name"], name);
            assert_eq!(
                entries[0]["payload_schema"],
                "docs/contracts/protocol-oteryn/v1/actor_spell_v1.proto#ActorVitalsV1"
            );
            assert_eq!(entries[0]["max_payload_bytes"], max_bytes as u64);
        }

        // Every registered schema anchor names a message of the proto file.
        for message in [
            "WorldActorSpellCastIntentV1",
            "WorldActorSpellCastResultV1",
            "ActorVitalsV1",
        ] {
            assert!(
                SCHEMA.contains(&format!("message {message} {{")),
                "{message}"
            );
        }

        let resources: Value = serde_json::from_str(RESOURCE_REGISTRY).expect("resource registry");
        let entries = resources["entries"].as_array().expect("entries");
        let limit = |id: &str| {
            entries
                .iter()
                .find(|entry| entry["id"] == id)
                .and_then(|entry| entry["hard_maximum"].as_u64())
        };
        assert_eq!(limit("SPELL-RL-01"), Some(1));
        assert_eq!(limit("SPELL-RL-02"), Some(2));
        assert_eq!(limit("SPELL-RL-02"), limit("ABILITY01-EFFECT-PLAN-ENTRIES"));
        assert_eq!(limit("SPELL-RL-03"), Some(1));
    }
}

#[cfg(test)]
#[path = "actor_spell_fuzz_tests.rs"]
mod fuzz_tests;

#[cfg(test)]
mod count_bounds_tests {
    #[test]
    fn f26_borrowed_length_bounds() {
        crate::count_bounds_tests::borrowed_length_bounds(super::read_bytes);
    }
}
