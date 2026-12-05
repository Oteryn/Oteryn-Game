//! PLAYER-TRADE0: whole direct-backpack leaf offers; no durable identity is exposed.
use crate::charm_wire::{
    CyclopediaWireError as Error, push_message_field, push_varint_field, read_bytes, read_varint,
    set_once,
};
use crate::world_spatial_entities::EntityRef;

pub const CAPABILITY_PLAYER_TRADE_V1: u32 = 60;
pub const CAPABILITY_PLAYER_TRADE_ARTWORK_V1: u32 = 590;
pub const COMMAND_TYPE_PLAYER_TRADE_INTENT: u32 = 78;
pub const STATE_DOMAIN_PLAYER_TRADE: u32 = 26;
pub const MAX_INTENT_BYTES: usize = 64;
pub const MAX_STATE_BYTES: usize = 4608;
pub const MAX_CONTENTS_ITEMS: usize = 100;
pub const MAX_CONTENTS_STATE_BYTES: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentsItem {
    pub item: Offer,
    pub parent: Option<u8>,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Offer {
        partner: EntityRef,
        item: u64,
    },
    Accept {
        trade_id: [u8; 16],
    },
    Cancel,
    /// A read of one of the two offered leaves, never a transferable item handle.
    Look {
        trade_id: [u8; 16],
        counter_offer: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ResultCode {
    Offered = 1,
    Accepted,
    Completed,
    Cancelled,
    TooFar,
    NotTradeable,
    PartnerBusy,
    NoRoom,
    NoBackpack,
    Stale,
    NotSupported,
    Rejected,
}
impl ResultCode {
    pub fn payload(self) -> Vec<u8> {
        vec![8, self as u8]
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Cancelled | Self::Stale => "Trade cancelled.",
            Self::TooFar => "Move closer to your trade partner.",
            Self::NotTradeable => "This item cannot be traded.",
            Self::PartnerBusy => "This player is already trading.",
            Self::NoRoom => "You do not have enough room to carry this object.",
            Self::NoBackpack => "You need a backpack to trade.",
            Self::NotSupported | Self::Rejected => "Sorry, not possible.",
            Self::Offered | Self::Accepted | Self::Completed => "",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub definition: u32,
    pub count: u32,
    pub sub_type: u32,
    pub appearance_id: Option<std::num::NonZeroU16>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub contents: [Vec<ContentsItem>; 2],
    pub trade_id: Option<[u8; 16]>,
    pub partner: Option<EntityRef>,
    pub own: Option<Offer>,
    pub counter: Option<Offer>,
    pub accepted: [bool; 2],
    /// 1 OFFERED, 2 READY, 3 TRANSFERRING, 4 CLOSED.
    pub phase: u8,
    /// 0 open, 1 COMPLETED, 2 CANCELLED, 3 NO_ROOM, 4 STALE, 5 REJECTED.
    pub reason: u8,
    pub message: String,
    pub look: String,
}
impl Default for State {
    fn default() -> Self {
        Self {
            contents: Default::default(),
            trade_id: None,
            partner: None,
            own: None,
            counter: None,
            accepted: [false; 2],
            phase: 4,
            reason: 2,
            message: String::new(),
            look: String::new(),
        }
    }
}
fn id(bytes: &[u8]) -> Result<[u8; 16], Error> {
    let id: [u8; 16] = bytes.try_into().map_err(|_| Error::Malformed)?;
    if id == [0; 16] {
        return Err(Error::Malformed);
    }
    Ok(id)
}
fn entity(e: EntityRef) -> Result<Vec<u8>, Error> {
    id(&e.identity)?;
    if e.generation == 0 {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    push_message_field(&mut out, 1, &e.identity);
    push_varint_field(&mut out, 2, e.generation);
    Ok(out)
}
fn read_entity(bytes: &[u8]) -> Result<EntityRef, Error> {
    let (mut identity, mut generation) = (None, None);
    let mut at = 0;
    while at < bytes.len() {
        match read_varint(bytes, &mut at)? {
            10 => set_once(&mut identity, id(read_bytes(bytes, &mut at)?)?)?,
            16 => set_once(&mut generation, read_varint(bytes, &mut at)?)?,
            _ => return Err(Error::Malformed),
        }
    }
    let e = EntityRef {
        identity: identity.ok_or(Error::Malformed)?,
        generation: generation.ok_or(Error::Malformed)?,
    };
    entity(e)?;
    Ok(e)
}
pub fn encode_intent(intent: Intent) -> Result<Vec<u8>, Error> {
    let mut inner = Vec::new();
    let field = match intent {
        Intent::Offer { partner, item } => {
            if item == 0 {
                return Err(Error::Malformed);
            }
            push_message_field(&mut inner, 1, &entity(partner)?);
            push_varint_field(&mut inner, 2, item);
            1
        }
        Intent::Accept { trade_id } => {
            id(&trade_id)?;
            inner.extend_from_slice(&trade_id);
            2
        }
        Intent::Cancel => 3,
        Intent::Look {
            trade_id,
            counter_offer,
        } => {
            id(&trade_id)?;
            push_message_field(&mut inner, 1, &trade_id);
            push_varint_field(&mut inner, 2, u64::from(counter_offer));
            4
        }
    };
    let mut out = Vec::new();
    push_message_field(&mut out, field, &inner);
    Ok(out)
}
pub fn decode_intent(bytes: &[u8]) -> Result<Intent, Error> {
    if bytes.len() > MAX_INTENT_BYTES {
        return Err(Error::LimitExceeded);
    }
    let mut at = 0;
    let tag = read_varint(bytes, &mut at)?;
    let inner = read_bytes(bytes, &mut at)?;
    if at != bytes.len() {
        return Err(Error::Malformed);
    }
    let intent = match tag {
        18 => Intent::Accept {
            trade_id: id(inner)?,
        },
        26 if inner.is_empty() => Intent::Cancel,
        10 | 34 => {
            let (mut body, mut number) = (None, None);
            let mut at = 0;
            while at < inner.len() {
                match read_varint(inner, &mut at)? {
                    10 => set_once(&mut body, read_bytes(inner, &mut at)?)?,
                    16 => set_once(&mut number, read_varint(inner, &mut at)?)?,
                    _ => return Err(Error::Malformed),
                }
            }
            let body = body.ok_or(Error::Malformed)?;
            if tag == 10 {
                Intent::Offer {
                    partner: read_entity(body)?,
                    item: number.ok_or(Error::Malformed)?,
                }
            } else {
                Intent::Look {
                    trade_id: id(body)?,
                    counter_offer: boolean(number.unwrap_or_default())?,
                }
            }
        }
        _ => return Err(Error::Malformed),
    };
    encode_intent(intent)?;
    Ok(intent)
}
fn offer(value: Offer, artwork: bool) -> Result<Vec<u8>, Error> {
    if value.definition == 0 || value.count == 0 || value.count > 100 {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    for (field, n) in [(1, value.definition), (2, value.count), (3, value.sub_type)] {
        push_varint_field(&mut out, field, n.into());
    }
    if let Some(id) = value.appearance_id.filter(|_| artwork) {
        push_varint_field(&mut out, 4, u64::from(id.get()));
    }
    Ok(out)
}
pub fn encode_state(state: &State) -> Result<Vec<u8>, Error> {
    encode_state_for(state, false)
}

/// Capability 501 adds the complete frozen contents on each disclosed side.
pub fn encode_state_for(state: &State, details: bool) -> Result<Vec<u8>, Error> {
    encode_state_negotiated(state, details, false)
}

pub fn encode_state_negotiated(
    state: &State,
    details: bool,
    artwork: bool,
) -> Result<Vec<u8>, Error> {
    if !(1..=4).contains(&state.phase)
        || state.reason > 5
        || (state.phase == 4) != (state.reason != 0)
        || (state.phase != 4 && state.partner.is_none())
        || (matches!(state.phase, 2 | 3)
            && (state.trade_id.is_none() || state.own.is_none() || state.counter.is_none()))
        || (state.counter.is_some() && state.own.is_none() && state.phase != 1)
        || state.message.len() > 256
        || state.look.len() > 4096
    {
        return Err(Error::Malformed);
    }
    let mut out = Vec::new();
    if let Some(value) = state.trade_id {
        id(&value)?;
        push_message_field(&mut out, 1, &value);
    }
    if let Some(value) = state.partner {
        push_message_field(&mut out, 2, &entity(value)?);
    }
    if let Some(value) = state.own {
        push_message_field(&mut out, 3, &offer(value, artwork)?);
    }
    if let Some(value) = state.counter {
        push_message_field(&mut out, 4, &offer(value, artwork)?);
    }
    for (field, value) in [
        (5, u64::from(state.accepted[0])),
        (6, u64::from(state.accepted[1])),
        (7, state.phase.into()),
        (8, state.reason.into()),
    ] {
        push_varint_field(&mut out, field, value);
    }
    push_message_field(&mut out, 9, state.message.as_bytes());
    push_message_field(&mut out, 10, state.look.as_bytes());
    if details {
        for (side, tree) in state.contents.iter().enumerate() {
            check_contents(tree, if side == 0 { state.own } else { state.counter })?;
            for node in tree {
                let mut body = Vec::new();
                push_message_field(&mut body, 1, &offer(node.item, artwork)?);
                push_varint_field(
                    &mut body,
                    2,
                    node.parent.map_or(0, |parent| u64::from(parent) + 1),
                );
                push_message_field(&mut body, 3, node.name.as_bytes());
                push_message_field(&mut out, 11 + side as u64, &body);
            }
        }
    }
    if out.len()
        > if details {
            MAX_CONTENTS_STATE_BYTES
        } else {
            MAX_STATE_BYTES
        }
    {
        return Err(Error::LimitExceeded);
    }
    Ok(out)
}
/// Decodes the server-owned player-trade projection.
pub fn decode_state(bytes: &[u8]) -> Result<State, Error> {
    decode_state_for(bytes, false)
}

/// Decode only the tree extension negotiated for this session.
pub fn decode_state_for(bytes: &[u8], details: bool) -> Result<State, Error> {
    decode_state_negotiated(bytes, details, false)
}

pub fn decode_state_negotiated(bytes: &[u8], details: bool, artwork: bool) -> Result<State, Error> {
    let mut contents: [Vec<ContentsItem>; 2] = Default::default();
    if bytes.len()
        > if details {
            MAX_CONTENTS_STATE_BYTES
        } else {
            MAX_STATE_BYTES
        }
    {
        return Err(Error::LimitExceeded);
    }
    let (mut trade_id, mut partner, mut own, mut counter) = (None, None, None, None);
    let (mut accepted_own, mut accepted_counter, mut phase, mut reason) = (None, None, None, None);
    let (mut message, mut look) = (None, None);
    let mut at = 0;
    while at < bytes.len() {
        match read_varint(bytes, &mut at)? {
            10 => set_once(&mut trade_id, id(read_bytes(bytes, &mut at)?)?)?,
            18 => set_once(&mut partner, read_entity(read_bytes(bytes, &mut at)?)?)?,
            26 => set_once(&mut own, read_offer(read_bytes(bytes, &mut at)?, artwork)?)?,
            34 => set_once(
                &mut counter,
                read_offer(read_bytes(bytes, &mut at)?, artwork)?,
            )?,
            40 => set_once(&mut accepted_own, boolean(read_varint(bytes, &mut at)?)?)?,
            48 => set_once(
                &mut accepted_counter,
                boolean(read_varint(bytes, &mut at)?)?,
            )?,
            56 => set_once(
                &mut phase,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            64 => set_once(
                &mut reason,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            74 => set_once(&mut message, text(read_bytes(bytes, &mut at)?, 256)?)?,
            82 => set_once(&mut look, text(read_bytes(bytes, &mut at)?, 4096)?)?,
            tag @ (90 | 98) if details => {
                let tree = &mut contents[usize::from(tag == 98)];
                if tree.len() == MAX_CONTENTS_ITEMS {
                    return Err(Error::LimitExceeded);
                }
                tree.push(read_contents_item(read_bytes(bytes, &mut at)?, artwork)?);
            }
            _ => return Err(Error::Malformed),
        }
    }
    let state = State {
        contents,
        trade_id,
        partner,
        own,
        counter,
        accepted: [
            accepted_own.unwrap_or_default(),
            accepted_counter.unwrap_or_default(),
        ],
        phase: phase.ok_or(Error::Malformed)?,
        reason: reason.unwrap_or_default(),
        message: message.unwrap_or_default(),
        look: look.unwrap_or_default(),
    };
    encode_state_negotiated(&state, details, artwork)?;
    Ok(state)
}

fn boolean(value: u64) -> Result<bool, Error> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::Malformed),
    }
}

fn text(bytes: &[u8], limit: usize) -> Result<String, Error> {
    if bytes.len() > limit {
        return Err(Error::LimitExceeded);
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| Error::Malformed)
}

fn read_offer(bytes: &[u8], artwork: bool) -> Result<Offer, Error> {
    let (mut definition, mut count, mut sub_type, mut appearance_id) = (None, None, None, None);
    let mut at = 0;
    while at < bytes.len() {
        let slot = match read_varint(bytes, &mut at)? {
            8 => &mut definition,
            16 => &mut count,
            24 => &mut sub_type,
            32 if artwork => &mut appearance_id,
            _ => return Err(Error::Malformed),
        };
        set_once(
            slot,
            u32::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
        )?;
    }
    let value = Offer {
        definition: definition.ok_or(Error::Malformed)?,
        count: count.ok_or(Error::Malformed)?,
        sub_type: sub_type.unwrap_or_default(),
        appearance_id: appearance_id
            .map(|id| {
                u16::try_from(id)
                    .ok()
                    .and_then(std::num::NonZeroU16::new)
                    .ok_or(Error::Malformed)
            })
            .transpose()?,
    };
    offer(value, artwork)?;
    Ok(value)
}

/// Decodes the command receipt emitted by the server.
pub fn decode_result(bytes: &[u8]) -> Result<ResultCode, Error> {
    if bytes.len() != 2 || bytes[0] != 8 {
        return Err(Error::Malformed);
    }
    match bytes[1] {
        1 => Ok(ResultCode::Offered),
        2 => Ok(ResultCode::Accepted),
        3 => Ok(ResultCode::Completed),
        4 => Ok(ResultCode::Cancelled),
        5 => Ok(ResultCode::TooFar),
        6 => Ok(ResultCode::NotTradeable),
        7 => Ok(ResultCode::PartnerBusy),
        8 => Ok(ResultCode::NoRoom),
        9 => Ok(ResultCode::NoBackpack),
        10 => Ok(ResultCode::Stale),
        11 => Ok(ResultCode::NotSupported),
        12 => Ok(ResultCode::Rejected),
        _ => Err(Error::Malformed),
    }
}
#[cfg(test)]
#[path = "player_trade_tests.rs"]
mod tests;

fn check_contents(tree: &[ContentsItem], root: Option<Offer>) -> Result<(), Error> {
    if tree.is_empty() {
        return Ok(());
    }
    if tree.len() > MAX_CONTENTS_ITEMS || Some(tree[0].item) != root {
        return Err(Error::Malformed);
    }
    let mut depths = Vec::with_capacity(tree.len());
    for (index, node) in tree.iter().enumerate() {
        if node.name.is_empty()
            || node.name.len() > 128
            || node.name.contains('\0')
            || if index == 0 {
                node.parent.is_some()
            } else {
                node.parent
                    .is_none_or(|parent| usize::from(parent) >= index)
            }
        {
            return Err(Error::Malformed);
        }
        let depth = node
            .parent
            .map_or(0, |parent| depths[usize::from(parent)] + 1);
        if depth > 8 {
            return Err(Error::Malformed);
        }
        depths.push(depth);
    }
    Ok(())
}
fn read_contents_item(bytes: &[u8], artwork: bool) -> Result<ContentsItem, Error> {
    let (mut item, mut parent, mut name) = (None, None, None);
    let mut at = 0;
    while at < bytes.len() {
        match read_varint(bytes, &mut at)? {
            10 => set_once(&mut item, read_offer(read_bytes(bytes, &mut at)?, artwork)?)?,
            16 => set_once(
                &mut parent,
                u8::try_from(read_varint(bytes, &mut at)?).map_err(|_| Error::Malformed)?,
            )?,
            26 => set_once(&mut name, text(read_bytes(bytes, &mut at)?, 128)?)?,
            _ => return Err(Error::Malformed),
        }
    }
    Ok(ContentsItem {
        item: item.ok_or(Error::Malformed)?,
        parent: parent.unwrap_or_default().checked_sub(1),
        name: name.ok_or(Error::Malformed)?,
    })
}
