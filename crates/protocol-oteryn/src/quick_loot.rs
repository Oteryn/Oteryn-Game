//! QUICKLOOT-1 bounded wire messages for manual loot and durable recipient assignment.
use crate::charm_wire::{
    CyclopediaWireError, push_message_field, push_nonzero_varint_field, push_varint,
    push_varint_field, read_bytes, read_uint32, read_varint, set_once,
};
use crate::item_view::ItemHandle;
use std::collections::BTreeSet;

pub const CAPABILITY_QUICK_LOOT_V1: u32 = 98;
pub const COMMAND_TYPE_QUICK_LOOT: u32 = 114;
pub const CAPABILITY_QUICK_LOOT_TARGET_HANDLES: u32 = 799;
pub const CAPABILITY_QUICK_LOOT_V2: u32 = 800;
pub const COMMAND_TYPE_QUICK_LOOT_V2: u32 = 6253;
pub const CAPABILITY_QUICK_LOOT_DESTINATIONS_V1: u32 = 607;
pub const COMMAND_TYPE_QUICK_LOOT_DESTINATIONS: u32 = 6376;
pub const COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE: u32 = 6377;
pub const CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1: u32 = 747;
/// Result field 2 carries the number of corpses a run committed a transfer from.
pub const CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1: u32 = 757;
pub const STATE_DOMAIN_QUICK_LOOT: u32 = 63;
pub const SNAPSHOT_TYPE_QUICK_LOOT_FILTERS_V1: u32 = 1;
pub const MAX_QUICK_LOOT_FILTER_ITEMS: usize = 2_048;
pub const MAX_QUICK_LOOT_FILTER_SNAPSHOT_BYTES: usize = 20_488;
pub const MAX_QUICK_LOOT_REQUEST_BYTES: usize = 64;
pub const MAX_QUICK_LOOT_RESULT_BYTES: usize = 32_768;
pub const MAX_QUICK_LOOT_RESULTS: usize = 1_280;
pub type QuickLootWireError = CyclopediaWireError;

type WireResult<T> = Result<T, QuickLootWireError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickLootAction {
    Click = 1,
    LootAll = 2,
    Assign = 3,
    FilterAdd = 4,
    FilterRemove = 5,
    FilterClear = 6,
    FilterSelect = 7,
    UnassignLoot = 8,
    ReviewDestinations = 9,
    AssignObtain = 10,
    UnassignObtain = 11,
    AssignAllLoot = 12,
    AssignAllObtain = 13,
    Distribute = 14,
    AssignLoot = 15,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickLootCategory {
    Gold = 1,
    CreatureProduct = 2,
    Equipment = 3,
    Consumable = 4,
    Other = 5,
    Armor = 6,
    Necklace = 7,
    Boots = 8,
    Containers = 9,
    Decoration = 10,
    Food = 11,
    Helmet = 12,
    Legs = 13,
    Potion = 14,
    Ring = 15,
    Rune = 16,
    Shield = 17,
    Tools = 18,
    Valuables = 19,
    Ammunition = 20,
    Axe = 21,
    Club = 22,
    DistanceWeapon = 23,
    Sword = 24,
    Wand = 25,
    Quiver = 26,
    FistWeapon = 27,
}
impl QuickLootCategory {
    pub const ALL: [Self; 27] = [
        Self::Gold,
        Self::CreatureProduct,
        Self::Equipment,
        Self::Consumable,
        Self::Other,
        Self::Armor,
        Self::Necklace,
        Self::Boots,
        Self::Containers,
        Self::Decoration,
        Self::Food,
        Self::Helmet,
        Self::Legs,
        Self::Potion,
        Self::Ring,
        Self::Rune,
        Self::Shield,
        Self::Tools,
        Self::Valuables,
        Self::Ammunition,
        Self::Axe,
        Self::Club,
        Self::DistanceWeapon,
        Self::Sword,
        Self::Wand,
        Self::Quiver,
        Self::FistWeapon,
    ];

    pub const fn from_wire(value: u32) -> Option<Self> {
        match value.checked_sub(1) {
            Some(index) if index < Self::ALL.len() as u32 => Some(Self::ALL[index as usize]),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickLootRecipient {
    Container = 1,
    GoldPouch = 2,
    MainContainer = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickLootFilterMode {
    Skip = 1,
    Accept = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickLootFilterSnapshot {
    pub active_mode: QuickLootFilterMode,
    pub skipped_definition_refs: BTreeSet<u32>,
    pub accepted_definition_refs: BTreeSet<u32>,
}

pub fn encode_quick_loot_filter_snapshot(
    snapshot: &QuickLootFilterSnapshot,
) -> WireResult<Vec<u8>> {
    let mut payload = Vec::new();
    push_varint_field(&mut payload, 1, snapshot.active_mode as u64);
    for (field, refs) in [
        (2, &snapshot.skipped_definition_refs),
        (3, &snapshot.accepted_definition_refs),
    ] {
        if refs.len() > MAX_QUICK_LOOT_FILTER_ITEMS {
            return Err(QuickLootWireError::LimitExceeded);
        }
        if refs.contains(&0) {
            return Err(QuickLootWireError::Malformed);
        }
        if !refs.is_empty() {
            let mut packed = Vec::new();
            for definition in refs {
                push_varint(&mut packed, u64::from(*definition));
            }
            push_message_field(&mut payload, field, &packed);
        }
    }
    Ok(payload)
}

pub fn decode_quick_loot_filter_snapshot(payload: &[u8]) -> WireResult<QuickLootFilterSnapshot> {
    if payload.len() > MAX_QUICK_LOOT_FILTER_SNAPSHOT_BYTES {
        return Err(QuickLootWireError::LimitExceeded);
    }
    let mut cursor = 0;
    let mut mode = None;
    let mut skipped = None;
    let mut accepted = None;
    while cursor < payload.len() {
        match read_varint(payload, &mut cursor)? {
            8 => {
                let decoded = match read_uint32(payload, &mut cursor)? {
                    1 => QuickLootFilterMode::Skip,
                    2 => QuickLootFilterMode::Accept,
                    _ => return Err(QuickLootWireError::Malformed),
                };
                set_once(&mut mode, decoded)?;
            }
            18 => set_once(
                &mut skipped,
                decode_filter_refs(read_bytes(payload, &mut cursor)?)?,
            )?,
            26 => set_once(
                &mut accepted,
                decode_filter_refs(read_bytes(payload, &mut cursor)?)?,
            )?,
            _ => return Err(QuickLootWireError::Malformed),
        }
    }
    Ok(QuickLootFilterSnapshot {
        active_mode: mode.ok_or(QuickLootWireError::Malformed)?,
        skipped_definition_refs: skipped.unwrap_or_default(),
        accepted_definition_refs: accepted.unwrap_or_default(),
    })
}

fn decode_filter_refs(packed: &[u8]) -> WireResult<BTreeSet<u32>> {
    let mut cursor = 0;
    let mut refs = BTreeSet::new();
    let mut last = 0;
    while cursor < packed.len() {
        if refs.len() == MAX_QUICK_LOOT_FILTER_ITEMS {
            return Err(QuickLootWireError::LimitExceeded);
        }
        let definition = read_uint32(packed, &mut cursor)?;
        if definition <= last {
            return Err(QuickLootWireError::Malformed);
        }
        refs.insert(definition);
        last = definition;
    }
    Ok(refs)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickLootRequest {
    pub action: QuickLootAction,
    pub corpse: Option<[u8; 16]>,
    pub category: Option<QuickLootCategory>,
    pub recipient: Option<QuickLootRecipient>,
    pub recipient_id: Option<[u8; 16]>,
    pub fallback_to_main: bool,
    pub filter_mode: Option<QuickLootFilterMode>,
    pub filter_definition_ref: Option<u32>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickLootItemResult {
    pub item: [u8; 16],
    pub accepted: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickLootResult {
    pub items: Vec<QuickLootItemResult>,
    /// Sent only to sessions that selected capability 757.
    pub committed_corpse_count: Option<u32>,
}

impl QuickLootAction {
    pub const fn command_type(self) -> u32 {
        match self {
            Self::Click
            | Self::LootAll
            | Self::Assign
            | Self::FilterAdd
            | Self::FilterRemove
            | Self::FilterClear
            | Self::FilterSelect => COMMAND_TYPE_QUICK_LOOT,
            Self::UnassignLoot
            | Self::ReviewDestinations
            | Self::AssignObtain
            | Self::UnassignObtain
            | Self::AssignAllLoot
            | Self::AssignAllObtain
            | Self::AssignLoot => COMMAND_TYPE_QUICK_LOOT_DESTINATIONS,
            Self::Distribute => COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickLootDestination {
    pub category: Option<QuickLootCategory>,
    pub recipient: QuickLootRecipient,
    pub recipient_id: Option<[u8; 16]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickLootDestinations {
    pub loot: Vec<QuickLootDestination>,
    pub obtain: Vec<QuickLootDestination>,
    pub fallback_to_main: bool,
}

const MAX_DESTINATIONS_PER_KIND: usize = 1 + QuickLootCategory::ALL.len();
pub const MAX_QUICK_LOOT_DESTINATIONS_BYTES: usize = 3 + 2 * MAX_DESTINATIONS_PER_KIND * 18;

// Each section is sorted by category, with the default row first when present.
pub fn encode_quick_loot_destinations(value: &QuickLootDestinations) -> WireResult<Vec<u8>> {
    let mut bytes = vec![u8::from(value.fallback_to_main)];
    for rows in [&value.loot, &value.obtain] {
        if rows.len() > MAX_DESTINATIONS_PER_KIND {
            return malformed();
        }
        bytes.push(rows.len() as u8);
        let mut previous = None;
        for row in rows {
            let category = row.category.map_or(0, |c| c as u8);
            if previous.is_some_and(|p| p >= category)
                || row.recipient_id.is_some()
                    == (row.recipient == QuickLootRecipient::MainContainer)
            {
                return malformed();
            }
            previous = Some(category);
            bytes.extend([category, row.recipient as u8]);
            if let Some(id) = row.recipient_id {
                bytes.extend(id);
            }
        }
    }
    Ok(bytes)
}

pub fn decode_quick_loot_destinations(mut bytes: &[u8]) -> WireResult<QuickLootDestinations> {
    if bytes.len() > MAX_QUICK_LOOT_DESTINATIONS_BYTES {
        return Err(QuickLootWireError::LimitExceeded);
    }
    let original = bytes;
    let (fallback, rest) = bytes.split_first().ok_or(QuickLootWireError::Malformed)?;
    bytes = rest;
    let mut by_kind = [Vec::new(), Vec::new()];
    for rows in &mut by_kind {
        let (count, rest) = bytes.split_first().ok_or(QuickLootWireError::Malformed)?;
        if usize::from(*count) > MAX_DESTINATIONS_PER_KIND {
            return malformed();
        }
        bytes = rest;
        for _ in 0..*count {
            let ([category, kind], rest) = bytes
                .split_first_chunk::<2>()
                .ok_or(QuickLootWireError::Malformed)?;
            let category = if *category == 0 {
                None
            } else {
                Some(
                    QuickLootCategory::from_wire(u32::from(*category))
                        .ok_or(QuickLootWireError::Malformed)?,
                )
            };
            let (recipient, recipient_id) = match kind {
                3 => {
                    bytes = rest;
                    (QuickLootRecipient::MainContainer, None)
                }
                1 | 2 => {
                    let (id, rest) = rest
                        .split_first_chunk::<16>()
                        .ok_or(QuickLootWireError::Malformed)?;
                    bytes = rest;
                    (
                        if *kind == 1 {
                            QuickLootRecipient::Container
                        } else {
                            QuickLootRecipient::GoldPouch
                        },
                        Some(*id),
                    )
                }
                _ => return malformed(),
            };
            rows.push(QuickLootDestination {
                category,
                recipient,
                recipient_id,
            });
        }
    }
    let [loot, obtain] = by_kind;
    let result = QuickLootDestinations {
        loot,
        obtain,
        fallback_to_main: *fallback == 1,
    };
    if encode_quick_loot_destinations(&result)? != original {
        return malformed();
    }
    Ok(result)
}

fn malformed<T>() -> WireResult<T> {
    Err(QuickLootWireError::Malformed)
}
fn enum_value<T>(value: u32, values: &[(u32, T)]) -> WireResult<T>
where
    T: Copy,
{
    values
        .iter()
        .find(|(wire, _)| *wire == value)
        .map(|(_, value)| *value)
        .ok_or(QuickLootWireError::Malformed)
}
fn read_fields(
    mut input: &[u8],
    mut field: impl FnMut(u64, u64, &[u8], &mut usize) -> WireResult<()>,
) -> WireResult<()> {
    let mut cursor = 0;
    while cursor < input.len() {
        let key = read_varint(input, &mut cursor)?;
        field(key >> 3, key & 7, input, &mut cursor)?;
    }
    input = &input[cursor..];
    debug_assert!(input.is_empty());
    Ok(())
}
fn uuid(bytes: &[u8]) -> WireResult<[u8; 16]> {
    bytes.try_into().map_err(|_| QuickLootWireError::Malformed)
}

pub fn encode_quick_loot_request(request: &QuickLootRequest) -> WireResult<Vec<u8>> {
    validate_request(request, false, false)?;
    Ok(encode_request(request, None))
}

/// Encode a native item handle for an item click, assignment or distribution. Leave the
/// corresponding UUID field absent. The server resolves the handle on entry.
pub fn encode_quick_loot_view_request(
    request: &QuickLootRequest,
    handle: ItemHandle,
) -> WireResult<Vec<u8>> {
    if (request.action.command_type() == COMMAND_TYPE_QUICK_LOOT
        && request.action != QuickLootAction::Click)
        || request.corpse.is_some()
        || request.recipient_id.is_some()
    {
        return malformed();
    }
    validate_request(request, true, false)?;
    Ok(encode_request(request, Some(handle.get().to_le_bytes())))
}

/// Encode a session handle into a 16-byte target field for command 6253.
pub const fn encode_target_handle(handle: ItemHandle) -> [u8; 16] {
    (handle.get() as u128).to_be_bytes()
}

pub fn decode_target_handle(bytes: [u8; 16]) -> Option<ItemHandle> {
    ItemHandle::new(u64::try_from(u128::from_be_bytes(bytes)).ok()?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickLootTargetVersion {
    V1,
    V2,
}

impl QuickLootTargetVersion {
    const V2_SUFFIX: [u8; 2] = [9 << 3, 2];
}

pub fn encode_quick_loot_target_request(
    version: QuickLootTargetVersion,
    request: &QuickLootRequest,
) -> WireResult<Vec<u8>> {
    validate_target_request(request)?;
    validate_request(request, false, true)?;
    let mut payload = encode_request(request, None);
    if version == QuickLootTargetVersion::V2 {
        payload.extend(QuickLootTargetVersion::V2_SUFFIX);
    }
    Ok(payload)
}

pub fn decode_quick_loot_target_request(
    payload: &[u8],
) -> WireResult<(QuickLootTargetVersion, QuickLootRequest)> {
    if payload.len() > MAX_QUICK_LOOT_REQUEST_BYTES {
        return Err(QuickLootWireError::LimitExceeded);
    }
    if let Ok(request) = decode_request(payload, |_| None, true) {
        validate_target_request(&request)?;
        return Ok((QuickLootTargetVersion::V1, request));
    }
    let body = payload
        .strip_suffix(&QuickLootTargetVersion::V2_SUFFIX)
        .ok_or(QuickLootWireError::Malformed)?;
    let request = decode_request(body, |_| None, true)?;
    validate_target_request(&request)?;
    Ok((QuickLootTargetVersion::V2, request))
}

fn validate_target_request(request: &QuickLootRequest) -> WireResult<()> {
    if request.action.command_type() != COMMAND_TYPE_QUICK_LOOT
        || [request.corpse, request.recipient_id]
            .into_iter()
            .flatten()
            .any(|target| decode_target_handle(target).is_none())
    {
        return malformed();
    }
    Ok(())
}

fn encode_request(r: &QuickLootRequest, handle: Option<[u8; 8]>) -> Vec<u8> {
    let request = r;
    let mut out = Vec::new();
    push_varint_field(&mut out, 1, request.action as u64);
    if let Some(value) = handle.filter(|_| uses_source_handle(request.action)) {
        push_message_field(&mut out, 2, &value);
    } else if let Some(value) = request.corpse {
        push_message_field(&mut out, 2, &value);
    }
    if let Some(value) = request.category {
        push_varint_field(&mut out, 3, value as u64);
    }
    if let Some(value) = request.recipient {
        push_varint_field(&mut out, 4, value as u64);
    }
    if let Some(value) = handle.filter(|_| !uses_source_handle(request.action)) {
        push_message_field(&mut out, 5, &value);
    } else if let Some(value) = request.recipient_id {
        push_message_field(&mut out, 5, &value);
    }
    push_nonzero_varint_field(&mut out, 6, u64::from(request.fallback_to_main));
    if let Some(mode) = request.filter_mode {
        push_varint_field(&mut out, 7, mode as u64);
    }
    if let Some(reference) = request.filter_definition_ref {
        push_varint_field(&mut out, 8, u64::from(reference));
    }
    out
}

fn uses_source_handle(action: QuickLootAction) -> bool {
    matches!(action, QuickLootAction::Click | QuickLootAction::Distribute)
}

fn validate_request(
    r: &QuickLootRequest,
    has_handle: bool,
    allow_implicit_pouch: bool,
) -> WireResult<()> {
    let has_source = r.corpse.is_some() || (has_handle && uses_source_handle(r.action));
    let has_recipient = r.recipient_id.is_some() || (has_handle && !uses_source_handle(r.action));
    let filter_action = matches!(
        r.action,
        QuickLootAction::FilterAdd
            | QuickLootAction::FilterRemove
            | QuickLootAction::FilterClear
            | QuickLootAction::FilterSelect
    );
    if r.action == QuickLootAction::Assign && r.category.is_some_and(|c| c as u8 > 5) {
        return malformed();
    }
    if !filter_action && (r.filter_mode.is_some() || r.filter_definition_ref.is_some()) {
        return malformed();
    }
    let valid = match r.action {
        QuickLootAction::Click => {
            has_source
                && r.category.is_none()
                && r.recipient.is_none()
                && !has_recipient
                && !r.fallback_to_main
        }
        QuickLootAction::LootAll => {
            !has_source
                && r.category.is_none()
                && r.recipient.is_none()
                && !has_recipient
                && !r.fallback_to_main
        }
        QuickLootAction::Assign
        | QuickLootAction::AssignLoot
        | QuickLootAction::AssignObtain
        | QuickLootAction::AssignAllLoot
        | QuickLootAction::AssignAllObtain => {
            !has_source
                && (!matches!(
                    r.action,
                    QuickLootAction::AssignAllLoot | QuickLootAction::AssignAllObtain
                ) || r.category.is_none())
                && (!matches!(
                    r.action,
                    QuickLootAction::AssignObtain | QuickLootAction::AssignAllObtain
                ) || !r.fallback_to_main)
                && match r.recipient {
                    Some(QuickLootRecipient::Container) => has_recipient,
                    Some(QuickLootRecipient::GoldPouch) => has_recipient || allow_implicit_pouch,
                    Some(QuickLootRecipient::MainContainer) => !has_recipient,
                    None => false,
                }
        }
        QuickLootAction::UnassignLoot
        | QuickLootAction::UnassignObtain
        | QuickLootAction::ReviewDestinations
        | QuickLootAction::Distribute => {
            has_source == (r.action == QuickLootAction::Distribute)
                && (!matches!(
                    r.action,
                    QuickLootAction::ReviewDestinations | QuickLootAction::Distribute
                ) || r.category.is_none())
                && r.recipient.is_none()
                && !has_recipient
                && !r.fallback_to_main
        }
        QuickLootAction::FilterAdd
        | QuickLootAction::FilterRemove
        | QuickLootAction::FilterClear
        | QuickLootAction::FilterSelect => {
            !has_source
                && r.category.is_none()
                && r.recipient.is_none()
                && !has_recipient
                && !r.fallback_to_main
                && r.filter_mode.is_some()
                && if matches!(
                    r.action,
                    QuickLootAction::FilterAdd | QuickLootAction::FilterRemove
                ) {
                    r.filter_definition_ref.is_some_and(|r| r > 0)
                } else {
                    r.filter_definition_ref.is_none()
                }
        }
    };
    if valid { Ok(()) } else { malformed() }
}
pub fn decode_quick_loot_request(payload: &[u8]) -> WireResult<QuickLootRequest> {
    decode_quick_loot_view_request(payload, |_| None)
}

/// Resolve a reference only through the admitted session's current handle table.
pub fn decode_quick_loot_view_request(
    payload: &[u8],
    resolve: impl Fn(ItemHandle) -> Option<[u8; 16]>,
) -> WireResult<QuickLootRequest> {
    decode_request(payload, resolve, false)
}

fn decode_request(
    payload: &[u8],
    resolve: impl Fn(ItemHandle) -> Option<[u8; 16]>,
    allow_implicit_pouch: bool,
) -> WireResult<QuickLootRequest> {
    if payload.len() > MAX_QUICK_LOOT_REQUEST_BYTES {
        return Err(QuickLootWireError::LimitExceeded);
    }
    let (mut action, mut corpse, mut category, mut recipient, mut recipient_id, mut fallback) =
        (None, None, None, None, None, None);
    let (mut filter_mode, mut filter_definition_ref) = (None, None);
    let mut raw_handle = None;
    let mut reference = |bytes: &[u8]| -> WireResult<[u8; 16]> {
        if let Ok(handle_bytes) = <[u8; 8]>::try_from(bytes) {
            let handle = ItemHandle::new(u64::from_le_bytes(handle_bytes))
                .ok_or(QuickLootWireError::Malformed)?;
            set_once(&mut raw_handle, handle_bytes)?;
            resolve(handle).ok_or(QuickLootWireError::Malformed)
        } else {
            uuid(bytes)
        }
    };
    read_fields(payload, |number, wire, input, cursor| {
        match (number, wire) {
            (1, 0) => set_once(
                &mut action,
                enum_value(
                    read_uint32(input, cursor)?,
                    &[
                        (1, QuickLootAction::Click),
                        (2, QuickLootAction::LootAll),
                        (3, QuickLootAction::Assign),
                        (4, QuickLootAction::FilterAdd),
                        (5, QuickLootAction::FilterRemove),
                        (6, QuickLootAction::FilterClear),
                        (7, QuickLootAction::FilterSelect),
                        (8, QuickLootAction::UnassignLoot),
                        (9, QuickLootAction::ReviewDestinations),
                        (10, QuickLootAction::AssignObtain),
                        (11, QuickLootAction::UnassignObtain),
                        (12, QuickLootAction::AssignAllLoot),
                        (13, QuickLootAction::AssignAllObtain),
                        (14, QuickLootAction::Distribute),
                        (15, QuickLootAction::AssignLoot),
                    ],
                )?,
            ),
            (2, 2) => set_once(&mut corpse, reference(read_bytes(input, cursor)?)?),
            (3, 0) => set_once(
                &mut category,
                QuickLootCategory::from_wire(read_uint32(input, cursor)?)
                    .ok_or(QuickLootWireError::Malformed)?,
            ),
            (4, 0) => set_once(
                &mut recipient,
                enum_value(
                    read_uint32(input, cursor)?,
                    &[
                        (1, QuickLootRecipient::Container),
                        (2, QuickLootRecipient::GoldPouch),
                        (3, QuickLootRecipient::MainContainer),
                    ],
                )?,
            ),
            (5, 2) => set_once(&mut recipient_id, reference(read_bytes(input, cursor)?)?),
            (6, 0) => {
                let v = read_uint32(input, cursor)?;
                if v > 1 {
                    return malformed();
                }
                set_once(&mut fallback, v == 1)
            }
            (7, 0) => set_once(
                &mut filter_mode,
                enum_value(
                    read_uint32(input, cursor)?,
                    &[
                        (1, QuickLootFilterMode::Skip),
                        (2, QuickLootFilterMode::Accept),
                    ],
                )?,
            ),
            (8, 0) => set_once(&mut filter_definition_ref, read_uint32(input, cursor)?),
            _ => malformed(),
        }
    })?;
    let result = QuickLootRequest {
        action: action.ok_or(QuickLootWireError::Malformed)?,
        corpse,
        category,
        recipient,
        recipient_id,
        fallback_to_main: fallback.unwrap_or(false),
        filter_mode,
        filter_definition_ref,
    };
    validate_request(&result, false, allow_implicit_pouch)?;
    if raw_handle.is_some()
        && result.action.command_type() == COMMAND_TYPE_QUICK_LOOT
        && result.action != QuickLootAction::Click
    {
        return malformed();
    }
    if encode_request(&result, raw_handle) != payload {
        return malformed();
    }
    Ok(result)
}

/// Payload of a Rejected Quick Loot command (114, 6253, 6376 or 6377).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum QuickLootRefusal {
    Stale = 1,
    NoBackpack = 2,
    NoRoom = 3,
    Blocked = 4,
    NotSupported = 5,
    Overweight = 6,
    WeightUnknown = 7,
    Rejected = 8,
    Busy = 9,
    Unavailable = 10,
    InvalidRequest = 11,
    PremiumRequired = 12,
}

pub fn encode_quick_loot_refusal(reason: QuickLootRefusal) -> Vec<u8> {
    // Field 1 is a one-byte varint, as all reason codes are below 128.
    vec![0x08, reason as u8]
}

pub fn decode_quick_loot_refusal(payload: &[u8]) -> WireResult<QuickLootRefusal> {
    use QuickLootRefusal as Reason;
    match payload {
        [0x08, 1] => Ok(Reason::Stale),
        [0x08, 2] => Ok(Reason::NoBackpack),
        [0x08, 3] => Ok(Reason::NoRoom),
        [0x08, 4] => Ok(Reason::Blocked),
        [0x08, 5] => Ok(Reason::NotSupported),
        [0x08, 6] => Ok(Reason::Overweight),
        [0x08, 7] => Ok(Reason::WeightUnknown),
        [0x08, 8] => Ok(Reason::Rejected),
        [0x08, 9] => Ok(Reason::Busy),
        [0x08, 10] => Ok(Reason::Unavailable),
        [0x08, 11] => Ok(Reason::InvalidRequest),
        [0x08, 12] => Ok(Reason::PremiumRequired),
        _ => malformed(),
    }
}

pub fn encode_quick_loot_result(result: &QuickLootResult) -> WireResult<Vec<u8>> {
    if result.items.len() > MAX_QUICK_LOOT_RESULTS {
        return Err(QuickLootWireError::LimitExceeded);
    }
    let mut out = Vec::new();
    for item in &result.items {
        let mut row = Vec::new();
        push_message_field(&mut row, 1, &item.item);
        push_nonzero_varint_field(&mut row, 2, u64::from(item.accepted));
        push_message_field(&mut out, 1, &row);
    }
    if let Some(count) = result.committed_corpse_count {
        push_varint_field(&mut out, 2, u64::from(count));
    }
    if out.len() > MAX_QUICK_LOOT_RESULT_BYTES {
        return Err(QuickLootWireError::LimitExceeded);
    }
    Ok(out)
}
pub fn decode_quick_loot_result(payload: &[u8]) -> WireResult<QuickLootResult> {
    if payload.len() > MAX_QUICK_LOOT_RESULT_BYTES {
        return Err(QuickLootWireError::LimitExceeded);
    }
    let mut items = Vec::new();
    let mut committed_corpse_count = None;
    read_fields(payload, |number, wire, input, cursor| {
        if (number, wire) == (2, 0) {
            return set_once(&mut committed_corpse_count, read_uint32(input, cursor)?);
        }
        if (number, wire) != (1, 2) {
            return malformed();
        }
        if items.len() == MAX_QUICK_LOOT_RESULTS {
            return Err(QuickLootWireError::LimitExceeded);
        }
        let row = read_bytes(input, cursor)?;
        let (mut id, mut accepted) = (None, None);
        read_fields(row, |n, w, i, c| match (n, w) {
            (1, 2) => set_once(&mut id, uuid(read_bytes(i, c)?)?),
            (2, 0) => {
                let v = read_uint32(i, c)?;
                if v > 1 {
                    return malformed();
                }
                set_once(&mut accepted, v == 1)
            }
            _ => malformed(),
        })?;
        items.push(QuickLootItemResult {
            item: id.ok_or(QuickLootWireError::Malformed)?,
            accepted: accepted.unwrap_or(false),
        });
        Ok(())
    })?;
    let result = QuickLootResult {
        items,
        committed_corpse_count,
    };
    if encode_quick_loot_result(&result)? != payload {
        return malformed();
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_loot_result_corpse_count_preserves_legacy_bytes() -> WireResult<()> {
        let legacy = b"\x0a\x14\x0a\x10\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x10\x01";
        let mut result = decode_quick_loot_result(legacy)?;
        assert_eq!(result.committed_corpse_count, None);
        assert_eq!(encode_quick_loot_result(&result)?, legacy);

        let mut extended = legacy.to_vec();
        extended.extend_from_slice(&[0x10, 1]);
        result.committed_corpse_count = Some(1);
        assert_eq!(encode_quick_loot_result(&result)?, extended);
        assert_eq!(decode_quick_loot_result(&extended), Ok(result));
        let empty = QuickLootResult {
            items: Vec::new(),
            committed_corpse_count: Some(0),
        };
        assert_eq!(encode_quick_loot_result(&empty)?, [0x10, 0]);
        assert_eq!(decode_quick_loot_result(&[0x10, 0]), Ok(empty));
        Ok(())
    }

    #[test]
    fn quick_loot_filter_snapshot_bounds_and_canonical_refs() -> WireResult<()> {
        let start = u32::MAX - MAX_QUICK_LOOT_FILTER_ITEMS as u32 + 1;
        let refs: BTreeSet<_> = (start..=u32::MAX).collect();
        let mut snapshot = QuickLootFilterSnapshot {
            active_mode: QuickLootFilterMode::Accept,
            skipped_definition_refs: refs.clone(),
            accepted_definition_refs: refs,
        };
        let encoded = encode_quick_loot_filter_snapshot(&snapshot)?;
        assert_eq!(encoded.len(), MAX_QUICK_LOOT_FILTER_SNAPSHOT_BYTES);
        assert_eq!(decode_quick_loot_filter_snapshot(&encoded)?, snapshot);
        snapshot.skipped_definition_refs.insert(1);
        assert_eq!(
            encode_quick_loot_filter_snapshot(&snapshot),
            Err(QuickLootWireError::LimitExceeded)
        );
        for malformed in [
            &[0x12, 1, 1][..],
            &[8, 1, 0x12, 1, 0],
            &[8, 1, 0x12, 2, 1, 1],
            &[8, 1, 0x12, 2, 2, 1],
        ] {
            assert_eq!(
                decode_quick_loot_filter_snapshot(malformed),
                Err(QuickLootWireError::Malformed)
            );
        }
        Ok(())
    }

    #[test]
    fn requests_round_trip_and_reject_ambiguous_shapes() -> WireResult<()> {
        let r = QuickLootRequest {
            action: QuickLootAction::Click,
            corpse: Some([7; 16]),
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: None,
            filter_definition_ref: None,
        };
        let b = encode_quick_loot_request(&r)?;
        assert_eq!(decode_quick_loot_request(&b), Ok(r));
        let mut bad = r;
        bad.fallback_to_main = true;
        assert!(encode_quick_loot_request(&bad).is_err());
        Ok(())
    }
    #[test]
    fn item_click_round_trips_through_session_handle_resolution() -> WireResult<()> {
        let handle = ItemHandle::new(42).ok_or(QuickLootWireError::Malformed)?;
        let item = [7; 16];
        let mut request = QuickLootRequest {
            action: QuickLootAction::Click,
            corpse: None,
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: None,
            filter_definition_ref: None,
        };
        let bytes = encode_quick_loot_view_request(&request, handle)?;
        assert!(decode_quick_loot_request(&bytes).is_err());
        assert!(decode_quick_loot_view_request(&bytes, |_| None).is_err());
        request.corpse = Some(item);
        assert_eq!(
            decode_quick_loot_view_request(&bytes, |reference| (reference == handle)
                .then_some(item)),
            Ok(request)
        );
        let legacy = encode_quick_loot_request(&request)?;
        assert_eq!(decode_quick_loot_request(&legacy), Ok(request));
        Ok(())
    }

    #[test]
    fn target_request_versions_reject_noncanonical_versions_and_uuid_targets() -> WireResult<()> {
        // The last two bytes of this handle match the V2 version field.
        let handle = ItemHandle::new(0x4802).ok_or(QuickLootWireError::Malformed)?;
        let request = QuickLootRequest {
            action: QuickLootAction::Click,
            corpse: Some(encode_target_handle(handle)),
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: None,
            filter_definition_ref: None,
        };
        let v1 = encode_quick_loot_target_request(QuickLootTargetVersion::V1, &request)?;
        let v2 = encode_quick_loot_target_request(QuickLootTargetVersion::V2, &request)?;
        assert_eq!(
            decode_quick_loot_target_request(&v1)?,
            (QuickLootTargetVersion::V1, request)
        );
        assert_eq!(
            decode_quick_loot_target_request(&v2)?,
            (QuickLootTargetVersion::V2, request)
        );
        assert_eq!(v2, [v1.as_slice(), &[0x48, 2]].concat());
        for tail in [&[0x48, 1][..], &[0x48, 3], &[0x48, 2, 0x48, 2]] {
            assert!(decode_quick_loot_target_request(&[v1.as_slice(), tail].concat()).is_err());
        }
        let durable = QuickLootRequest {
            corpse: Some([7; 16]),
            ..request
        };
        assert!(decode_quick_loot_target_request(&encode_quick_loot_request(&durable)?).is_err());
        Ok(())
    }

    #[test]
    fn accepted_and_skipped_round_trip() -> WireResult<()> {
        let r = QuickLootResult {
            items: vec![
                QuickLootItemResult {
                    item: [1; 16],
                    accepted: true,
                },
                QuickLootItemResult {
                    item: [2; 16],
                    accepted: false,
                },
            ],
            committed_corpse_count: None,
        };
        let b = encode_quick_loot_result(&r)?;
        assert_eq!(decode_quick_loot_result(&b), Ok(r));
        Ok(())
    }
    #[test]
    fn maximum_bounded_quick_loot_result_fits_the_wire() -> WireResult<()> {
        let result = QuickLootResult {
            items: vec![
                QuickLootItemResult {
                    item: [1; 16],
                    accepted: true
                };
                MAX_QUICK_LOOT_RESULTS
            ],
            committed_corpse_count: None,
        };
        let encoded = encode_quick_loot_result(&result)?;
        assert!(
            crate::encode_command_result(1, 1, 1, crate::CommandStatus::Accepted, &encoded).is_ok()
        );
        let registry: serde_json::Value =
            serde_json::from_str(crate::PROTOCOL_OTERYN_V1_REGISTRY_JSON)
                .map_err(|_| QuickLootWireError::Malformed)?;
        let command = registry["command_types"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["id"] == COMMAND_TYPE_QUICK_LOOT))
            .ok_or(QuickLootWireError::Malformed)?;
        assert_eq!(
            command["max_result_payload_bytes"],
            MAX_QUICK_LOOT_RESULT_BYTES
        );
        assert_eq!(decode_quick_loot_result(&encoded), Ok(result));
        Ok(())
    }
    #[test]
    fn wire_limits_reject_before_allocating() {
        assert!(decode_quick_loot_request(&[0; MAX_QUICK_LOOT_REQUEST_BYTES + 1]).is_err());
        assert!(decode_quick_loot_result(&vec![0; MAX_QUICK_LOOT_RESULT_BYTES + 1]).is_err());
        let oversized = QuickLootResult {
            items: vec![
                QuickLootItemResult {
                    item: [1; 16],
                    accepted: true
                };
                MAX_QUICK_LOOT_RESULTS + 1
            ],
            committed_corpse_count: None,
        };
        assert!(encode_quick_loot_result(&oversized).is_err());
    }
    #[test]
    fn filter_actions_round_trip_and_reject_missing_definition() -> WireResult<()> {
        for action in [
            QuickLootAction::FilterAdd,
            QuickLootAction::FilterRemove,
            QuickLootAction::FilterClear,
            QuickLootAction::FilterSelect,
        ] {
            let request = QuickLootRequest {
                action,
                corpse: None,
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: Some(QuickLootFilterMode::Skip),
                filter_definition_ref: if matches!(
                    action,
                    QuickLootAction::FilterAdd | QuickLootAction::FilterRemove
                ) {
                    Some(7)
                } else {
                    None
                },
            };
            assert_eq!(
                decode_quick_loot_request(&encode_quick_loot_request(&request)?),
                Ok(request)
            );
            assert!(
                encode_quick_loot_request(&QuickLootRequest {
                    filter_mode: None,
                    ..request
                })
                .is_err()
            );
        }
        Ok(())
    }
}
