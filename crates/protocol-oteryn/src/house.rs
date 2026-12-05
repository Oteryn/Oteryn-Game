//! HOUSE-WIRE-1: strict, bounded management requests. World/House data never grants authority.
use crate::charm_wire::CyclopediaWireError as Error;
use crate::charm_wire::{
    push_message_field as bytes, push_varint_field as scalar, read_bytes, read_varint, set_once,
};

#[path = "house/acl_read.rs"]
mod acl_read;
pub use acl_read::{
    HouseAclRead, HouseAclSelector, HouseAclSnapshot, decode_house_acl_snapshot,
    encode_house_acl_read_query, encode_house_acl_snapshot,
};

pub const CAPABILITY_HOUSE_V1: u32 = 49;
pub const CAPABILITY_GUILDHALL_V1: u32 = 99;
pub const CAPABILITY_HOUSE_GUILD_ACL_V1: u32 = 515;
pub const COMMAND_TYPE_HOUSE_INTENT: u32 = 56;
pub const CAPABILITY_HOUSE_AUCTION_ORDER_V1: u32 = 614;
pub const COMMAND_TYPE_HOUSE_AUCTION_LIST: u32 = 6390;
pub const COMMAND_TYPE_HOUSE_QUERY: u32 = 57;
pub const COMMAND_TYPE_GUILDHALL_LEADERSHIP: u32 = 115;
pub const COMMAND_TYPE_HOUSE_GUILD_ACL: u32 = 6252;
pub const COMMAND_TYPE_HOUSE_ACL_EDITOR_SAVE: u32 = 6468;
pub const MAX_INTENT_BYTES: usize = 4168;
pub const MAX_QUERY_BYTES: usize = 1056;
pub const MAX_RESULT_BYTES: usize = 32768;
pub const MAX_MEMBERS: usize = 200;
const MAX_GUILD_SELECTORS: usize = 100;
const MAX_GUILD_SELECTOR_BYTES: usize = 100;
pub const PAGE_SIZE: usize = 20;
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseAclEditorSave {
    pub editor_id: [u8; 16],
    pub text: String,
}

pub fn encode_house_acl_editor_save(save: &HouseAclEditorSave) -> Result<Vec<u8>> {
    uuid(&save.editor_id)?;
    if save.text.len() > MAX_INTENT_BYTES {
        return Err(Error::LimitExceeded);
    }
    let mut out = Vec::new();
    bytes(&mut out, 1, &save.editor_id);
    bytes(&mut out, 2, save.text.as_bytes());
    Ok(out)
}

pub fn decode_house_acl_editor_save(body: &[u8]) -> Result<HouseAclEditorSave> {
    if body.len() > MAX_INTENT_BYTES + 32 {
        return Err(Error::LimitExceeded);
    }
    let (mut editor_id, mut value, mut cursor) = (None, None, 0);
    while cursor < body.len() {
        match read_varint(body, &mut cursor)? {
            10 => set_once(&mut editor_id, uuid(read_bytes(body, &mut cursor)?)?)?,
            18 => {
                let raw = read_bytes(body, &mut cursor)?;
                if raw.len() > MAX_INTENT_BYTES {
                    return Err(Error::LimitExceeded);
                }
                set_once(
                    &mut value,
                    std::str::from_utf8(raw)
                        .map(str::to_owned)
                        .map_err(|_| Error::Malformed)?,
                )?
            }
            _ => return Err(Error::Malformed),
        }
    }
    let save = HouseAclEditorSave {
        editor_id: editor_id.ok_or(Error::Malformed)?,
        text: value.ok_or(Error::Malformed)?,
    };
    encode_house_acl_editor_save(&save)?;
    Ok(save)
}

pub fn encode_house_acl_editor_save_result(revision: u64) -> Result<Vec<u8>> {
    if revision == 0 {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    scalar(&mut out, 1, revision);
    Ok(out)
}

pub fn decode_house_acl_editor_save_result(body: &[u8]) -> Result<u64> {
    let revision = single(body)?;
    if revision == 0 {
        return Err(Error::Malformed);
    }
    Ok(revision)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuildhallLeadershipIntent {
    pub guild: [u8; 16],
    pub successor: [u8; 16],
    pub expected_revision: u64,
}

pub fn encode_guildhall_leadership(intent: GuildhallLeadershipIntent) -> Result<Vec<u8>> {
    uuid(&intent.guild)?;
    uuid(&intent.successor)?;
    if intent.expected_revision == 0 {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    bytes(&mut out, 1, &intent.guild);
    bytes(&mut out, 2, &intent.successor);
    scalar(&mut out, 3, intent.expected_revision);
    Ok(out)
}

pub fn decode_guildhall_leadership(body: &[u8]) -> Result<GuildhallLeadershipIntent> {
    if body.len() > 64 {
        return Err(Error::LimitExceeded);
    }
    let (mut guild, mut successor, mut revision, mut cursor) = (None, None, None, 0);
    while cursor < body.len() {
        match read_varint(body, &mut cursor)? {
            10 => set_once(&mut guild, uuid(read_bytes(body, &mut cursor)?)?)?,
            18 => set_once(&mut successor, uuid(read_bytes(body, &mut cursor)?)?)?,
            24 => set_once(&mut revision, read_varint(body, &mut cursor)?)?,
            _ => return Err(Error::Malformed),
        }
    }
    let intent = GuildhallLeadershipIntent {
        guild: guild.ok_or(Error::Malformed)?,
        successor: successor.ok_or(Error::Malformed)?,
        expected_revision: revision.ok_or(Error::Malformed)?,
    };
    encode_guildhall_leadership(intent)?;
    Ok(intent)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseIntent {
    pub world: [u8; 16],
    pub house: String,
    pub action: HouseAction,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HouseAction {
    Bid(u64),
    MoveOut(u64),
    CancelMoveOut,
    Acl {
        subowners: bool,
        revision: u64,
        members: Vec<[u8; 16]>,
    },
    Door {
        x: u16,
        y: u16,
        floor: i8,
        revision: u64,
        members: Vec<[u8; 16]>,
        guild_selectors: Option<Vec<String>>,
    },
    GuildAcl {
        subowners: bool,
        revision: u64,
        rules: Vec<String>,
    },
    Kick([u8; 16]),
    Leave,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseQuery {
    pub acl: Option<HouseAclRead>,
    /// Opt-in metadata extension; absent on legacy queries.
    pub details: bool,
    pub world: [u8; 16],
    pub town: String,
    pub cursor: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseSummary {
    pub details: Option<HouseDetails>,
    pub house: String,
    pub kind: HouseKind,
    pub state: u8,
    pub rent: u64,
    pub revision: u64,
    pub acl_revision: u64,
    pub owned: bool,
    pub move_out_ms: Option<u64>,
    pub price: u64,
    pub ends_ms: Option<u64>,
    pub own_maximum: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseDetails {
    pub name: String,
    pub size: u32,
    pub beds: u16,
    pub entrance: (u16, u16, i8),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseKind {
    PrivateHouse = 1,
    Shop = 2,
    Guildhall = 3,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseDisposition {
    Ok = 1,
    Rejected = 2,
    Conflict = 3,
    NotGuildLeader = 4,
    GuildInactive = 5,
    GuildAlreadyHasHall = 6,
    GuildAlreadyBidding = 7,
    InsufficientFunds = 8,
    BalanceLimit = 9,
    StaleLeader = 10,
    NoChange = 11,
    /// The request body or one of its bounded values is invalid.
    InvalidRequest = 12,
    /// The command does not belong to the currently admitted session.
    SessionStale = 13,
    /// The named property is absent or is not currently manageable.
    HouseUnavailable = 14,
    /// The acting character lacks the required owner or subowner role.
    NotHouseOwner = 15,
    /// An ACL entry names no active character in this World.
    CharacterUnavailable = 16,
    /// The requested move-out date is outside the accepted range.
    InvalidMoveOutDate = 17,
    /// The requested tile is not a door of the named property.
    DoorUnavailable = 18,
    /// There is no current move-out notice to cancel.
    NoMoveOutPending = 19,
    /// The ACL list or guild selector is invalid for this operation.
    InvalidAcl = 20,
    /// The property belongs to a different content revision.
    ContentChanged = 21,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HouseResult {
    pub disposition: HouseDisposition,
    pub revision: u64,
}

fn text(value: &[u8]) -> Result<String> {
    if value.is_empty() || value.len() > 512 {
        return Err(Error::LimitExceeded);
    }
    std::str::from_utf8(value)
        .map(str::to_owned)
        .map_err(|_| Error::Malformed)
}
fn uuid(value: &[u8]) -> Result<[u8; 16]> {
    let id: [u8; 16] = value.try_into().map_err(|_| Error::Malformed)?;
    if id[6] >> 4 != 7 || id[8] & 0xc0 != 0x80 {
        return Err(Error::Malformed);
    }
    Ok(id)
}
fn target(body: &[u8]) -> Result<([u8; 16], String)> {
    let (mut world, mut house, mut c) = (None, None, 0);
    while c < body.len() {
        match read_varint(body, &mut c)? {
            10 => set_once(&mut world, uuid(read_bytes(body, &mut c)?)?)?,
            18 => set_once(&mut house, text(read_bytes(body, &mut c)?)?)?,
            _ => return Err(Error::Malformed),
        }
    }
    Ok((
        world.ok_or(Error::Malformed)?,
        house.ok_or(Error::Malformed)?,
    ))
}
fn single(body: &[u8]) -> Result<u64> {
    let mut c = 0;
    if read_varint(body, &mut c)? != 8 {
        return Err(Error::Malformed);
    }
    let n = read_varint(body, &mut c)?;
    if c != body.len() {
        return Err(Error::Malformed);
    }
    Ok(n)
}
fn list(body: &[u8], door: bool) -> Result<HouseAction> {
    list_selected(body, door, false)
}

fn guild_selector(rules: &mut Vec<String>, raw: &[u8]) -> Result<()> {
    if rules.len() >= MAX_GUILD_SELECTORS || raw.len() > MAX_GUILD_SELECTOR_BYTES {
        return Err(Error::LimitExceeded);
    }
    rules.push(text(raw)?);
    Ok(())
}

fn list_selected(body: &[u8], door: bool, allow_guild: bool) -> Result<HouseAction> {
    let (mut c, mut kind, mut revision, mut position) = (0, None, None, None);
    let mut members = Vec::new();
    let mut guild_selectors = None;
    while c < body.len() {
        match read_varint(body, &mut c)? {
            8 if !door => set_once(&mut kind, read_varint(body, &mut c)?)?,
            10 if door => {
                let p = read_bytes(body, &mut c)?;
                let (mut at, mut x, mut y, mut floor) = (0, None, None, None);
                while at < p.len() {
                    let key = read_varint(p, &mut at)?;
                    let n = read_varint(p, &mut at)?;
                    match key {
                        8 => set_once(&mut x, u16::try_from(n).map_err(|_| Error::Malformed)?)?,
                        16 => set_once(&mut y, u16::try_from(n).map_err(|_| Error::Malformed)?)?,
                        24 if n <= 30 => set_once(&mut floor, ((n >> 1) as i8) ^ -((n & 1) as i8))?,
                        _ => return Err(Error::Malformed),
                    }
                }
                let floor = floor.ok_or(Error::Malformed)?;
                if !(0..=15).contains(&floor) {
                    return Err(Error::Malformed);
                }
                set_once(
                    &mut position,
                    (
                        x.ok_or(Error::Malformed)?,
                        y.ok_or(Error::Malformed)?,
                        floor,
                    ),
                )?;
            }
            16 => set_once(&mut revision, read_varint(body, &mut c)?)?,
            26 => {
                if members.len() == MAX_MEMBERS {
                    return Err(Error::LimitExceeded);
                }
                let id = uuid(read_bytes(body, &mut c)?)?;
                if members.contains(&id) {
                    return Err(Error::Malformed);
                }
                members.push(id);
            }
            34 if door && allow_guild => {
                let selectors = read_bytes(body, &mut c)?;
                let mut cursor = 0;
                let mut rules = Vec::new();
                while cursor < selectors.len() {
                    if read_varint(selectors, &mut cursor)? != 10 {
                        return Err(Error::Malformed);
                    }
                    guild_selector(&mut rules, read_bytes(selectors, &mut cursor)?)?;
                }
                set_once(&mut guild_selectors, rules)?;
            }
            _ => return Err(Error::Malformed),
        }
    }
    let revision = revision.ok_or(Error::Malformed)?;
    if door {
        let (x, y, floor) = position.ok_or(Error::Malformed)?;
        Ok(HouseAction::Door {
            x,
            y,
            floor,
            revision,
            members,
            guild_selectors,
        })
    } else {
        let subowners = match kind {
            Some(1) => false,
            Some(2) => true,
            _ => return Err(Error::Malformed),
        };
        Ok(HouseAction::Acl {
            subowners,
            revision,
            members,
        })
    }
}
pub fn decode_house_intent(body: &[u8]) -> Result<HouseIntent> {
    decode_house_intent_selected(body, false)
}

pub fn decode_house_intent_selected(body: &[u8], allow_guild: bool) -> Result<HouseIntent> {
    if body.len() > MAX_INTENT_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut c, mut binding, mut action) = (0, None, None);
    while c < body.len() {
        let key = read_varint(body, &mut c)?;
        let nested = read_bytes(body, &mut c)?;
        if key == 66 {
            set_once(&mut binding, target(nested)?)?;
            continue;
        }
        let value = match key {
            10 => HouseAction::Bid(single(nested)?),
            18 => HouseAction::MoveOut(single(nested)?),
            26 if nested.is_empty() => HouseAction::CancelMoveOut,
            34 => list(nested, false)?,
            42 => list_selected(nested, true, allow_guild)?,
            50 => {
                let mut at = 0;
                if read_varint(nested, &mut at)? != 10 {
                    return Err(Error::Malformed);
                }
                let id = uuid(read_bytes(nested, &mut at)?)?;
                if at != nested.len() {
                    return Err(Error::Malformed);
                }
                HouseAction::Kick(id)
            }
            58 if nested.is_empty() => HouseAction::Leave,
            _ => return Err(Error::Malformed),
        };
        set_once(&mut action, value)?;
    }
    let (world, house) = binding.ok_or(Error::Malformed)?;
    Ok(HouseIntent {
        world,
        house,
        action: action.ok_or(Error::Malformed)?,
    })
}
pub fn encode_house_guild_acl(
    world: [u8; 16],
    house: &str,
    subowners: bool,
    revision: u64,
    rules: &[&str],
) -> Result<Vec<u8>> {
    uuid(&world)?;
    if house.is_empty() || house.len() > 512 || rules.len() > MAX_GUILD_SELECTORS {
        return Err(Error::LimitExceeded);
    }
    let mut binding = Vec::new();
    bytes(&mut binding, 1, &world);
    bytes(&mut binding, 2, house.as_bytes());
    let mut replacement = Vec::new();
    scalar(&mut replacement, 1, 1 + u64::from(subowners));
    scalar(&mut replacement, 2, revision);
    for rule in rules {
        if rule.is_empty() || rule.len() > MAX_GUILD_SELECTOR_BYTES {
            return Err(Error::LimitExceeded);
        }
        bytes(&mut replacement, 3, rule.as_bytes());
    }
    let mut out = Vec::new();
    bytes(&mut out, 8, &binding);
    bytes(&mut out, 4, &replacement);
    if out.len() > MAX_INTENT_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}

/// Command 6252 uses the House target envelope and its own list replacement payload.
pub fn decode_house_guild_acl(body: &[u8]) -> Result<HouseIntent> {
    if body.len() > MAX_INTENT_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut cursor, mut binding, mut action) = (0, None, None);
    while cursor < body.len() {
        let key = read_varint(body, &mut cursor)?;
        let nested = read_bytes(body, &mut cursor)?;
        if key == 66 {
            set_once(&mut binding, target(nested)?)?;
        } else if key == 34 {
            let (mut cursor, mut kind, mut revision) = (0, None, None);
            let mut rules = Vec::new();
            while cursor < nested.len() {
                match read_varint(nested, &mut cursor)? {
                    8 => set_once(&mut kind, read_varint(nested, &mut cursor)?)?,
                    16 => set_once(&mut revision, read_varint(nested, &mut cursor)?)?,
                    26 => guild_selector(&mut rules, read_bytes(nested, &mut cursor)?)?,
                    _ => return Err(Error::Malformed),
                }
            }
            let subowners = match kind {
                Some(1) => false,
                Some(2) => true,
                _ => return Err(Error::Malformed),
            };
            set_once(
                &mut action,
                HouseAction::GuildAcl {
                    subowners,
                    revision: revision.ok_or(Error::Malformed)?,
                    rules,
                },
            )?;
        } else {
            return Err(Error::Malformed);
        }
    }
    let (world, house) = binding.ok_or(Error::Malformed)?;
    Ok(HouseIntent {
        world,
        house,
        action: action.ok_or(Error::Malformed)?,
    })
}

pub fn decode_house_query(body: &[u8]) -> Result<HouseQuery> {
    if body.len() > MAX_QUERY_BYTES {
        return Err(Error::LimitExceeded);
    }
    let (mut c, mut world, mut town, mut cursor, mut acl) = (0, None, None, None, None);
    let mut details = None;
    while c < body.len() {
        match read_varint(body, &mut c)? {
            10 => set_once(&mut world, uuid(read_bytes(body, &mut c)?)?)?,
            18 => set_once(&mut town, text(read_bytes(body, &mut c)?)?)?,
            32 => set_once(
                &mut details,
                match read_varint(body, &mut c)? {
                    1 => true,
                    _ => return Err(Error::Malformed),
                },
            )?,
            26 => {
                let raw = read_bytes(body, &mut c)?;
                set_once(
                    &mut cursor,
                    if raw.is_empty() {
                        None
                    } else {
                        Some(text(raw)?)
                    },
                )?;
            }
            42 => set_once(&mut acl, acl_read::decode_read(read_bytes(body, &mut c)?)?)?,
            _ => return Err(Error::Malformed),
        }
    }
    let town = town.ok_or(Error::Malformed)?;
    if !town
        .strip_prefix("oteryn:content.area.city.")
        .is_some_and(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
    {
        return Err(Error::Malformed);
    }
    let cursor = cursor.flatten();
    if acl.is_some() && cursor.is_some() {
        return Err(Error::Malformed);
    }
    Ok(HouseQuery {
        acl,
        details: details.unwrap_or(false),
        world: world.ok_or(Error::Malformed)?,
        town,
        cursor,
    })
}
/// A terminal, known result; ambiguous commits disconnect and are retried by CommandRef.
pub fn encode_house_result(disposition: HouseDisposition, revision: u64) -> Vec<u8> {
    let mut out = Vec::new();
    scalar(&mut out, 1, disposition as u64);
    scalar(&mut out, 2, revision);
    out
}
pub fn decode_house_result(body: &[u8]) -> Result<HouseResult> {
    let (mut disposition, mut revision, mut cursor) = (None, None, 0);
    while cursor < body.len() {
        match read_varint(body, &mut cursor)? {
            8 => set_once(&mut disposition, read_varint(body, &mut cursor)?)?,
            16 => set_once(&mut revision, read_varint(body, &mut cursor)?)?,
            _ => return Err(Error::Malformed),
        }
    }
    let disposition = match disposition.ok_or(Error::Malformed)? {
        1 => HouseDisposition::Ok,
        2 => HouseDisposition::Rejected,
        3 => HouseDisposition::Conflict,
        4 => HouseDisposition::NotGuildLeader,
        5 => HouseDisposition::GuildInactive,
        6 => HouseDisposition::GuildAlreadyHasHall,
        7 => HouseDisposition::GuildAlreadyBidding,
        8 => HouseDisposition::InsufficientFunds,
        9 => HouseDisposition::BalanceLimit,
        10 => HouseDisposition::StaleLeader,
        11 => HouseDisposition::NoChange,
        12 => HouseDisposition::InvalidRequest,
        13 => HouseDisposition::SessionStale,
        14 => HouseDisposition::HouseUnavailable,
        15 => HouseDisposition::NotHouseOwner,
        16 => HouseDisposition::CharacterUnavailable,
        17 => HouseDisposition::InvalidMoveOutDate,
        18 => HouseDisposition::DoorUnavailable,
        19 => HouseDisposition::NoMoveOutPending,
        20 => HouseDisposition::InvalidAcl,
        21 => HouseDisposition::ContentChanged,
        _ => return Err(Error::Malformed),
    };
    Ok(HouseResult {
        disposition,
        revision: revision.ok_or(Error::Malformed)?,
    })
}
pub fn encode_house_page(
    rows: &[HouseSummary],
    cursor: Option<&str>,
    include_kind: bool,
) -> Result<Vec<u8>> {
    if rows.len() > PAGE_SIZE {
        return Err(Error::LimitExceeded);
    }
    let mut out = Vec::new();
    scalar(&mut out, 1, HouseDisposition::Ok as u64);
    for row in rows {
        if row.house.len() > 512 || !(1..=6).contains(&row.state) {
            return Err(Error::Malformed);
        }
        let mut b = Vec::new();
        bytes(&mut b, 1, row.house.as_bytes());
        if include_kind {
            scalar(&mut b, 11, row.kind as u64);
        }
        scalar(&mut b, 2, row.state.into());
        scalar(&mut b, 3, row.rent);
        scalar(&mut b, 4, row.revision);
        scalar(&mut b, 5, u64::from(row.owned));
        scalar(&mut b, 10, row.acl_revision);
        if let Some(due) = row.move_out_ms {
            scalar(&mut b, 6, due);
        }
        scalar(&mut b, 7, row.price);
        if let Some(end) = row.ends_ms {
            scalar(&mut b, 8, end);
        }
        if let Some(maximum) = row.own_maximum {
            scalar(&mut b, 9, maximum);
        }
        if let Some(details) = &row.details {
            text(details.name.as_bytes())?;
            if details.size == 0 || !(0..=15).contains(&details.entrance.2) {
                return Err(Error::Malformed);
            }
            bytes(&mut b, 12, details.name.as_bytes());
            scalar(&mut b, 13, details.size.into());
            scalar(&mut b, 14, details.beds.into());
            scalar(&mut b, 15, details.entrance.0.into());
            scalar(&mut b, 16, details.entrance.1.into());
            let floor = i64::from(details.entrance.2);
            scalar(&mut b, 17, ((floor << 1) ^ (floor >> 63)) as u64);
        }
        bytes(&mut out, 3, &b);
    }
    if let Some(cursor) = cursor {
        if cursor.len() > 512 {
            return Err(Error::LimitExceeded);
        }
        bytes(&mut out, 4, cursor.as_bytes());
    }
    if out.len() > MAX_RESULT_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}
#[cfg(test)]
#[path = "house_tests.rs"]
mod tests;
