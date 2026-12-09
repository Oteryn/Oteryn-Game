//! NPC-TRADE-SELLALL-1 shop look and sell-all over an open NPC trade window.
//!
//! Schema: `docs/contracts/protocol-oteryn/v1/npc_shop_v1.proto`. Capability 81 `NPC_SHOP_V1`
//! requires capability 3 `NPC_SERVICE_V1` and gates command type 97 `NPC_SHOP`. The intent names
//! one offer of the window the server projected, exactly as `NpcTradeIntentV1` does, and one
//! action: LOOK answers the offer item's server description and changes no state; SELL_ALL sells
//! every carried stack of the offer item under the sell rules of command 8, in one trade.
//!
//! Decoding is strict and encoding refuses the same values: a zero or unknown enum, a zero NPC
//! generation, an offer index at or above `MAX_OFFERS`, unknown or repeated fields, and any byte
//! size over its bound fail closed. A result carries the look text or the sold count and gold
//! only with `OK`, and never both.

use crate::charm_wire::{
    WireResult, push_message_field, push_nonzero_varint_field, push_varint_field, read_bytes,
    read_uint32, read_varint, set_once,
};
pub use crate::npc_service::NpcServiceWireError as NpcShopWireError;
use crate::npc_service::{
    NpcIntentDisposition, NpcTradeSide, check_offer_index, check_size, decode_npc, encode_npc,
    malformed, read_fields,
};
use crate::world_spatial_entities::EntityRef;

/// Registered capability `NPC_SHOP_V1`: command type 97, no state domain; requires capability 3.
pub const CAPABILITY_NPC_SHOP_V1: u32 = 81;
pub const CAPABILITY_NPC_SHOP_OPTIONS_V1: u32 = 589;
pub const COMMAND_TYPE_NPC_SHOP: u32 = 97;
/// SELLALL1-RL-01: the item stacks one sell-all burns (the backpack entry ceiling).
pub const MAX_SELL_ALL_STACKS: usize = 20;
/// SELLALL1-RL-02: the units one sell-all sells (20 stacks of the coin stack maximum).
pub const MAX_SELL_ALL_UNITS: u32 = 2_000;
/// SELLALL1-RL-03: the largest authored hireling sell offer (item 43963).
/// The durable hireling payout checks this wire bound against the offer catalogue.
pub const MAX_SELL_ALL_GOLD_UNITS: u64 = 5_400_000;
/// The NPC field (2 + 29), revision (11), index (3), side (2), action (2) and price (6).
pub const MAX_NPC_SHOP_INTENT_BYTES: usize = 2 + 29 + 11 + 3 + 2 + 2 + 6;
pub const MAX_NPC_SHOP_INTENT_OPTIONS_BYTES: usize = MAX_NPC_SHOP_INTENT_BYTES + 2;
/// The NPC shop look text in UTF-8 bytes. It keeps the original D1143 look bound and does not
/// follow `MAX_ITEM_LOOK_TEXT_BYTES`, which LOOKBOOK-1 raised for spellbook dialogs only.
pub const MAX_NPC_SHOP_LOOK_TEXT_BYTES: usize = 512;
/// SELLALL1-RL-04: the registered result ceiling. The look text and sale fields are
/// mutually exclusive, so the four-byte gold varint still fits within this ceiling.
pub const MAX_NPC_SHOP_RESULT_BYTES: usize = 524;

/// `NpcShopAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcShopAction {
    Look = 1,
    SellAll = 2,
}

impl NpcShopAction {
    fn from_wire(value: u32) -> WireResult<Self> {
        match value {
            1 => Ok(Self::Look),
            2 => Ok(Self::SellAll),
            _ => malformed(),
        }
    }
}

/// `NpcShopIntentV1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcShopIntent {
    pub npc_actor: EntityRef,
    pub catalogue_revision: u64,
    /// Below `MAX_OFFERS`.
    pub offer_index: u32,
    pub side: NpcTradeSide,
    pub action: NpcShopAction,
    pub expected_unit_price: u32,
}

/// `NpcShopResultV1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcShopResult {
    pub disposition: NpcIntentDisposition,
    /// The look text of an `OK` LOOK; empty otherwise.
    pub look_text: String,
    /// The units an `OK` SELL_ALL sold; zero otherwise.
    pub sold_units: u32,
    /// The gold an `OK` SELL_ALL paid, `sold_units` times the unit price; zero otherwise.
    pub total_gold_units: u64,
}

impl NpcShopResult {
    /// A refusal: the disposition alone.
    pub fn refused(disposition: NpcIntentDisposition) -> Self {
        Self {
            disposition,
            look_text: String::new(),
            sold_units: 0,
            total_gold_units: 0,
        }
    }
}

fn check_intent(intent: &NpcShopIntent) -> WireResult<()> {
    if intent.npc_actor.generation == 0 {
        return malformed();
    }
    check_offer_index(intent.offer_index)
}

/// Encodes an `NpcShopIntentV1` (the client side).
pub fn encode_npc_shop_intent(intent: &NpcShopIntent) -> WireResult<Vec<u8>> {
    encode_npc_shop_intent_for(intent, false)
}

pub fn encode_npc_shop_intent_for(
    intent: &NpcShopIntent,
    include_equipped: bool,
) -> WireResult<Vec<u8>> {
    check_intent(intent)?;
    let mut output = Vec::with_capacity(MAX_NPC_SHOP_INTENT_OPTIONS_BYTES);
    encode_npc(&mut output, 1, &intent.npc_actor)?;
    push_nonzero_varint_field(&mut output, 2, intent.catalogue_revision);
    push_nonzero_varint_field(&mut output, 3, u64::from(intent.offer_index));
    push_varint_field(&mut output, 4, intent.side as u64);
    push_varint_field(&mut output, 5, intent.action as u64);
    push_nonzero_varint_field(&mut output, 6, u64::from(intent.expected_unit_price));
    if include_equipped {
        if intent.side != NpcTradeSide::Sell || intent.action != NpcShopAction::SellAll {
            return malformed();
        }
        push_varint_field(&mut output, 7, 1);
    }
    Ok(output)
}

/// Decodes an `NpcShopIntentV1`; the server answers `REJECTED` to any error.
pub fn decode_npc_shop_intent(payload: &[u8]) -> WireResult<NpcShopIntent> {
    decode_npc_shop_intent_for(payload, false).map(|(intent, _)| intent)
}

pub fn decode_npc_shop_intent_for(
    payload: &[u8],
    options: bool,
) -> WireResult<(NpcShopIntent, bool)> {
    check_size(
        payload,
        MAX_NPC_SHOP_INTENT_BYTES + 2 * usize::from(options),
    )?;
    let mut option = None;
    let (mut npc, mut revision, mut index) = (None, None, None);
    let (mut side, mut action, mut price) = (None, None, None);
    read_fields(payload, |number, wire, input, cursor| {
        match (number, wire) {
            (1, 2) => set_once(&mut npc, decode_npc(read_bytes(input, cursor)?)?),
            (2, 0) => set_once(&mut revision, read_varint(input, cursor)?),
            (3, 0) => set_once(&mut index, read_uint32(input, cursor)?),
            (4, 0) => set_once(
                &mut side,
                NpcTradeSide::from_wire(read_uint32(input, cursor)?)?,
            ),
            (5, 0) => set_once(
                &mut action,
                NpcShopAction::from_wire(read_uint32(input, cursor)?)?,
            ),
            (6, 0) => set_once(&mut price, read_uint32(input, cursor)?),
            (7, 0) if options && input.get(*cursor) == Some(&1) => {
                *cursor += 1;
                set_once(&mut option, ())
            }
            _ => malformed(),
        }
    })?;
    let intent = NpcShopIntent {
        npc_actor: npc.ok_or(NpcShopWireError::Malformed)?,
        catalogue_revision: revision.unwrap_or(0),
        offer_index: index.unwrap_or(0),
        side: side.ok_or(NpcShopWireError::Malformed)?,
        action: action.ok_or(NpcShopWireError::Malformed)?,
        expected_unit_price: price.unwrap_or(0),
    };
    check_intent(&intent)?;
    if option.is_some()
        && (intent.side != NpcTradeSide::Sell || intent.action != NpcShopAction::SellAll)
    {
        return malformed();
    }
    Ok((intent, option.is_some()))
}

fn check_result(result: &NpcShopResult) -> WireResult<()> {
    if result.look_text.len() > MAX_NPC_SHOP_LOOK_TEXT_BYTES
        || result.sold_units > MAX_SELL_ALL_UNITS
        || result.total_gold_units > MAX_SELL_ALL_GOLD_UNITS
    {
        return Err(NpcShopWireError::LimitExceeded);
    }
    let look = !result.look_text.is_empty();
    let sold = result.sold_units != 0;
    let valid = (sold == (result.total_gold_units != 0))
        && match result.disposition {
            NpcIntentDisposition::Ok => look != sold,
            _ => !look && !sold,
        };
    if !valid {
        return malformed();
    }
    Ok(())
}

/// Encodes an `NpcShopResultV1` (the server side).
pub fn encode_npc_shop_result(result: &NpcShopResult) -> WireResult<Vec<u8>> {
    check_result(result)?;
    let mut output = Vec::with_capacity(MAX_NPC_SHOP_RESULT_BYTES);
    push_varint_field(&mut output, 1, result.disposition as u64);
    if !result.look_text.is_empty() {
        push_message_field(&mut output, 2, result.look_text.as_bytes());
    }
    push_nonzero_varint_field(&mut output, 3, u64::from(result.sold_units));
    push_nonzero_varint_field(&mut output, 4, result.total_gold_units);
    Ok(output)
}

/// Decodes an `NpcShopResultV1` (the client side).
pub fn decode_npc_shop_result(payload: &[u8]) -> WireResult<NpcShopResult> {
    check_size(payload, MAX_NPC_SHOP_RESULT_BYTES)?;
    let (mut disposition, mut text, mut units, mut gold) = (None, None, None, None);
    read_fields(payload, |number, wire, input, cursor| {
        match (number, wire) {
            (1, 0) => {
                let value = read_uint32(input, cursor)?;
                let found = NpcIntentDisposition::ALL
                    .into_iter()
                    .find(|disposition| *disposition as u32 == value)
                    .ok_or(NpcShopWireError::Malformed)?;
                set_once(&mut disposition, found)
            }
            (2, 2) => {
                let bytes = read_bytes(input, cursor)?;
                if bytes.len() > MAX_NPC_SHOP_LOOK_TEXT_BYTES {
                    return Err(NpcShopWireError::LimitExceeded);
                }
                let text_value =
                    std::str::from_utf8(bytes).map_err(|_| NpcShopWireError::Malformed)?;
                set_once(&mut text, text_value.to_owned())
            }
            (3, 0) => set_once(&mut units, read_uint32(input, cursor)?),
            (4, 0) => set_once(&mut gold, read_varint(input, cursor)?),
            _ => malformed(),
        }
    })?;
    let result = NpcShopResult {
        disposition: disposition.ok_or(NpcShopWireError::Malformed)?,
        look_text: text.unwrap_or_default(),
        sold_units: units.unwrap_or(0),
        total_gold_units: gold.unwrap_or(0),
    };
    // An explicitly encoded empty text or zero is a second encoding of the default.
    if encode_npc_shop_result(&result)? != payload {
        return malformed();
    }
    Ok(result)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
#[path = "npc_shop_tests.rs"]
mod tests;

pub const CAPABILITY_NPC_SHOP_RECEIPT_V1: u32 = 745;

// A leading zero is an invalid protobuf key for the original intent.
pub const SHOP_RECEIPT_QUERY_TAG: u8 = 0;

pub fn encode_receipt_query(key: crate::command_receipt::ReceiptKey) -> [u8; 25] {
    key.encode(SHOP_RECEIPT_QUERY_TAG)
}

pub fn decode_receipt_query(bytes: &[u8]) -> Option<crate::command_receipt::ReceiptKey> {
    crate::command_receipt::ReceiptKey::decode(bytes, SHOP_RECEIPT_QUERY_TAG)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptReply {
    NotFound,
    Sold { units: u32, gold: u64 },
}

impl ReceiptReply {
    pub fn encode(self) -> Vec<u8> {
        match self {
            Self::NotFound => vec![0],
            Self::Sold { units, gold } => {
                let mut bytes = Vec::with_capacity(13);
                bytes.push(1);
                bytes.extend(units.to_be_bytes());
                bytes.extend(gold.to_be_bytes());
                bytes
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0] => Some(Self::NotFound),
            [1, sale @ ..] => {
                let (units, gold) = sale.split_at_checked(4)?;
                let units = u32::from_be_bytes(units.try_into().ok()?);
                let gold = u64::from_be_bytes(gold.try_into().ok()?);
                (units > 0 && units <= MAX_SELL_ALL_UNITS && gold <= MAX_SELL_ALL_GOLD_UNITS)
                    .then_some(Self::Sold { units, gold })
            }
            _ => None,
        }
    }
}
