//! Registered DUR-03 NPC trade durable-audit encoding (NPC-TRADE-1; NPC-0 §5.5,
//! `reviews/OTERYN_GAME_NPC0_NPC_RUNTIME_SERVICE_DECISION_2026-09-30.md`): event type 2
//! (`oteryn.events.v1.OneItemTransactionV1`, operation `npc_trade`, oneof tag 9) in the normative
//! ANL-01 `EventEnvelope`.
//!
//! One event per trade transaction carries the closed `NpcTradeCause {npc, offer, side,
//! occurrence}`, the CommandRef it is bound to, the price and every line in order:
//! - BUY: the coin BURN lines of the gold fee plan (`FeeBurnCause::NpcTrade`; worth ascending,
//!   then display order; only the last keeps units), the change MINT (platinum, then gold) and the
//!   bought item's MINT, each MINT a fresh stack in a new direct backpack entry;
//! - SELL: one BURN of the sold item (part of a stack or the whole item), then the coin MINT
//!   (crystal, platinum, gold, each only when positive) in new entries. A stack sold out of a bag
//!   inside the backpack names that bag (`source_parent_item_instance_id`, migration 5227).
//!
//! - SELL_ALL (NPC-TRADE-SELLALL-1, `sell_all`): a SELL whose BURN lines are 1..=20 whole stacks
//!   of the sold item in display order (highest ordinal first inside one container), `quantity`
//!   being their units.
//!
//! The shape has its own `DUR03-RL-*-NPC-TRADE-*` rows (BUY 23 participants / 66 work units, SELL
//! 4 / 9, SELL_ALL 23 / 66); every bound is checked before encode allocation and oversize input is
//! rejected, never truncated.

use super::item_mint_audit::{
    self as mint, AuditError, EventEnvelopeV1, ITEM_LIFECYCLE_LIVE, OneItemOperationV1,
    OneItemStateV1, OneItemTransactionV1, OneItemTypedDefinitionRevisionV1, TransactionEventRefV1,
    TransactionResourceUsage, Type2EventTuple, check_content_key, check_definition, check_uuid_v7,
    encode_bounded,
};
use super::item_transfer_audit::{ITEM_LIFECYCLE_RETIRED, OneItemCommandRefV1};
use super::npc_trade::sell_hireling;
use crate::domain::currency::{COIN_DEFINITION_FAMILY, COIN_STACK_MAXIMUM, Coin, FEE_INPUTS_MAX};
use crate::durability::npc_trade::EXCHANGES;
use oteryn_gameplay_economy::npc_trade as rules;
use prost::Message;
use sha2::{Digest, Sha256};
mod hireling;
mod obsidian_knife;
mod pick_exchange;
pub use hireling::{OneItemHirelingPackageV1, OneItemHouseFurnitureKitV1};

/// BUY rows (NPC-0 §5.5): 20 coin BURN lines, 2 change MINTs and the item MINT.
pub const BUY_RL01_TOUCHED_ITEM_INSTANCES_MAX: u64 = 23;
pub const BUY_RL02_LOCATION_CUSTODY_LINES_MAX: u64 = 23;
pub const BUY_RL06_PARTICIPANTS_MAX: u64 = 23;
pub const BUY_RL06_EFFECT_WORK_UNITS_MAX: u64 = 66;
/// The same BUY rows additionally admit the closed Hireling present with exactly three children.
/// Ordinary BUY keeps the original shape above; these are the registered overall maxima.
/// A source furniture kit adds one immutable origin write (23 participants /67 work units),
/// within the same rows, without admitting package children or another item owner.
pub const PACKAGE_RL01_TOUCHED_ITEM_INSTANCES_MAX: u64 = BUY_RL01_TOUCHED_ITEM_INSTANCES_MAX + 3;
pub const PACKAGE_RL02_LOCATION_CUSTODY_LINES_MAX: u64 = BUY_RL02_LOCATION_CUSTODY_LINES_MAX + 3;
pub const PACKAGE_RL06_PARTICIPANTS_MAX: u64 = BUY_RL06_PARTICIPANTS_MAX + 3;
pub const PACKAGE_RL06_EFFECT_WORK_UNITS_MAX: u64 = BUY_RL06_EFFECT_WORK_UNITS_MAX + 6;
// A packed BUY can mint two full bags plus change from the entire carried coin plan.
const PACKED_LINE_MAX: u64 = rules::NPC_PACKED_STACKS_MAX as u64 + FEE_INPUTS_MAX as u64 + 2;
const PACKED_PARTICIPANTS_MAX: u64 = PACKED_LINE_MAX + 2;
// Each of its items may be a filled container, which writes one more state.
const PACKED_WORK_MAX: u64 =
    2 * PACKED_PARTICIPANTS_MAX + FEE_INPUTS_MAX as u64 + rules::NPC_PACKED_STACKS_MAX as u64;
/// SELL rows (NPC-0 §5.5): the item BURN and 3 coin MINTs.
pub const SELL_RL01_TOUCHED_ITEM_INSTANCES_MAX: u64 = 4;
pub const SELL_RL02_LOCATION_CUSTODY_LINES_MAX: u64 = 4;
pub const SELL_RL06_PARTICIPANTS_MAX: u64 = 4;
pub const SELL_RL06_EFFECT_WORK_UNITS_MAX: u64 = 9;
/// SELL_ALL rows (NPC-TRADE-SELLALL-1): 20 whole item BURNs and 3 coin MINTs.
pub const SELL_ALL_RL01_TOUCHED_ITEM_INSTANCES_MAX: u64 = 23;
pub const SELL_ALL_RL02_LOCATION_CUSTODY_LINES_MAX: u64 = 23;
pub const SELL_ALL_RL06_PARTICIPANTS_MAX: u64 = 23;
pub const SELL_ALL_RL06_EFFECT_WORK_UNITS_MAX: u64 = 66;
/// The units one sell-all sells: 20 stacks of at most 100 (SELLALL1-RL-02).
pub const SELL_ALL_UNITS_MAX: u32 = 2_000;
pub const NPC_TRADE_RL07_EVENTS_MAX: u64 = 1;
/// Measured worst case of this schema (the `worst_case_*` test), D50 method: a BUY of 20 whole
/// coin burns, the largest change and an item MINT, every key and revision at 512 bytes.
pub const NPC_TRADE_RL07_PAYLOAD_BYTES_MAX: usize = 27_094;
pub const NPC_TRADE_RL07_ENVELOPE_BYTES_MAX: usize = 27_408;
/// Sell-all rows (NPC-TRADE-SELLALL-1): the envelope is the audit outbox ceiling (migration
/// 0101, 34,816 B) and the payload that ceiling less the measured envelope overhead (314 B). The
/// measured worst case (20 whole item burns and 3 coin MINTs, every key and revision at 512 bytes)
/// is 51,075 / 51,389 B and is refused fail closed (`CapacityExceeded`, nothing written); only a
/// sell-all or admitted named-House trade may use this existing byte resource group. The exact
/// encoded bytes still fail closed at this ceiling, including packages and House attribution.
pub const SELL_ALL_RL07_PAYLOAD_BYTES_MAX: usize = 34_502;
pub const SELL_ALL_RL07_ENVELOPE_BYTES_MAX: usize = 34_816;
/// The measured worst-case sell-all, above the rows.
pub const SELL_ALL_WORST_CASE_PAYLOAD_BYTES: usize = 51_075;
pub const SELL_ALL_WORST_CASE_ENVELOPE_BYTES: usize = 51_389;

pub use oteryn_gameplay_economy::npc_trade::{
    NPC_TRADE_BUY_GOLD_UNITS_MAX, NPC_TRADE_QUANTITY_MAX, NPC_TRADE_SELL_GOLD_UNITS_MAX,
    buy_change_coins, sell_coins,
};

pub const SIDE_BUY: u32 = 1;
pub const SIDE_SELL: u32 = 2;
/// Server-side item exchange; command 7 never projects this as a wire trade offer.
pub const SIDE_EXCHANGE: u32 = 3;
pub const LINE_COIN_BURN: u32 = 1;
pub const LINE_COIN_MINT: u32 = 2;
pub const LINE_ITEM_BURN: u32 = 3;
pub const LINE_ITEM_MINT: u32 = 4;

/// `NpcTradeCause {npc, offer, side, occurrence}` (NPC-0 §5.5). The offer is its index in the
/// NPC's catalogue at the bound catalogue revision.
#[derive(Clone, PartialEq, Eq, Message)]
pub struct OneItemNpcTradeCauseV1 {
    #[prost(string, tag = "1")]
    pub npc_key: String,
    #[prost(uint64, tag = "2")]
    pub catalogue_revision: u64,
    #[prost(uint32, tag = "3")]
    pub offer_index: u32,
    /// 1 = BUY, 2 = SELL.
    #[prost(uint32, tag = "4")]
    pub side: u32,
    #[prost(bytes = "vec", tag = "5")]
    pub occurrence: Vec<u8>,
}

/// One line. A BURN has both states (a whole burn ends `RETIRED` with no location); a MINT has
/// only `after`, a fresh live stack in the selected purchase destination.
#[derive(Clone, PartialEq, Eq, Message)]
pub struct OneItemNpcTradeLineV1 {
    /// 1 = coin BURN, 2 = coin MINT, 3 = item BURN, 4 = item MINT.
    #[prost(uint32, tag = "1")]
    pub kind: u32,
    #[prost(message, optional, tag = "2")]
    pub before: Option<OneItemStateV1>,
    #[prost(message, optional, tag = "3")]
    pub after: Option<OneItemStateV1>,
    /// The entry before a BURN (and after a partial one), or the MINT's new entry: of the
    /// backpack, or of `source_parent_item_instance_id` when that is present.
    #[prost(uint64, tag = "4")]
    pub placement_ordinal: u64,
    /// When present, the storage slot removed by this whole equipment burn.
    #[prost(uint32, optional, tag = "5")]
    pub source_equipment_slot: Option<u32>,
    /// When present, the bag inside the backpack that held the item of this SELL burn.
    #[prost(bytes = "vec", optional, tag = "6")]
    pub source_parent_item_instance_id: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Eq, Message)]
pub struct OneItemNpcTradeV1 {
    /// Exact item price denomination. The gold summary stays zero for these trades.
    #[prost(message, optional, tag = "23")]
    pub item_currency: Option<OneItemTypedDefinitionRevisionV1>,
    /// NPC-TRADE-3: Item fluid state, including an explicitly empty container.
    #[prost(uint32, optional, tag = "19")]
    pub fluid_subtype: Option<u32>,
    #[prost(uint32, optional, tag = "20")]
    pub full_charges: Option<u32>,
    #[prost(bytes = "vec", optional, tag = "21")]
    pub shopping_bag: Option<Vec<u8>>,
    #[prost(bool, tag = "22")]
    pub include_equipped: bool,
    #[prost(message, optional, tag = "1")]
    pub cause: Option<OneItemNpcTradeCauseV1>,
    /// The command 8 the occurrence is bound to.
    #[prost(message, optional, tag = "2")]
    pub command: Option<OneItemCommandRefV1>,
    #[prost(bytes = "vec", tag = "3")]
    pub character_id: Vec<u8>,
    #[prost(bytes = "vec", tag = "4")]
    pub world_id: Vec<u8>,
    #[prost(bytes = "vec", tag = "5")]
    pub channel_id: Vec<u8>,
    #[prost(uint64, tag = "6")]
    pub runtime_scope_ownership_generation: u64,
    /// The equipped main backpack: the parent of every line's entry.
    #[prost(bytes = "vec", tag = "7")]
    pub backpack_item_instance_id: Vec<u8>,
    /// The offer quantity (1..=100) and the server's unit price at the bound revision.
    #[prost(uint32, tag = "8")]
    pub quantity: u32,
    #[prost(uint64, tag = "9")]
    pub unit_price: u64,
    /// `unit_price x quantity`.
    #[prost(uint64, tag = "10")]
    pub total_gold_units: u64,
    /// Conservation summary: BUY `burned - minted = total`, SELL `burned = 0, minted = total`.
    #[prost(uint64, tag = "11")]
    pub burned_gold_units: u64,
    #[prost(uint64, tag = "12")]
    pub minted_gold_units: u64,
    #[prost(message, repeated, tag = "13")]
    pub lines: Vec<OneItemNpcTradeLineV1>,
    /// BANK_FEE0§5: one FEE_DEBIT BURN value line, admitted only under the V2 tuple.
    #[prost(message, optional, tag = "14")]
    pub bank_debit: Option<super::item_fee_burn_audit::OneItemFeeBankDebitV1>,
    /// NPC-TRADE-SELLALL-1: a SELL of every eligible stack; `quantity` is the units sold.
    #[prost(bool, tag = "15")]
    pub sell_all: bool,
    #[prost(message, optional, tag = "16")]
    pub hireling_package: Option<OneItemHirelingPackageV1>,
    /// Hireling only: actual named House; channel_id is its origin attribution.
    #[prost(string, optional, tag = "17")]
    pub house_key: Option<String>,
    /// The original source target carried by this newly minted decoration kit.
    #[prost(message, optional, tag = "18")]
    pub house_furniture_kit: Option<OneItemHouseFurnitureKitV1>,
    /// An ordinary shop's furniture: every item MINT line is a decoration kit that holds it.
    #[prost(message, optional, tag = "24")]
    pub shop_kit_target: Option<OneItemTypedDefinitionRevisionV1>,
}

/// Resource usage of one trade: each line is a participant; a whole burn adds its location
/// removal and its retirement, a partial burn its quantity change, a MINT its new entry.
pub fn npc_trade_usage(value: &OneItemNpcTradeV1) -> TransactionResourceUsage {
    let burn = |line: &&OneItemNpcTradeLineV1| matches!(line.kind, LINE_COIN_BURN | LINE_ITEM_BURN);
    let burns = value.lines.iter().filter(burn).count() as u64;
    let whole = value
        .lines
        .iter()
        .filter(burn)
        .filter(|line| line.after.as_ref().is_some_and(|after| after.quantity == 0))
        .count() as u64;
    let bags = backpack_count(value);
    let children = value
        .hireling_package
        .as_ref()
        .map_or(0, |package| package.children.len() as u64);
    let count = value.lines.len() as u64;
    let minted = count - burns;
    TransactionResourceUsage {
        touched_item_instances: count + children + bags,
        location_custody_lines: whole + minted + children + bags,
        value_lines: u64::from(value.bank_debit.is_some()),
        transform_lines: 0,
        container_expansion: children + bags,
        participants: count + children + bags + u64::from(value.bank_debit.is_some()),
        effect_work_units: 3 * whole
            + 2 * (burns - whole)
            + 2 * minted
            + 2 * u64::from(value.bank_debit.is_some())
            + 2 * (children + bags)
            + u64::from(value.house_furniture_kit.is_some())
            + filled_mints(value)
            + shop_kits(value),
        events: 1,
    }
}

/// Each bought decoration kit writes the furniture it holds.
fn shop_kits(value: &OneItemNpcTradeV1) -> u64 {
    if value.shop_kit_target.is_none() {
        return 0;
    }
    value
        .lines
        .iter()
        .filter(|line| line.kind == LINE_ITEM_MINT)
        .count() as u64
}

/// Each bought container that is not empty writes its own fluid state.
fn filled_mints(value: &OneItemNpcTradeV1) -> u64 {
    if value.fluid_subtype.is_none_or(|subtype| subtype == 0)
        || value
            .cause
            .as_ref()
            .is_none_or(|cause| cause.side != SIDE_BUY)
    {
        return 0;
    }
    value
        .lines
        .iter()
        .filter(|line| line.kind == LINE_ITEM_MINT)
        .count() as u64
}

fn backpack_count(value: &OneItemNpcTradeV1) -> u64 {
    if value.shopping_bag.is_none() {
        return 0;
    }
    let stacks = value
        .lines
        .iter()
        .filter(|line| line.kind == LINE_ITEM_MINT)
        .count();
    oteryn_gameplay_economy::npc_trade::packed_backpacks(stacks) as u64
}

fn check_npc_trade_usage(
    side: u32,
    sell_all: bool,
    package: bool,
    kit: bool,
    hireling_sell: bool,
    (bulk, packed): (bool, bool),
    usage: &TransactionResourceUsage,
) -> Result<(), AuditError> {
    let (touched, custody, participants, work) = if package || kit {
        (
            PACKAGE_RL01_TOUCHED_ITEM_INSTANCES_MAX,
            PACKAGE_RL02_LOCATION_CUSTODY_LINES_MAX,
            PACKAGE_RL06_PARTICIPANTS_MAX,
            PACKAGE_RL06_EFFECT_WORK_UNITS_MAX,
        )
    } else if packed && side == SIDE_BUY {
        (
            PACKED_PARTICIPANTS_MAX,
            PACKED_PARTICIPANTS_MAX,
            PACKED_PARTICIPANTS_MAX,
            PACKED_WORK_MAX,
        )
    } else if bulk && side == SIDE_BUY {
        // 20 bought items may be filled containers with one more state each.
        (42, 42, 42, 126)
    } else if sell_all || hireling_sell || bulk {
        (
            SELL_ALL_RL01_TOUCHED_ITEM_INSTANCES_MAX,
            SELL_ALL_RL02_LOCATION_CUSTODY_LINES_MAX,
            SELL_ALL_RL06_PARTICIPANTS_MAX,
            SELL_ALL_RL06_EFFECT_WORK_UNITS_MAX,
        )
    } else if side == SIDE_EXCHANGE {
        (6, 6, 6, 15)
    } else if side == SIDE_BUY {
        (
            BUY_RL01_TOUCHED_ITEM_INSTANCES_MAX,
            BUY_RL02_LOCATION_CUSTODY_LINES_MAX,
            BUY_RL06_PARTICIPANTS_MAX,
            BUY_RL06_EFFECT_WORK_UNITS_MAX,
        )
    } else {
        (
            SELL_RL01_TOUCHED_ITEM_INSTANCES_MAX,
            SELL_RL02_LOCATION_CUSTODY_LINES_MAX,
            SELL_RL06_PARTICIPANTS_MAX,
            SELL_RL06_EFFECT_WORK_UNITS_MAX,
        )
    };
    let expansion_valid = if packed {
        (1..=2).contains(&usage.container_expansion)
    } else {
        usage.container_expansion == if package { 3 } else { 0 }
    };
    if usage.value_lines > u64::from(side == SIDE_BUY)
        || usage.transform_lines != 0
        || !expansion_valid
    {
        return Err(AuditError::InvalidInput);
    }
    if usage.touched_item_instances > touched
        || usage.location_custody_lines > custody
        || usage.participants > participants
        || usage.effect_work_units > work
        || usage.events > NPC_TRADE_RL07_EVENTS_MAX
    {
        return Err(AuditError::CapacityExceeded);
    }
    Ok(())
}

/// The coin of a coin line's state: one of the closed worth table's definitions.
fn state_coin(state: &OneItemStateV1) -> Result<Coin, AuditError> {
    let definition = state.definition.as_ref().ok_or(AuditError::InvalidInput)?;
    match Coin::from_production_key(&definition.production_key) {
        Some(coin) if definition.family == COIN_DEFINITION_FAMILY => Ok(coin),
        _ => Err(AuditError::InvalidInput),
    }
}

/// A traded item is never a coin.
fn is_coin(state: &OneItemStateV1) -> bool {
    state.definition.as_ref().is_some_and(|definition| {
        definition.family == COIN_DEFINITION_FAMILY
            && Coin::from_production_key(&definition.production_key).is_some()
    })
}

fn check_state(state: &OneItemStateV1, world_id: &[u8]) -> Result<(), AuditError> {
    check_uuid_v7(&state.item_instance_id)?;
    check_definition(state.definition.as_ref())?;
    if state.world_id != world_id || state.quantity > COIN_STACK_MAXIMUM || state.key_number != 0 {
        return Err(AuditError::InvalidInput);
    }
    Ok(())
}

/// A BURN line: the same live item before, fewer units after, retired exactly when none is
/// left. Returns the burned units.
fn check_burn(line: &OneItemNpcTradeLineV1, world_id: &[u8]) -> Result<u32, AuditError> {
    let before = line.before.as_ref().ok_or(AuditError::InvalidInput)?;
    let after = line.after.as_ref().ok_or(AuditError::InvalidInput)?;
    check_state(before, world_id)?;
    check_state(after, world_id)?;
    let retired = after.lifecycle == ITEM_LIFECYCLE_RETIRED && after.quantity == 0;
    let partial = after.lifecycle == ITEM_LIFECYCLE_LIVE && after.quantity > 0;
    if before.item_instance_id != after.item_instance_id
        || before.definition != after.definition
        || before.lifecycle != ITEM_LIFECYCLE_LIVE
        || before.quantity == 0
        || after.quantity >= before.quantity
        || !(retired || partial)
        || line.placement_ordinal == 0
    {
        return Err(AuditError::InvalidInput);
    }
    Ok(before.quantity - after.quantity)
}

/// A MINT line: no before state, a fresh live stack.
fn check_mint(line: &OneItemNpcTradeLineV1, world_id: &[u8]) -> Result<u32, AuditError> {
    let after = line.after.as_ref().ok_or(AuditError::InvalidInput)?;
    check_state(after, world_id)?;
    if line.before.is_some()
        || line.source_equipment_slot.is_some()
        || line.source_parent_item_instance_id.is_some()
        || after.lifecycle != ITEM_LIFECYCLE_LIVE
        || after.quantity == 0
        || line.placement_ordinal == 0
    {
        return Err(AuditError::InvalidInput);
    }
    Ok(after.quantity)
}

/// The item of a line, before for a BURN and after for a MINT.
fn line_item(line: &OneItemNpcTradeLineV1) -> Option<&[u8]> {
    line.before
        .as_ref()
        .or(line.after.as_ref())
        .map(|state| state.item_instance_id.as_slice())
}

/// The source bag of a line belongs to an item BURN of a SELL alone. It is neither the backpack
/// nor an item of this trade, and a worn item has none.
fn check_source_parent(
    value: &OneItemNpcTradeV1,
    side: u32,
    line: &OneItemNpcTradeLineV1,
) -> Result<(), AuditError> {
    let Some(parent) = &line.source_parent_item_instance_id else {
        return Ok(());
    };
    check_uuid_v7(parent)?;
    if side != SIDE_SELL
        || line.kind != LINE_ITEM_BURN
        || line.source_equipment_slot.is_some()
        || parent == &value.backpack_item_instance_id
        || value
            .lines
            .iter()
            .any(|other| line_item(other) == Some(parent.as_slice()))
    {
        return Err(AuditError::InvalidInput);
    }
    Ok(())
}

/// Complete closed trade shape, conservation and every registered bound.
#[path = "npc_trade/yeo_audit.rs"]
mod yeo;

/// Compatibility gate for the original ordinary single-stack event shape.
pub fn check_npc_trade(value: &OneItemNpcTradeV1) -> Result<(), AuditError> {
    if ordinary_bulk(value) {
        return Err(AuditError::InvalidInput);
    }
    check_npc_trade_shape(value)
}

fn ordinary_bulk(value: &OneItemNpcTradeV1) -> bool {
    !value.sell_all
        && value.cause.as_ref().is_some_and(|cause| {
            matches!(cause.side, SIDE_BUY | SIDE_SELL)
                && (value.quantity > NPC_TRADE_QUANTITY_MAX
                    || value
                        .lines
                        .iter()
                        .filter(|line| {
                            line.kind
                                == if cause.side == SIDE_BUY {
                                    LINE_ITEM_MINT
                                } else {
                                    LINE_ITEM_BURN
                                }
                        })
                        .count()
                        > 1)
        })
}

// Native event encoding/decoding admits the negotiated bounded multi-stack extension.
fn check_extended_trade(value: &OneItemNpcTradeV1) -> Result<(), AuditError> {
    if ordinary_bulk(value) {
        check_npc_trade_shape(value)
    } else {
        check_npc_trade(value)
    }
}

fn check_npc_trade_shape(value: &OneItemNpcTradeV1) -> Result<(), AuditError> {
    if value.fluid_subtype.is_some_and(|subtype| subtype > 20)
        || value
            .full_charges
            .is_some_and(|charges| !(1..=65535).contains(&charges))
        || (value.fluid_subtype.is_some() && value.full_charges.is_some())
    {
        return Err(AuditError::InvalidInput);
    }
    if value
        .cause
        .as_ref()
        .is_some_and(|cause| cause.npc_key == super::npc_trade::yeo::NPC)
    {
        if value.item_currency.is_some() {
            return Err(AuditError::InvalidInput);
        }
        return yeo::check(value);
    }
    check_ordinary_npc_trade(value)
}

fn check_ordinary_npc_trade(value: &OneItemNpcTradeV1) -> Result<(), AuditError> {
    let cause = value.cause.as_ref().ok_or(AuditError::InvalidInput)?;
    check_content_key(&cause.npc_key)?;
    check_uuid_v7(&cause.occurrence)?;
    let command = value.command.as_ref().ok_or(AuditError::InvalidInput)?;
    check_uuid_v7(&command.game_session_id)?;
    check_uuid_v7(&value.character_id)?;
    check_uuid_v7(&value.world_id)?;
    check_uuid_v7(&value.channel_id)?;
    check_uuid_v7(&value.backpack_item_instance_id)?;
    match (
        super::house_hireling::npc_identity(&cause.npc_key),
        value.house_key.as_deref(),
    ) {
        (Some(id), Some(house)) if super::house_hireling::audit::valid(&value.world_id, house) => {
            check_uuid_v7(&id)?
        }
        (None, None) => {}
        _ => return Err(AuditError::InvalidInput),
    }
    let side = cause.side;
    if side == SIDE_EXCHANGE {
        if cause.npc_key == EXCHANGES.uzgod {
            obsidian_knife::check(value)?;
        } else if cause.npc_key == super::npc_trade::sinatuki_exchange::NPC {
            super::npc_trade::sinatuki_exchange::audit(value)?;
        } else if cause.npc_key == EXCHANGES.seymour {
            pick_exchange::check_recipe(
                value,
                EXCHANGES.seymour,
                EXCHANGES.present,
                EXCHANGES.present_reward,
            )?;
        } else {
            pick_exchange::check(value)?;
        }
    }
    let hireling_sell = sell_hireling::audit_source(value);
    if side == SIDE_SELL && value.house_key.is_some() && !hireling_sell {
        return Err(AuditError::InvalidInput);
    }
    let (burn_kind, mint_kinds, total_max) = match side {
        SIDE_BUY => (
            LINE_COIN_BURN,
            [LINE_COIN_MINT, LINE_ITEM_MINT],
            NPC_TRADE_BUY_GOLD_UNITS_MAX,
        ),
        SIDE_SELL => (
            LINE_ITEM_BURN,
            [LINE_COIN_MINT, LINE_COIN_MINT],
            if hireling_sell {
                sell_hireling::MAX_GOLD
            } else {
                NPC_TRADE_SELL_GOLD_UNITS_MAX
            },
        ),
        SIDE_EXCHANGE => (LINE_ITEM_BURN, [LINE_ITEM_MINT, LINE_ITEM_MINT], 0),
        _ => return Err(AuditError::InvalidInput),
    };
    let currency = value.item_currency.as_ref();
    let expected_currency_units = if let Some(currency) = currency {
        use super::npc_trade::item_currency::UNITS_MAX;
        check_definition(Some(currency))?;
        if currency.family != COIN_DEFINITION_FAMILY
            || Coin::from_production_key(&currency.production_key).is_some()
            || !matches!(side, SIDE_BUY | SIDE_SELL)
            || value.house_key.is_some()
            || value.bank_debit.is_some()
            || value.shopping_bag.is_some()
            || value.include_equipped
            || value.total_gold_units != 0
        {
            return Err(AuditError::InvalidInput);
        }
        value
            .unit_price
            .checked_mul(u64::from(value.quantity))
            .filter(|total| (1..=UNITS_MAX).contains(total))
            .ok_or(AuditError::InvalidInput)?
    } else {
        0
    };
    let (burn_kind, mint_kinds) = if currency.is_some() {
        (LINE_ITEM_BURN, [LINE_ITEM_MINT; 2])
    } else {
        (burn_kind, mint_kinds)
    };
    let sell_all = value.sell_all;
    let quantity_max = if sell_all {
        SELL_ALL_UNITS_MAX
    } else {
        oteryn_gameplay_economy::npc_trade::NPC_TRADE_BULK_QUANTITY_MAX
    };
    let packed = value.shopping_bag.is_some();
    if let Some(bag) = &value.shopping_bag {
        check_uuid_v7(bag)?;
        if side != SIDE_BUY
            || value.house_key.is_some()
            || value.hireling_package.is_some()
            || value.house_furniture_kit.is_some()
            || bag == &value.backpack_item_instance_id
            || value
                .lines
                .iter()
                .any(|line| line_item(line) == Some(bag.as_slice()))
        {
            return Err(AuditError::InvalidInput);
        }
    }
    if packed
        && value
            .lines
            .iter()
            .filter(|line| line.kind == LINE_ITEM_MINT)
            .count()
            > rules::NPC_PACKED_STACKS_MAX
    {
        return Err(AuditError::CapacityExceeded);
    }
    let bags = backpack_count(value);
    let bag_fee = bags * super::npc_trade::shop_options::BAG_PRICE;
    if command.command_id == 0
        || (value.include_equipped && (!sell_all || value.house_key.is_some()))
        || value.runtime_scope_ownership_generation == 0
        || (sell_all && side != SIDE_SELL)
        || !(1..=quantity_max).contains(&value.quantity)
        || (currency.is_none()
            && value
                .unit_price
                .checked_mul(u64::from(value.quantity))
                .and_then(|price| price.checked_add(bag_fee))
                != Some(value.total_gold_units))
        || value.total_gold_units > total_max
    {
        return Err(AuditError::InvalidInput);
    }
    let mut identities = std::collections::BTreeSet::new();
    let mut equipment = std::collections::BTreeSet::new();
    for line in &value.lines {
        if let Some(slot) = line.source_equipment_slot
            && (!value.include_equipped
                || line.kind != LINE_ITEM_BURN
                || !matches!(slot, 1..=8 | 10)
                || line.after.as_ref().is_none_or(|after| after.quantity != 0)
                || !equipment.insert(slot))
        {
            return Err(AuditError::InvalidInput);
        }
        check_source_parent(value, side, line)?;
        let state = line
            .before
            .as_ref()
            .or(line.after.as_ref())
            .ok_or(AuditError::InvalidInput)?;
        if !identities.insert(state.item_instance_id.as_slice()) {
            return Err(AuditError::InvalidInput);
        }
    }
    let burns = value
        .lines
        .iter()
        .take_while(|line| line.kind == burn_kind)
        .count();
    let (burn_lines, mint_lines) = value.lines.split_at(burns);
    // A BUY at price 0 burns nothing; conservation below refuses any other BUY without a burn.
    if (side == SIDE_SELL && burns == 0)
        || (sell_all && burns == 0)
        || burns > FEE_INPUTS_MAX
        || (currency.is_some() && mint_lines.len() > super::npc_trade::item_currency::STACKS_MAX)
        || mint_lines
            .iter()
            .any(|line| !mint_kinds.contains(&line.kind))
    {
        return Err(if burns > FEE_INPUTS_MAX {
            AuditError::CapacityExceeded
        } else {
            AuditError::InvalidInput
        });
    }

    // BURN lines. BUY: the fee plan's coin order, only the last keeps units. SELL: one item.
    // SELL_ALL: whole stacks of one item, highest ordinal first inside each container.
    let mut burned: u64 = 0;
    let mut currency_units = 0_u64;
    let mut item_units: Option<u32> = None;
    let mut item_definition = None;
    let mut previous: Option<(u64, u64)> = None;
    let mut sold_from = std::collections::BTreeMap::new();
    for (index, line) in burn_lines.iter().enumerate() {
        let units = check_burn(line, &value.world_id)?;
        let before = line.before.as_ref().ok_or(AuditError::InvalidInput)?;
        if let Some(currency) = currency.filter(|_| side == SIDE_BUY) {
            let last = index + 1 == burn_lines.len();
            let whole = line.after.as_ref().is_some_and(|after| after.quantity == 0);
            if before.definition.as_ref() != Some(currency)
                || previous.is_some_and(|(_, ordinal)| line.placement_ordinal >= ordinal)
                || !(whole || last)
            {
                return Err(AuditError::InvalidInput);
            }
            previous = Some((0, line.placement_ordinal));
            currency_units += u64::from(units);
        } else if side == SIDE_BUY {
            let coin = state_coin(before)?;
            let last = index + 1 == burn_lines.len();
            let ordered = previous.is_none_or(|(worth, ordinal)| {
                coin.worth() > worth || (coin.worth() == worth && line.placement_ordinal < ordinal)
            });
            let whole = line.after.as_ref().is_some_and(|after| after.quantity == 0);
            if !ordered || !(whole || last) {
                return Err(AuditError::InvalidInput);
            }
            previous = Some((coin.worth(), line.placement_ordinal));
            burned += u64::from(units) * coin.worth();
        } else {
            if is_coin(before) {
                return Err(AuditError::InvalidInput);
            }
            if sell_all || (side == SIDE_SELL && burns > 1) {
                let whole = line.after.as_ref().is_some_and(|after| after.quantity == 0);
                let ordered = sold_from
                    .insert(
                        line.source_parent_item_instance_id.as_deref(),
                        line.placement_ordinal,
                    )
                    .is_none_or(|ordinal| line.placement_ordinal < ordinal);
                let same = item_definition.is_none() || item_definition == before.definition;
                if (!whole && (sell_all || index + 1 != burn_lines.len())) || !ordered || !same {
                    return Err(AuditError::InvalidInput);
                }
            }
            item_units = Some(
                item_units
                    .unwrap_or(0)
                    .checked_add(units)
                    .ok_or(AuditError::InvalidInput)?,
            );
            item_definition = before.definition.clone();
        }
    }

    // MINT lines: BUY's change then the item; SELL's coins. Consecutive new entries after every
    // BURN line's entry of the backpack.
    let mut minted: u64 = 0;
    let mut coins = Vec::new();
    let last_burn_ordinal = burn_lines
        .iter()
        .filter(|line| line.source_parent_item_instance_id.is_none())
        .map(|line| line.placement_ordinal)
        .max();
    let mut previous_ordinal: Option<u64> = None;
    for line in mint_lines {
        let units = check_mint(line, &value.world_id)?;
        let after = line.after.as_ref().ok_or(AuditError::InvalidInput)?;
        let consecutive = match previous_ordinal {
            Some(ordinal) => ordinal.checked_add(1) == Some(line.placement_ordinal),
            None => last_burn_ordinal.is_none_or(|ordinal| line.placement_ordinal > ordinal),
        };
        if !consecutive {
            return Err(AuditError::InvalidInput);
        }
        previous_ordinal = Some(line.placement_ordinal);
        if let Some(currency) = currency.filter(|_| side == SIDE_SELL) {
            if after.definition.as_ref() != Some(currency) {
                return Err(AuditError::InvalidInput);
            }
            currency_units += u64::from(units);
        } else if line.kind == LINE_ITEM_MINT {
            // Bought stacks are consecutive after all change, of one definition.
            if is_coin(after)
                || (side == SIDE_BUY
                    && item_definition
                        .as_ref()
                        .is_some_and(|definition| Some(definition) != after.definition.as_ref()))
            {
                return Err(AuditError::InvalidInput);
            }
            item_units = Some(if side == SIDE_EXCHANGE {
                units
            } else {
                item_units
                    .unwrap_or(0)
                    .checked_add(units)
                    .ok_or(AuditError::InvalidInput)?
            });
            item_definition = after.definition.clone();
        } else {
            if side == SIDE_BUY && item_units.is_some() {
                return Err(AuditError::InvalidInput);
            }
            let coin = state_coin(after)?;
            minted += u64::from(units) * coin.worth();
            coins.push((coin, units));
        }
    }
    let Some(units) = item_units else {
        return Err(AuditError::InvalidInput);
    };
    // Quantity counts purchase units; a stackable offer contains `count` item units per
    // purchase (NPC0 §3.4/§5.3/§5.4). The bound catalogue/writer owns exact count;
    // this payload carries only its revision/index, so validate the integral bundle shape.
    if item_definition.as_ref().is_none_or(|item| {
        currency.is_some_and(|currency| currency.production_key == item.production_key)
    }) || currency_units != expected_currency_units
        || units == 0
        || !units.is_multiple_of(value.quantity)
        || (sell_all && units != value.quantity)
    {
        return Err(AuditError::InvalidInput);
    }

    let bank = if let Some(debit) = &value.bank_debit {
        super::item_fee_burn_audit::check_bank_debit(debit, &value.world_id)?;
        if side != SIDE_BUY
            || minted != 0
            || burn_lines
                .iter()
                .any(|line| line.after.as_ref().is_none_or(|after| after.quantity != 0))
        {
            return Err(AuditError::InvalidInput);
        }
        debit.debit_gold_units
    } else {
        0
    };
    // Conservation and the exact coin outputs.
    let expected = if side == SIDE_BUY {
        // The change is below the last burned coin's worth: no unit burned beyond the plan.
        let change_bound = if currency.is_some() {
            1
        } else {
            previous.map_or(1, |(worth, _)| worth)
        };
        let change = burned
            .checked_add(bank)
            .and_then(|paid| paid.checked_sub(value.total_gold_units));
        if change.is_none_or(|change| change >= change_bound) {
            return Err(AuditError::InvalidInput);
        }
        buy_change_coins(change.unwrap_or(0))
    } else if hireling_sell {
        sell_hireling::coins(value.total_gold_units).ok_or(AuditError::InvalidInput)?
    } else {
        sell_coins(value.total_gold_units).ok_or(AuditError::InvalidInput)?
    };
    let sell_burned = if side == SIDE_SELL { 0 } else { burned };
    if value.burned_gold_units != sell_burned
        || value.minted_gold_units != minted
        || coins != expected
        || (side == SIDE_SELL && minted != value.total_gold_units)
    {
        return Err(AuditError::InvalidInput);
    }
    // Every line names a distinct item.
    for (index, line) in value.lines.iter().enumerate() {
        if value.lines[..index]
            .iter()
            .any(|other| line_item(other) == line_item(line))
        {
            return Err(AuditError::InvalidInput);
        }
    }
    hireling::check_package(value)?;
    hireling::check_kit(value)?;
    hireling::check_shop_kits(value)?;
    let bulk = packed || ordinary_bulk(value) || currency.is_some();
    check_npc_trade_usage(
        side,
        sell_all,
        value.hireling_package.is_some(),
        value.house_furniture_kit.is_some() || (value.shop_kit_target.is_some() && !bulk),
        hireling_sell,
        (bulk, packed),
        &npc_trade_usage(value),
    )
}

/// Larger proven trade shapes share the existing audit-outbox byte ceiling.
const fn rl07_bounds(trade: &OneItemNpcTradeV1) -> (usize, usize) {
    if trade.sell_all
        || trade.shopping_bag.is_some()
        || trade.hireling_package.is_some()
        || trade.house_key.is_some()
    {
        (
            SELL_ALL_RL07_PAYLOAD_BYTES_MAX,
            SELL_ALL_RL07_ENVELOPE_BYTES_MAX,
        )
    } else {
        (
            NPC_TRADE_RL07_PAYLOAD_BYTES_MAX,
            NPC_TRADE_RL07_ENVELOPE_BYTES_MAX,
        )
    }
}

/// RL-07 payload gate for the trade shape: size before decode, canonical round trip, closed
/// shape and per-field bounds.
/// Oversize or invalid expanded events above the ordinary trade row report `CapacityExceeded`.
pub fn decode_npc_trade_payload(wire: &[u8]) -> Result<OneItemNpcTradeV1, AuditError> {
    over_trade_row(wire.len() > NPC_TRADE_RL07_PAYLOAD_BYTES_MAX, || {
        decode_npc_trade_payload_within(wire)
    })
}

fn over_trade_row<T>(
    over: bool,
    decode: impl FnOnce() -> Result<T, AuditError>,
) -> Result<T, AuditError> {
    match decode() {
        Err(_) if over => Err(AuditError::CapacityExceeded),
        result => result,
    }
}

fn decode_npc_trade_payload_within(wire: &[u8]) -> Result<OneItemNpcTradeV1, AuditError> {
    if wire.len() > SELL_ALL_RL07_PAYLOAD_BYTES_MAX {
        return Err(AuditError::CapacityExceeded);
    }
    let value = OneItemTransactionV1::decode(wire).map_err(|_| AuditError::InvalidInput)?;
    if value.encode_to_vec() != wire
        || value.interpretation_revision != mint::INTERPRETATION_REVISION
    {
        return Err(AuditError::InvalidInput);
    }
    let Some(OneItemOperationV1::NpcTrade(trade)) = value.operation else {
        return Err(AuditError::InvalidInput);
    };
    if wire.len() > rl07_bounds(&trade).0 {
        return Err(AuditError::CapacityExceeded);
    }
    check_extended_trade(&trade)?;
    Ok(trade)
}

/// RL-07 envelope gate for the trade shape: the shared envelope gate under the trade envelope
/// row (either admitted tuple), the payload gate, the envelope scope equal to the payload's and
/// no session, command or causation (the payload carries the CommandRef and the occurrence).
pub fn decode_npc_trade_envelope(
    wire: &[u8],
) -> Result<(EventEnvelopeV1, OneItemNpcTradeV1), AuditError> {
    over_trade_row(wire.len() > NPC_TRADE_RL07_ENVELOPE_BYTES_MAX, || {
        decode_npc_trade_envelope_within(wire)
    })
}

fn decode_npc_trade_envelope_within(
    wire: &[u8],
) -> Result<(EventEnvelopeV1, OneItemNpcTradeV1), AuditError> {
    let value = mint::decode_common_envelope_within(wire, SELL_ALL_RL07_ENVELOPE_BYTES_MAX)?;
    let trade = decode_npc_trade_payload(&value.payload)?;
    if wire.len() > rl07_bounds(&trade).1 {
        return Err(AuditError::CapacityExceeded);
    }
    let tuple = Type2EventTuple::of(value.event_schema_revision, &value.retention_profile_id)
        .ok_or(AuditError::InvalidInput)?;
    if tuple == Type2EventTuple::V1 && trade.bank_debit.is_some() {
        return Err(AuditError::InvalidInput);
    }
    if value.world_id.as_deref() != Some(trade.world_id.as_slice())
        || value.channel_id.as_deref() != Some(trade.channel_id.as_slice())
        || value.game_session_id.is_some()
        || value.command_id.is_some()
        || value.connection_generation.is_some()
        || value.causation.is_some()
    {
        return Err(AuditError::InvalidInput);
    }
    Ok((value, trade))
}

/// Envelope identity fixed before the first commit attempt (D177).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcTradeEventIdentity<'a> {
    pub event_id: [u8; 16],
    pub transaction_id: [u8; 16],
    pub occurred_at_unix_ms: i64,
    pub server_build_id: &'a str,
}

/// Build the exact immutable event bytes of one trade under `tuple`; re-decoded through both
/// gates before they are returned.
pub fn encode_npc_trade_event(
    identity: NpcTradeEventIdentity<'_>,
    trade: OneItemNpcTradeV1,
    tuple: Type2EventTuple,
) -> Result<Vec<u8>, AuditError> {
    check_uuid_v7(&identity.event_id)?;
    check_uuid_v7(&identity.transaction_id)?;
    mint::check_technical_text(identity.server_build_id)?;
    if identity.occurred_at_unix_ms <= 0 {
        return Err(AuditError::InvalidInput);
    }
    check_extended_trade(&trade)?;
    if tuple == Type2EventTuple::V1 && trade.bank_debit.is_some() {
        return Err(AuditError::InvalidInput);
    }
    let (world_id, channel_id) = (trade.world_id.clone(), trade.channel_id.clone());
    let (payload_max, envelope_max) = rl07_bounds(&trade);
    let payload = encode_bounded(
        &OneItemTransactionV1 {
            interpretation_revision: mint::INTERPRETATION_REVISION,
            operation: Some(OneItemOperationV1::NpcTrade(trade)),
        },
        payload_max,
    )?;
    let envelope = EventEnvelopeV1 {
        envelope_revision: mint::ENVELOPE_REVISION,
        event_id: identity.event_id.to_vec(),
        event_type_id: mint::EVENT_TYPE_ID,
        event_schema_revision: tuple.schema_revision(),
        durability_class: mint::DURABLE_AUDIT,
        privacy_class: mint::RESTRICTED_PLAYER_LINKED,
        retention_profile_id: tuple.retention_profile_id().into(),
        occurred_at_unix_ms: identity.occurred_at_unix_ms,
        world_id: Some(world_id),
        channel_id: Some(channel_id),
        transaction_event: Some(TransactionEventRefV1 {
            transaction_id: identity.transaction_id.to_vec(),
            ordinal: 1,
            count: 1,
        }),
        server_build_id: identity.server_build_id.into(),
        payload_sha256: Sha256::digest(&payload).to_vec(),
        payload,
        ..EventEnvelopeV1::default()
    };
    let wire = encode_bounded(&envelope, envelope_max)?;
    let (decoded, _) = decode_npc_trade_envelope(&wire)?;
    if decoded != envelope {
        return Err(AuditError::InvalidInput);
    }
    Ok(wire)
}

#[cfg(test)]
mod tests;
