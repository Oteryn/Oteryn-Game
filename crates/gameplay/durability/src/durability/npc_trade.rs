//! NPC BUY and SELL commit (NPC-TRADE-1, migration 0082; NPC-0 §5,
//! `reviews/OTERYN_GAME_NPC0_NPC_RUNTIME_SERVICE_DECISION_2026-09-30.md`; boundary gate
//! `NPC_SINGLE_TRADE_COMMIT_V1`).
//!
//! One trade writes its cause record, lines, item changes and audit event in one PostgreSQL
//! transaction. Carlos's first tutorial sale also writes its fenced quest successor.
//! - BUY (§5.3): the price `unit_price x quantity` is paid by the deterministic coin fee plan of
//!   GOLD-FEE-1a over the direct entries of the equipped main backpack (the BURN lines realize
//!   `FeeBurnCause::NpcTrade` under the trade's own record). The existing V2 owner may pay
//!   the uncovered remainder from the current eligible Account Bank; V1 remains coins-only. Change is
//!   minted as platinum then gold, and the bought item is minted as one fresh stack. Every MINT
//!   takes a new direct entry after the highest ordinal the backpack held.
//! - SELL (§5.4): one BURN of the first live stack in display order holding the offer's
//!   definition at its current revision with enough units, no contents and its default state, or
//!   the BURNs of as many such stacks as the units span, then the coin MINT of the price:
//!   crystal, platinum, gold, each only when positive, each at most 100. Free entries are
//!   counted after the burn.
//!
//! - SELL_ALL (NPC-TRADE-SELLALL-1, `commit_npc_sell_all`): the SELL of the first 20 live stacks
//!   holding the offer's definition at its current revision with no contents and its default
//!   state, each burned whole in display order, for `unit_price` per unit, under the coin MINT and
//!   free-entry rules of SELL. The stored and audited quantity is the units sold.
//!
//! Both sales take stacks out of the main backpack and of every bag inside it (migration 5227,
//! Crystal 201189f8 npc.cpp `onPlayerSellItem`). A quiver and the inboxes are not a source.
//!
//! The cause record is keyed by (occurrence, Character) forever: a replay with the same binding
//! returns the first outcome without reacquiring session authority, a changed binding conflicts.
//! Any refusal writes nothing. The caller supplies the offer from the server catalogue at the
//! bound revision. NPC-TRADE-3 admits fluid state through the existing Item subtype owner
//! and exact full native charge defaults. Subtype joins the immutable binding and audit;
//! every sale selects matching state. Nondefault timed items and contents remain refused.

use crate::durability::db::commit_semantic_read;
use oteryn_gameplay_economy::npc_trade as rules;
mod grizzly;
mod obsidian_knife;
mod pick_exchange;
mod present_exchange;
mod quest_shop;
pub mod sinatuki_exchange;
pub mod yeo;
pub use oteryn_gameplay_economy::npc_trade::{
    Entry, NpcTradeCoins, NpcTradeLine, NpcTradeLineKind,
};
use oteryn_gameplay_progression::npc_trade_achievement;

use super::account_achievement::grant_missing;
use super::character_authority::{
    ReconciledCharacterAuthority, SERVER_BUILD_ID, assert_recovery_fence,
};
use super::character_progression::numeric_u64;
use super::db::{begin_semantic_transaction, begin_type2_transaction, lock_admission_relations};
use super::item_mint::{TypedDefinitionRef, uuid_text};
use super::item_mint_audit::{
    self as mint_audit, AuditError, ITEM_LIFECYCLE_LIVE, OneItemStateV1,
    OneItemTypedDefinitionRevisionV1, Type2EventTuple, Type2Transaction, check_content_key,
    check_uuid_v7,
};
use super::item_transfer::{
    CurrentCharacterItemFence, GAMEITEM01_CONTAINER_ENTRIES_MAX, ItemDefinitionFacts,
    character_item_fence_is_current, scope_of, stack_maximum,
};
use super::item_transfer_audit::{ITEM_LIFECYCLE_RETIRED, OneItemCommandRefV1};
use super::npc_trade_audit::{
    LINE_COIN_BURN, LINE_COIN_MINT, LINE_ITEM_BURN, LINE_ITEM_MINT, NpcTradeEventIdentity,
    OneItemNpcTradeCauseV1, OneItemNpcTradeLineV1, OneItemNpcTradeV1, SIDE_BUY, SIDE_EXCHANGE,
    SIDE_SELL, encode_npc_trade_event,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::CharacterId;
use crate::domain::currency::{COIN_DEFINITION_FAMILY, Coin};
use crate::foundation::{CommandRef, WorldId};
use sha2::{Digest, Sha256};
use sqlx::Row;

type Result<T> = std::result::Result<T, NpcTradeError>;
const REQUEST_BINDING_VERSION: u8 = 1;
mod hireling;
pub(super) mod item_currency;
mod quest_access;
pub(super) mod sell_hireling;
mod shop_kit;
pub(super) mod shop_options;
pub use hireling::{HirelingPackageSelection, HirelingTradeSelection};
pub use item_currency::ItemCurrencyPayment;
pub use shop_options::SHOPPING_BAG_KEY;

#[derive(Default)]
struct TradeCommitOptions<'a> {
    sell_all: bool,
    hireling: Option<hireling::Extra>,
    weights: Option<&'a dyn super::item_transfer::ItemWeightLookup>,
    currency: Option<ItemDefinitionFacts>,
    /// Source coordinates captured from the exact live NPC by the normal trade caller.
    yasir_position: Option<(u16, u16, i8)>,
    yeo_position: Option<(u16, u16, i8)>,
    shop_premium: Option<&'a dyn super::bed_regen::BedPremiumGate>,
    /// The furniture inside every bought decoration kit of an ordinary shop.
    kit_target: Option<TypedDefinitionRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcTradeSide {
    Buy,
    Sell,
    Exchange,
}

impl NpcTradeSide {
    const fn code(self) -> u32 {
        match self {
            Self::Buy => SIDE_BUY,
            Self::Sell => SIDE_SELL,
            Self::Exchange => SIDE_EXCHANGE,
        }
    }
}

/// `NpcTradeCause {npc, offer, side, occurrence}` (§5.5): the NPC's catalogue key, the offer's
/// index at the bound catalogue revision, the side and the command 8 occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcTradeCause {
    pub npc_key: String,
    pub catalogue_revision: u64,
    pub offer_index: u32,
    pub side: NpcTradeSide,
    pub occurrence: [u8; 16],
}

/// One trade. The TransactionId, EventId, time and output identities are fixed before the first
/// attempt and reused on every retry of the same occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcTradeRequest {
    pub shopping_bag: Option<ItemDefinitionFacts>,
    pub include_equipped: bool,
    /// NPC-TRADE-3: None is ordinary/default; Some(0) is an empty fluid container.
    pub fluid_subtype: Option<u8>,
    /// Proven full native default charges; a missing timed row denotes this default.
    pub full_charges: Option<u16>,
    pub cause: NpcTradeCause,
    /// The command 8 the occurrence is bound to (one occurrence per CommandRef).
    pub command: CommandRef,
    /// The intent's quantity (1..=100) and the server's unit price at the bound revision.
    pub quantity: u32,
    pub unit_price: u64,
    /// The offer's count per unit: a stackable offer trades `quantity x count` units in one stack.
    pub offer_count: u32,
    /// The offer's item definition at its current revision; never a coin.
    pub item: ItemDefinitionFacts,
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub occurred_at_unix_ms: i64,
    /// BUY: platinum change, gold change, bought item. SELL: crystal, platinum, gold. A slot the
    /// trade does not need stays unused.
    pub output_item_instance_ids: [[u8; 16]; 3],
    pub coins: NpcTradeCoins,
    /// The equipped main backpack's definition: its declared capacity bounds the outputs.
    pub backpack: ItemDefinitionFacts,
}

const fn line_kind_code(kind: NpcTradeLineKind) -> u32 {
    match kind {
        NpcTradeLineKind::CoinBurn => LINE_COIN_BURN,
        NpcTradeLineKind::CoinMint => LINE_COIN_MINT,
        NpcTradeLineKind::ItemBurn => LINE_ITEM_BURN,
        NpcTradeLineKind::ItemMint => LINE_ITEM_MINT,
    }
}

fn line_kind_of(code: i16) -> Option<NpcTradeLineKind> {
    [
        NpcTradeLineKind::CoinBurn,
        NpcTradeLineKind::CoinMint,
        NpcTradeLineKind::ItemBurn,
        NpcTradeLineKind::ItemMint,
    ]
    .into_iter()
    .find(|kind| i64::from(line_kind_code(*kind)) == i64::from(code))
}

const fn line_is_burn(kind: NpcTradeLineKind) -> bool {
    matches!(
        kind,
        NpcTradeLineKind::CoinBurn | NpcTradeLineKind::ItemBurn
    )
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedNpcTrade {
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub character_id: CharacterId,
    pub side: NpcTradeSide,
    pub total_gold_units: u64,
    pub burned_gold_units: u64,
    pub minted_gold_units: u64,
    /// In order: every BURN line, then every MINT line.
    pub lines: Vec<NpcTradeLine>,
}

/// The intent a committed trade answered (NPC-TRADE-2 replay first): what command 8 named and the
/// server price it was charged at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcTradeReceipt {
    pub item_currency: bool,
    pub packed: bool,
    pub include_equipped: bool,
    pub npc_key: String,
    pub catalogue_revision: u64,
    pub offer_index: u32,
    pub side: NpcTradeSide,
    pub quantity: u32,
    pub unit_price: u64,
    /// A sell-all (NPC-TRADE-SELLALL-1): `quantity` is the units it sold.
    pub sell_all: bool,
}

#[cfg(feature = "test-support")]
tokio::task_local! {
    static LOSE_NPC_TRADE_ACK: std::cell::Cell<bool>;
}

/// Drop the acknowledgement of one trade that PostgreSQL has committed.
#[cfg(feature = "test-support")]
pub async fn with_lost_npc_trade_ack<F: std::future::Future>(operation: F) -> (F::Output, bool) {
    LOSE_NPC_TRADE_ACK
        .scope(std::cell::Cell::new(false), async {
            let outcome = operation.await;
            (outcome, LOSE_NPC_TRADE_ACK.with(std::cell::Cell::get))
        })
        .await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpcTradeOutcome {
    Committed(CommittedNpcTrade),
    /// The occurrence already committed with the same binding: its first outcome.
    AlreadyCommitted(CommittedNpcTrade),
}

#[derive(Debug)]
pub enum NpcTradeError {
    InvalidInput,
    /// The complete Character item fence is not current.
    AuthorityRejected,
    /// No equipped main backpack.
    NoBackpack,
    /// BUY: the eligible coins do not cover the price.
    InsufficientFunds,
    /// BUY: more than 20 coin stacks would be burned.
    CapacityExceeded,
    /// The outputs do not fit the backpack's free entries after the burn.
    DoesNotFit,
    /// SELL: no direct entry holds the offer's item as §5.4 requires.
    ItemNotFound,
    /// A server-owned condition attached to this NPC offer is not currently satisfied.
    RequirementNotMet,
    /// The occurrence committed with another binding.
    ConflictingOccurrence,
    /// The CommandRef or a retry-local identity is already used by another trade.
    ConflictingCandidate,
    Unavailable(DurabilityError),
}

impl From<DurabilityError> for NpcTradeError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

impl From<sqlx::Error> for NpcTradeError {
    fn from(error: sqlx::Error) -> Self {
        Self::Unavailable(error.into())
    }
}

impl From<AuditError> for NpcTradeError {
    fn from(error: AuditError) -> Self {
        match error {
            AuditError::CapacityExceeded => Self::CapacityExceeded,
            _ => Self::InvalidInput,
        }
    }
}

impl std::fmt::Display for NpcTradeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput => formatter.write_str("invalid NPC trade input"),
            Self::AuthorityRejected => formatter.write_str("NPC trade authority is not current"),
            Self::NoBackpack => formatter.write_str("NPC trade needs an equipped backpack"),
            Self::InsufficientFunds => formatter.write_str("insufficient coins for the NPC trade"),
            Self::CapacityExceeded => formatter.write_str("NPC trade needs too many coin stacks"),
            Self::DoesNotFit => formatter.write_str("NPC trade outputs do not fit the backpack"),
            Self::ItemNotFound => formatter.write_str("no item to sell"),
            Self::RequirementNotMet => formatter.write_str("NPC trade requirement is not met"),
            Self::ConflictingOccurrence => {
                formatter.write_str("NPC trade occurrence was reused with a different binding")
            }
            Self::ConflictingCandidate => {
                formatter.write_str("NPC trade identity is already used by another trade")
            }
            Self::Unavailable(error) => write!(formatter, "NPC trade storage failed: {error:?}"),
        }
    }
}

use oteryn_gameplay_content::content::npc_catalogue::quest_shops::{
    ALBINIUS, BLANK_IMBUEMENT_SCROLL, FORGOTTEN_KNOWLEDGE,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::durability) struct PurchaseRules {
    pub(in crate::durability) yasir: &'static str,
    pub(in crate::durability) chip: &'static str,
    pub(in crate::durability) chip_event: &'static str,
    pub(in crate::durability) monk_promoter: &'static str,
    pub(in crate::durability) phoenix_npc: &'static str,
    pub(in crate::durability) henricus: &'static str,
    pub(in crate::durability) henricus_service: &'static str,
    pub(in crate::durability) twist_service: &'static str,
    fluid_containers: [&'static str; 7],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(in crate::durability) static PURCHASE_RULES: std::sync::LazyLock<PurchaseRules> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/services/trade/purchase-rules.json"
        ))
        .expect("invalid services/trade/purchase-rules.json")
    });

pub fn yasir() -> &'static str {
    PURCHASE_RULES.yasir
}

#[test]
fn loads_purchase_rules() {
    assert!(
        oteryn_gameplay_items::imbuement::BLANK_IMBUEMENT_SCROLL_GOLD > 0
            && PURCHASE_RULES
                .fluid_containers
                .iter()
                .all(|key| key.starts_with("oteryn:item."))
    );
}

fn is_albinius_blank_scroll(request: &NpcTradeRequest) -> bool {
    request.cause.npc_key == ALBINIUS
        && request.cause.side == NpcTradeSide::Buy
        && request.item.definition.production_key == BLANK_IMBUEMENT_SCROLL
        && request.quantity == 1
        && request.offer_count == 1
        && request.unit_price == oteryn_gameplay_items::imbuement::BLANK_IMBUEMENT_SCROLL_GOLD
}

async fn albinius_blank_scroll_gate(
    tx: &mut Type2Transaction<'_>,
    character: CharacterId,
    premium: Option<&dyn super::bed_regen::BedPremiumGate>,
) -> std::result::Result<bool, DurabilityError> {
    let Some(premium) = premium else {
        return Ok(false);
    };
    let account: Option<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT root.account_id FROM game_character_roots root \
          JOIN game_character_quest_states quest USING(character_id) \
          WHERE root.character_id=encode($1,'hex')::uuid AND quest.quest_key=$2 \
            AND quest.completed_character_revision IS NOT NULL",
    )
    .bind(character.as_bytes().as_slice())
    .bind(FORGOTTEN_KNOWLEDGE)
    .fetch_optional(&mut ***tx)
    .await?;
    match account {
        Some(account) => premium.current(tx, *account.as_bytes()).await,
        None => Ok(false),
    }
}

impl std::error::Error for NpcTradeError {}

/// The units one trade moves (§5.3/§5.4): a stackable offer `quantity x count` within the stack
/// maximum; a non-stackable offer exactly one item.
fn item_units(request: &NpcTradeRequest) -> Result<u32> {
    let (maximum, stackable) =
        stack_maximum(request.item.stack).map_err(|_| NpcTradeError::InvalidInput)?;
    rules::item_units(request.quantity, request.offer_count, maximum, stackable).map_err(Into::into)
}

fn is_coin(definition: &TypedDefinitionRef) -> bool {
    definition.family == COIN_DEFINITION_FAMILY
        && Coin::from_production_key(&definition.production_key).is_some()
}

/// Closed request shape: identities, price bounds, the coin definitions, a non-coin item and a
/// backpack declaring a capacity within `GAMEITEM01-CONTAINER-ENTRIES-MAX`. A sell-all names one
/// unit of a count-1 SELL offer; its total and units come from the plan (`None` here).
fn validate(request: &NpcTradeRequest, sell_all: bool) -> Result<Option<(u64, u32)>> {
    if request.cause.side == NpcTradeSide::Exchange {
        if request.cause.npc_key == EXCHANGES.uzgod {
            obsidian_knife::validate(request, sell_all)?;
        } else if request.cause.npc_key == EXCHANGES.seymour {
            present_exchange::validate(request, sell_all)?;
        } else if request.cause.npc_key == sinatuki_exchange::NPC {
            sinatuki_exchange::validate(request, sell_all)?;
        } else {
            pick_exchange::validate(request, sell_all)?;
        }
    }
    validate_sell_bound(
        request,
        sell_all,
        rules::NPC_TRADE_SELL_GOLD_UNITS_MAX,
        false,
    )
}

// Preserve the original single-stack validator for legacy recipes and callers.
fn validate_extended(request: &NpcTradeRequest, sell_all: bool) -> Result<Option<(u64, u32)>> {
    if sell_all
        || request.cause.side == NpcTradeSide::Exchange
        || (request.quantity <= rules::NPC_TRADE_QUANTITY_MAX && item_units(request).is_ok())
    {
        return validate(request, sell_all);
    }
    validate_sell_bound(request, false, rules::NPC_TRADE_SELL_GOLD_UNITS_MAX, true)
}

fn validate_sell_bound(
    request: &NpcTradeRequest,
    sell_all: bool,
    sell_max: u64,
    bulk: bool,
) -> Result<Option<(u64, u32)>> {
    // The trade record keeps one fluid or charge state. Every item of the trade has that state,
    // and each is an instance of its own.
    if request.fluid_subtype.is_some()
        && (request.fluid_subtype.is_some_and(|s| s > 20)
            || request.offer_count != 1
            || request.item.stack != super::item_transfer::ItemStackClass::NonStackable
            || !PURCHASE_RULES
                .fluid_containers
                .contains(&request.item.definition.production_key.as_str()))
    {
        return Err(NpcTradeError::InvalidInput);
    }
    if request.full_charges.is_some()
        && (request.full_charges == Some(0)
            || request.fluid_subtype.is_some()
            || request.offer_count != 1
            || request.item.stack != super::item_transfer::ItemStackClass::NonStackable)
    {
        return Err(NpcTradeError::InvalidInput);
    }
    shop_options::validate(request, sell_all)?;
    let cause = &request.cause;
    let priced = if sell_all {
        if cause.side != NpcTradeSide::Sell
            || request.quantity != 1
            || request.offer_count != 1
            || request.unit_price > sell_max
        {
            return Err(NpcTradeError::InvalidInput);
        }
        None
    } else {
        Some(if cause.side == NpcTradeSide::Buy {
            if bulk {
                rules::trade_total_for(true, request.quantity, request.unit_price)?
            } else {
                rules::trade_total(true, request.quantity, request.unit_price)?
            }
        } else {
            let total = request
                .unit_price
                .checked_mul(u64::from(request.quantity))
                .ok_or(NpcTradeError::InvalidInput)?;
            let quantity_maximum = if bulk {
                rules::NPC_TRADE_BULK_QUANTITY_MAX
            } else {
                rules::NPC_TRADE_QUANTITY_MAX
            };
            if !(1..=quantity_maximum).contains(&request.quantity) || total > sell_max {
                return Err(NpcTradeError::InvalidInput);
            }
            total
        })
    };
    let ids = [request.transaction_id, request.event_id]
        .into_iter()
        .chain(request.output_item_instance_ids)
        .collect::<Vec<_>>();
    let distinct = ids
        .iter()
        .enumerate()
        .all(|(index, id)| !ids[..index].contains(id));
    let coin = |definition: &TypedDefinitionRef, coin: Coin| {
        definition.family == COIN_DEFINITION_FAMILY
            && definition.production_key == coin.production_key()
            && check_content_key(&definition.revision_ref).is_ok()
    };
    let definition = &request.item.definition;
    if check_content_key(&cause.npc_key).is_err()
        || check_uuid_v7(&cause.occurrence).is_err()
        || ids.iter().any(|id| check_uuid_v7(id).is_err())
        || !distinct
        || request.occurred_at_unix_ms <= 0
        || !coin(&request.coins.gold, Coin::Gold)
        || !coin(&request.coins.platinum, Coin::Platinum)
        || !coin(&request.coins.crystal, Coin::Crystal)
        || is_coin(definition)
        || definition.family.is_empty()
        || definition.family.len() > 128
        || check_content_key(&definition.production_key).is_err()
        || check_content_key(&definition.revision_ref).is_err()
        || !request
            .backpack
            .container_capacity
            .is_some_and(|capacity| (1..=GAMEITEM01_CONTAINER_ENTRIES_MAX).contains(&capacity))
    {
        return Err(NpcTradeError::InvalidInput);
    }
    match priced {
        Some(total) => {
            let units = if request.shopping_bag.is_some() {
                let (maximum, stackable) =
                    stack_maximum(request.item.stack).map_err(|_| NpcTradeError::InvalidInput)?;
                let units = shop_options::item_units(request, maximum, stackable)?;
                if usize::try_from(units.div_ceil(maximum))
                    .map_or(true, |stacks| stacks > rules::NPC_PACKED_STACKS_MAX)
                {
                    return Err(NpcTradeError::CapacityExceeded);
                }
                units
            } else if bulk {
                let (maximum, stackable) =
                    stack_maximum(request.item.stack).map_err(|_| NpcTradeError::InvalidInput)?;
                shop_options::item_units(request, maximum, stackable)?
            } else {
                item_units(request)?
            };
            Ok(Some((total, units)))
        }
        None => Ok(None),
    }
}

/// SHA-256 over the semantic request: the cause, the CommandRef, the Character, its World, the
/// quantity, the price and the offer's item. The TransactionId, EventId, time and output
/// identities are retry-local and excluded. A sell-all appends one marker byte, so a trade's
/// binding never equals a sell-all's.
fn request_binding(
    fence: &CurrentCharacterItemFence,
    world_id: WorldId,
    request: &NpcTradeRequest,
    sell_all: bool,
) -> Vec<u8> {
    let text = |digest: &mut Sha256, value: &str| {
        digest.update(u32::try_from(value.len()).unwrap_or(u32::MAX).to_be_bytes());
        digest.update(value.as_bytes());
    };
    let cause = &request.cause;
    let mut digest = Sha256::new();
    digest.update([REQUEST_BINDING_VERSION]);
    text(&mut digest, &cause.npc_key);
    digest.update(cause.catalogue_revision.to_be_bytes());
    digest.update(cause.offer_index.to_be_bytes());
    digest.update(cause.side.code().to_be_bytes());
    digest.update(cause.occurrence);
    digest.update(request.command.game_session_id().as_bytes());
    digest.update(request.command.command_id().get().to_be_bytes());
    digest.update(fence.character_id.as_bytes());
    digest.update(world_id.as_bytes());
    digest.update(request.quantity.to_be_bytes());
    digest.update(request.unit_price.to_be_bytes());
    digest.update(request.offer_count.to_be_bytes());
    let item = &request.item.definition;
    text(&mut digest, &item.family);
    text(&mut digest, &item.production_key);
    text(&mut digest, &item.revision_ref);
    if sell_all {
        digest.update([1]);
    }
    if let Some(bag) = &request.shopping_bag {
        digest.update(b"oteryn:npc-packed-buy:v1");
        text(&mut digest, &bag.definition.revision_ref);
    }
    if request.include_equipped {
        digest.update(b"oteryn:npc-equipped-sell-all:v1");
    }
    if let Some(subtype) = request.fluid_subtype {
        digest.update(b"oteryn:npc-fluid:v1");
        digest.update([subtype]);
    }
    if let Some(charges) = request.full_charges {
        digest.update(b"oteryn:npc-charges:v1");
        digest.update(charges.to_be_bytes());
    }
    digest.finalize().to_vec()
}

fn bind_yasir_position(binding: Vec<u8>, position: Option<(u16, u16, i8)>) -> Vec<u8> {
    let Some((x, y, z)) = position else {
        return binding;
    };
    Sha256::new()
        .chain_update(b"oteryn:npc-trade-yasir-position:v1\0")
        .chain_update(binding)
        .chain_update(x.to_be_bytes())
        .chain_update(y.to_be_bytes())
        .chain_update(z.to_be_bytes())
        .finalize()
        .to_vec()
}

fn selected_yasir_position(
    day: &oteryn_gameplay_world_change::daily::DailyWorldChanges,
    position: (u16, u16, i8),
) -> bool {
    oteryn_gameplay_world_change::owner::is_active(day, "oriental_trader")
        && day
            .oriental_trader
            .is_some_and(|town| town.yasir_position() == position)
}

/// Existing physical NPC placement and the committed reset owner must agree. A cached
/// conversation or retained callback cannot authorize an inactive or different ship.
async fn yasir_permitted(
    tx: &mut Type2Transaction<'_>,
    world: WorldId,
    npc: &str,
    position: Option<(u16, u16, i8)>,
) -> std::result::Result<bool, DurabilityError> {
    if npc != PURCHASE_RULES.yasir {
        return Ok(true);
    }
    let Some(position) = position else {
        return Ok(false);
    };
    let epoch: Option<String> = sqlx::query_scalar(
        "SELECT reset_epoch::text FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid"
    ).bind(world.as_bytes().as_slice()).fetch_optional(&mut ***tx).await?;
    let Some(epoch) = epoch else {
        return Ok(false);
    };
    let epoch = epoch
        .parse()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(super::world_event::changes::load(tx, world, epoch)
        .await?
        .is_some_and(|day| selected_yasir_position(&day, position)))
}

/// The trade materialized from the locked before-state.
struct Plan {
    lines: Vec<NpcTradeLine>,
    burned_gold_units: u64,
    minted_gold_units: u64,
    bank_debit_gold_units: u64,
    bank_debit: Option<super::item_fee_burn_audit::OneItemFeeBankDebitV1>,
    /// The bought or sold item.
    item_instance_id: [u8; 16],
}

fn plan_input(request: &NpcTradeRequest) -> rules::PlanInput<'_> {
    rules::PlanInput {
        item: &request.item,
        coins: &request.coins,
        output_item_instance_ids: request.output_item_instance_ids,
    }
}

impl From<rules::PlanError> for NpcTradeError {
    fn from(error: rules::PlanError) -> Self {
        match error {
            rules::PlanError::InvalidInput => Self::InvalidInput,
            rules::PlanError::InvalidState => {
                Self::Unavailable(DurabilityError::InvalidStoredState)
            }
            rules::PlanError::InsufficientFunds => Self::InsufficientFunds,
            rules::PlanError::CapacityExceeded => Self::CapacityExceeded,
            rules::PlanError::DoesNotFit => Self::DoesNotFit,
            rules::PlanError::ItemNotFound => Self::ItemNotFound,
        }
    }
}

impl From<rules::Plan> for Plan {
    fn from(plan: rules::Plan) -> Self {
        Self {
            lines: plan.lines,
            burned_gold_units: plan.burned_gold_units,
            minted_gold_units: plan.minted_gold_units,
            bank_debit_gold_units: plan.bank_debit_gold_units,
            bank_debit: None,
            item_instance_id: plan.item_instance_id,
        }
    }
}

fn plan_buy(
    request: &NpcTradeRequest,
    total: u64,
    units: u32,
    capacity: usize,
    entries: &[Entry],
    tuple: Type2EventTuple,
    junior: bool,
) -> Result<Plan> {
    Ok(rules::plan_buy_with_packaging(
        &plan_input(request),
        total,
        units,
        capacity,
        entries,
        tuple != Type2EventTuple::V1 && !junior,
        request.shopping_bag.is_some(),
    )?
    .into())
}

async fn buy_weight_bounds(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    weights: &dyn super::item_transfer::ItemWeightLookup,
) -> Result<(u64, u64)> {
    let carried = super::item_loop_move::carried_weight(
        tx,
        fence.character_id,
        *fence.runtime_scope.world_id().as_bytes(),
        weights,
    )
    .await
    .map_err(|_| NpcTradeError::CapacityExceeded)?;
    let capacity = super::item_transfer::read_derived_transfer_capacity_centi_oz(
        tx,
        fence.character_id,
        weights,
    )
    .await?;
    Ok((carried, capacity))
}

fn buy_weight_fits(
    (carried, capacity): (u64, u64),
    required: u64,
    plan: &Plan,
    request: &NpcTradeRequest,
    weights: &dyn super::item_transfer::ItemWeightLookup,
) -> Result<()> {
    let mut paid_weight = 0_u64;
    let mut change_weight = 0_u64;
    for line in &plan.lines {
        let definition = match (line.kind, line.coin) {
            (_, Some(coin)) => request.coins.of(coin),
            (NpcTradeLineKind::ItemBurn, None) if yeo::matches(request) => yeo::shrimp_definition(),
            _ => continue,
        };
        let weight = u64::from(
            weights
                .weight_of(definition)
                .map_err(|_| NpcTradeError::InvalidInput)?,
        );
        if matches!(
            line.kind,
            NpcTradeLineKind::CoinBurn | NpcTradeLineKind::ItemBurn
        ) {
            paid_weight = paid_weight
                .checked_add(weight * u64::from(line.quantity_before - line.quantity_after))
                .ok_or(NpcTradeError::CapacityExceeded)?;
        } else if line.kind == NpcTradeLineKind::CoinMint {
            change_weight = change_weight
                .checked_add(weight * u64::from(line.quantity_after))
                .ok_or(NpcTradeError::CapacityExceeded)?;
        }
    }
    if carried
        .checked_sub(paid_weight)
        .and_then(|weight| weight.checked_add(required))
        .and_then(|weight| weight.checked_add(change_weight))
        .is_none_or(|weight| weight > capacity)
    {
        return Err(NpcTradeError::DoesNotFit);
    }
    Ok(())
}

fn plan_sell(
    request: &NpcTradeRequest,
    total: u64,
    units: u32,
    capacity: usize,
    (entries, stock): (&[Entry], &[Entry]),
) -> Result<Plan> {
    let input = plan_input(request);
    Ok(rules::plan_sell_for(&input, total, units, capacity, entries, stock)?.into())
}

/// A sell-all's plan with its total and the units it sells.
fn plan_sell_all(
    request: &NpcTradeRequest,
    capacity: usize,
    entries: &[Entry],
    stock: &[Entry],
) -> Result<(Plan, u64, u32)> {
    let input = plan_input(request);
    let (plan, units) = rules::plan_sell_all(&input, request.unit_price, capacity, entries, stock)?;
    let total = plan.minted_gold_units;
    Ok((plan.into(), total, units))
}

/// Takes the occurrence's trade lock: a commit and a replay read of one occurrence serialize.
async fn lock_occurrence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    occurrence: &[u8; 16],
) -> std::result::Result<(), sqlx::Error> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
           'oteryn:npc-trade:' || encode($1,'hex'), 0))",
    )
    .bind(occurrence.as_slice())
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

impl DurabilityRoot {
    /// NPC-TRADE-2 replay first: the intent the trade of `command` of the Character
    /// `character_id` answered when it committed as `occurrence`, else `None`. The occurrence lock
    /// waits for any in-flight attempt, so `None` proves nothing committed for it; a trade of the
    /// command committed as another occurrence (the occurrence binds the intent's NPC actor) is
    /// `ConflictingOccurrence`. Read-only; never reacquires session authority.
    pub async fn read_npc_trade(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        command: CommandRef,
        occurrence: [u8; 16],
    ) -> Result<Option<NpcTradeReceipt>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| NpcTradeError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_occurrence(&mut tx, &occurrence).await?;
                    let Some(row) = sqlx::query(
                        "SELECT occurrence_id::text, npc_key, catalogue_revision::text, \
                                offer_index, side, quantity, unit_price::text, sell_all, shopping_bag_item_id IS NOT NULL AS packed, include_equipped, \
                                currency_key IS NOT NULL AS item_currency \
                           FROM game_npc_trades \
                          WHERE game_session_id = encode($1,'hex')::uuid \
                            AND command_id = $2::text::numeric(20,0) \
                            AND character_id = encode($3,'hex')::uuid",
                    )
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .bind(character_id.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?
                    else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    if uuid_text(&row.try_get::<String, _>("occurrence_id")?)? != occurrence {
                        return Ok(Err(NpcTradeError::ConflictingOccurrence));
                    }
                    let side = match row.try_get::<i16, _>("side")? {
                        1 => NpcTradeSide::Buy,
                        2 => NpcTradeSide::Sell,
                        3 => NpcTradeSide::Exchange,
                        _ => return Err(DurabilityError::InvalidStoredState),
                    };
                    let receipt = NpcTradeReceipt {
                        item_currency: row.try_get("item_currency")?,
                        packed: row.try_get("packed")?,
                        include_equipped: row.try_get("include_equipped")?,
                        npc_key: row.try_get("npc_key")?,
                        catalogue_revision: numeric_u64(&row, "catalogue_revision")?,
                        offer_index: u32::try_from(row.try_get::<i32, _>("offer_index")?)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                        side,
                        quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                        unit_price: numeric_u64(&row, "unit_price")?,
                        sell_all: row.try_get("sell_all")?,
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(Some(receipt)))
                })
            })
            .await?
    }

    /// Commit one NPC trade under the complete current Character item fence (see the module
    /// documentation). An occurrence that already committed returns its first outcome under the
    /// current recovery fence; a changed binding conflicts. Any error writes nothing.
    pub async fn commit_npc_trade(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: NpcTradeRequest,
    ) -> Result<NpcTradeOutcome> {
        self.commit_trade(
            authority,
            node,
            fence,
            request,
            TradeCommitOptions::default(),
        )
        .await
    }

    /// Commit a live shop purchase with the active content's carry-weight lookup. With a
    /// `kit_target`, `request.item` is the decoration kit and the shop's offer is the target.
    #[allow(
        clippy::too_many_arguments,
        reason = "shop writes take separate item, placement and Premium proofs"
    )]
    pub async fn commit_npc_shop_buy(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: NpcTradeRequest,
        weights: &dyn super::item_transfer::ItemWeightLookup,
        yasir_position: Option<(u16, u16, i8)>,
        shop_premium: Option<&dyn super::bed_regen::BedPremiumGate>,
        kit_target: Option<TypedDefinitionRef>,
    ) -> Result<NpcTradeOutcome> {
        if request.cause.side != NpcTradeSide::Buy
            || yasir_position.is_some_and(|source| {
                request.cause.npc_key != PURCHASE_RULES.yasir || !(0..=15).contains(&source.2)
            })
        {
            return Err(NpcTradeError::InvalidInput);
        }
        self.commit_trade(
            authority,
            node,
            fence,
            request,
            TradeCommitOptions {
                weights: Some(weights),
                yasir_position,
                shop_premium,
                kit_target,
                ..TradeCommitOptions::default()
            },
        )
        .await
    }

    /// The normal NPC caller supplies Yasir's actual source-coordinate placement.
    /// All current Character/node/scope fences and the daily prerequisite are checked
    /// inside the same item transaction; historical receipts precede the live gate.
    pub async fn commit_yasir_trade(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: NpcTradeRequest,
        source_position: (u16, u16, i8),
        sell_all: bool,
    ) -> Result<NpcTradeOutcome> {
        if request.cause.npc_key != PURCHASE_RULES.yasir || !(0..=15).contains(&source_position.2) {
            return Err(NpcTradeError::InvalidInput);
        }
        self.commit_trade(
            authority,
            node,
            fence,
            request,
            TradeCommitOptions {
                sell_all,
                yasir_position: Some(source_position),
                ..TradeCommitOptions::default()
            },
        )
        .await
    }

    /// Si, Ariki! when Yasir's trade window opens (Crystal `201189f8` `yasir.lua:820,826`), under
    /// the complete current Character item fence of the talk `command` and his committed daily
    /// placement at `source_position`, in one transaction. A held key writes nothing, so repeated
    /// opens and a later committed trade grant it once.
    pub async fn grant_yasir_trade_open(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        source_position: (u16, u16, i8),
    ) -> Result<()> {
        if !(0..=15).contains(&source_position.2) {
            return Err(NpcTradeError::InvalidInput);
        }
        let (world_id, channel_id) =
            scope_of(&fence).map_err(|_| NpcTradeError::AuthorityRejected)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| NpcTradeError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if !character_item_fence_is_current(
                        &mut tx,
                        &node,
                        &fence,
                        command,
                        fence.character_id,
                        *world_id.as_bytes(),
                        *channel_id.as_bytes(),
                    )
                    .await?
                    {
                        return Ok(Err(NpcTradeError::AuthorityRejected));
                    }
                    if !yasir_permitted(
                        &mut tx,
                        world_id,
                        PURCHASE_RULES.yasir,
                        Some(source_position),
                    )
                    .await?
                    {
                        return Ok(Err(NpcTradeError::RequirementNotMet));
                    }
                    // One open source per Character on each account it belongs to: after a
                    // Bazaar transfer the new account earns its own award.
                    let account: sqlx::types::Uuid = sqlx::query_scalar(
                        "SELECT account_id FROM game_character_roots \
                          WHERE character_id = encode($1,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_one(&mut **tx)
                    .await?;
                    let source =
                        [fence.character_id.as_bytes().as_slice(), account.as_bytes()].concat();
                    grant_missing(
                        &mut tx,
                        fence.character_id,
                        &npc_trade_achievement::keys(PURCHASE_RULES.yasir),
                        npc_trade_achievement::OPEN_SOURCE_KIND,
                        &source,
                    )
                    .await?;
                    tx.commit(deadline).await?;
                    Ok(Ok(()))
                })
            })
            .await?
    }

    /// Commit one sell-all (NPC-TRADE-SELLALL-1, see the module documentation) of a count-1 SELL
    /// offer: `request.quantity` is 1 and `unit_price` the price per unit. The replay, refusal
    /// and conflict rules of `commit_npc_trade` apply unchanged.
    pub async fn commit_npc_sell_all(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: NpcTradeRequest,
    ) -> Result<NpcTradeOutcome> {
        self.commit_trade(
            authority,
            node,
            fence,
            request,
            TradeCommitOptions {
                sell_all: true,
                ..TradeCommitOptions::default()
            },
        )
        .await
    }

    /// Settle an authored item price in the same fenced transaction and receipt as a gold trade.
    pub async fn commit_npc_item_currency_trade(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: NpcTradeRequest,
        payment: ItemCurrencyPayment<'_>,
    ) -> Result<NpcTradeOutcome> {
        let ItemCurrencyPayment {
            currency,
            sell_all,
            weights,
            yasir_position,
        } = payment;
        let definition = &currency.definition;
        let (maximum, stackable) =
            stack_maximum(currency.stack).map_err(|_| NpcTradeError::InvalidInput)?;
        if !stackable
            || !(1..=100).contains(&maximum)
            || currency.container_capacity.is_some()
            || definition.family != COIN_DEFINITION_FAMILY
            || is_coin(definition)
            || check_content_key(&definition.production_key).is_err()
            || check_content_key(&definition.revision_ref).is_err()
            || definition.production_key == request.item.definition.production_key
            || !(1..=item_currency::UNITS_MAX).contains(&request.unit_price)
            || request.shopping_bag.is_some()
            || request.include_equipped
            || request.cause.side == NpcTradeSide::Exchange
            || request.cause.npc_key == yeo::NPC
            || super::house_hireling::npc_identity(&request.cause.npc_key).is_some()
            || yasir_position.is_some_and(|source| {
                request.cause.npc_key != PURCHASE_RULES.yasir || !(0..=15).contains(&source.2)
            })
        {
            return Err(NpcTradeError::InvalidInput);
        }
        self.commit_trade(
            authority,
            node,
            fence,
            request,
            TradeCommitOptions {
                sell_all,
                weights: Some(weights),
                yasir_position,
                currency: Some(currency),
                ..TradeCommitOptions::default()
            },
        )
        .await
    }

    async fn commit_trade(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: NpcTradeRequest,
        options: TradeCommitOptions<'_>,
    ) -> Result<NpcTradeOutcome> {
        let TradeCommitOptions {
            sell_all,
            hireling,
            weights,
            currency,
            yasir_position,
            yeo_position,
            shop_premium,
            kit_target,
        } = options;
        let (world_id, channel_id) = if let Some(source) = &hireling {
            source.validate(&request, sell_all)?;
            (fence.runtime_scope.world_id(), source.channel())
        } else {
            scope_of(&fence).map_err(|_| NpcTradeError::AuthorityRejected)?
        };
        let hireling_sell = sell_hireling::selected(hireling.as_ref(), &request);
        if (request.shopping_bag.is_some() && weights.is_none())
            || (hireling.is_some() && (request.shopping_bag.is_some() || request.include_equipped))
        {
            return Err(NpcTradeError::InvalidInput);
        }
        if let Some(target) = &kit_target {
            shop_kit::validate(&request, target)?;
        }
        let priced = if hireling_sell {
            sell_hireling::validate(&request, sell_all)?
        } else {
            validate_extended(&request, sell_all)?
        };
        let mut binding = bind_yasir_position(
            request_binding(&fence, world_id, &request, sell_all),
            yasir_position,
        );
        binding = yeo::bind(binding, yeo_position);
        if let Some(currency) = &currency {
            binding = item_currency::bind(binding, &currency.definition);
        }
        if let Some(source) = &hireling {
            binding = source.bind(binding);
        }
        if let Some(target) = &kit_target {
            binding = shop_kit::bind(binding, target);
        }
        let offered = shop_kit::offered(&request, kit_target.as_ref());
        let recovery = authority
            .record_for(self)
            .map_err(|_| NpcTradeError::AuthorityRejected)?;
        let node = node.clone();

        let mut weight_context = weights;
        self.issue_payment_pass()
            .await?
            .run_with_context(&mut weight_context,move |holder, deadline, weights| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let occurrence = request.cause.occurrence;
                    lock_occurrence(&mut tx, &occurrence).await?;

                    if let Some(committed) =
                        load_trade(&mut tx, &occurrence, fence.character_id, &binding).await?
                    {
                        let committed = match committed {
                            Ok(committed) => committed,
                            Err(error) => return Ok(Err(error)),
                        };
                        tx.commit(deadline).await?;
                        return Ok(Ok(NpcTradeOutcome::AlreadyCommitted(committed)));
                    }
                    let [first, second, third] = request.output_item_instance_ids;
                    let identity_reused: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_npc_trades \
                                         WHERE transaction_id = encode($1,'hex')::uuid \
                                            OR event_id = encode($2,'hex')::uuid \
                                            OR (game_session_id = encode($3,'hex')::uuid \
                                                AND command_id = $4::text::numeric(20,0))) \
                             OR EXISTS (SELECT 1 FROM game_item_audit_outbox \
                                         WHERE transaction_id = encode($1,'hex')::uuid \
                                            OR event_id = encode($2,'hex')::uuid) \
                             OR EXISTS (SELECT 1 FROM game_item_instances \
                                         WHERE item_instance_id IN (encode($5,'hex')::uuid, \
                                                 encode($6,'hex')::uuid, encode($7,'hex')::uuid) \
                                            OR minted_transaction_id = encode($1,'hex')::uuid)",
                    )
                    .bind(request.transaction_id.as_slice())
                    .bind(request.event_id.as_slice())
                    .bind(request.command.game_session_id().as_bytes().as_slice())
                    .bind(request.command.command_id().get().to_string())
                    .bind(first.as_slice())
                    .bind(second.as_slice())
                    .bind(third.as_slice())
                    .fetch_one(&mut **tx)
                    .await?;
                    if identity_reused || (hireling_sell && sell_hireling::identities_used(&mut tx,&request).await?) {
                        return Ok(Err(NpcTradeError::ConflictingCandidate));
                    }
                    let current=if let Some(source)=&hireling {source.admit(&mut tx,&node,&fence).await.map_err(|_|DurabilityError::InvalidStoredState)?}
                        else {character_item_fence_is_current(&mut tx,&node,&fence,request.command,fence.character_id,*world_id.as_bytes(),*channel_id.as_bytes()).await?};
                    if !current {
                        return Ok(Err(NpcTradeError::AuthorityRejected));
                    }
                    if !yasir_permitted(&mut tx, world_id, &request.cause.npc_key, yasir_position).await? {
                        return Ok(Err(NpcTradeError::RequirementNotMet));
                    }
                    if request.cause.npc_key == PURCHASE_RULES.chip
                        && !super::world_event::change_active(&mut tx, world_id, PURCHASE_RULES.chip_event).await? {
                        return Ok(Err(NpcTradeError::RequirementNotMet));
                    }
                    // The character fence serializes buyers. Use the existing committed trade
                    // receipt so retries and purchases before this gate share the same limit.
                    if request.cause.side == NpcTradeSide::Buy
                        && rules::annual_single_purchase(
                            &request.cause.npc_key, &request.item.definition.production_key,
                        )
                    {
                        let bought: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM game_npc_trades
                             WHERE character_id = encode($1,'hex')::uuid AND npc_key = $2
                               AND item_definition_production_key = $3 AND side = $4
                               AND extract(year FROM to_timestamp(occurred_at / 1000) AT TIME ZONE 'UTC')
                                 = extract(year FROM to_timestamp($5::bigint / 1000) AT TIME ZONE 'UTC'))",
                        )
                        .bind(fence.character_id.as_bytes().as_slice())
                        .bind(&request.cause.npc_key)
                        .bind(&request.item.definition.production_key)
                        .bind(i16::try_from(request.cause.side.code()).map_err(|_| DurabilityError::InvalidStoredState)?)
                        .bind(request.occurred_at_unix_ms)
                        .fetch_one(&mut **tx)
                        .await?;
                        if bought || request.quantity != 1 || request.offer_count != 1 {
                            return Ok(Err(NpcTradeError::RequirementNotMet));
                        }
                    }
                    let house_key=if hireling.is_some() {Some(super::house_hireling::audit::read_key(&mut tx,&fence).await?)} else {None};

                    let offer = offered.as_ref().unwrap_or(&request);
                    if !grizzly::permitted(&mut tx, fence.character_id, offer).await?
                        || !quest_shop::permitted(&mut tx, fence.character_id, offer).await? {
                        return Ok(Err(NpcTradeError::RequirementNotMet));
                    }
                    if !quest_access::permitted(&mut tx, fence.character_id, offer).await? {
                        return Ok(Err(NpcTradeError::RequirementNotMet));
                    }
                    let backpack = sqlx::query(
                        "SELECT i.item_instance_id::text, i.definition_family, \
                                i.definition_production_key, i.definition_revision_ref \
                           FROM game_item_container_slots s \
                           JOIN game_item_instances i ON i.item_instance_id = s.item_instance_id \
                          WHERE s.character_id = encode($1,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_optional(&mut **tx)
                    .await?;
                    let Some(backpack) = backpack else {
                        return Ok(Err(NpcTradeError::NoBackpack));
                    };
                    if request.cause.npc_key == ALBINIUS
                        && request.item.definition.production_key == BLANK_IMBUEMENT_SCROLL
                        && (!is_albinius_blank_scroll(&request)
                            || !albinius_blank_scroll_gate(
                                &mut tx,
                                fence.character_id,
                                shop_premium,
                            )
                            .await?)
                    {
                        return Ok(Err(NpcTradeError::RequirementNotMet));
                    }
                    let declared = &request.backpack.definition;
                    if backpack.try_get::<String, _>("definition_family")? != declared.family
                        || backpack.try_get::<String, _>("definition_production_key")?
                            != declared.production_key
                        || backpack.try_get::<String, _>("definition_revision_ref")?
                            != declared.revision_ref
                    {
                        return Ok(Err(NpcTradeError::InvalidInput));
                    }
                    let backpack = uuid_text(&backpack.try_get::<String, _>("item_instance_id")?)?;
                    let capacity = request
                        .backpack
                        .container_capacity
                        .and_then(|capacity| usize::try_from(capacity).ok())
                        .unwrap_or(0);
                    if request.cause.npc_key == yeo::NPC
                        && (yeo_position != Some(yeo::POSITION) || !yeo::matches(&request)) {
                        return Ok(Err(NpcTradeError::RequirementNotMet));
                    }
                    // A sale takes stacks out of the bags too. Their rows are locked first, in the
                    // order of their ids.
                    let carried = if request.cause.side == NpcTradeSide::Sell {
                        match super::backpack_tree::lock(&mut tx, fence.character_id, world_id).await? {
                            Some(carried) => carried,
                            None => return Ok(Err(NpcTradeError::CapacityExceeded)),
                        }
                    } else {
                        Vec::new()
                    };
                    let mut entries = lock_entries(&mut tx, &backpack, world_id, request.fluid_subtype.unwrap_or(0), &request.item.definition.production_key).await?;
                    let mut shop = shop_options::Materialized::resolve(
                        &mut tx, &fence, &request, priced, &mut entries,
                    ).await?;
                    let stock = shop.stock(&mut tx, world_id, &request, &carried, &entries).await?;
                    let sinatuki = request.cause.side == NpcTradeSide::Exchange
                        && request.cause.npc_key == sinatuki_exchange::NPC;
                    let mut fish = None;
                    let fish_plan = if sinatuki {
                        if !sinatuki_exchange::permitted(&mut tx, fence.character_id).await? {
                            return Ok(Err(NpcTradeError::RequirementNotMet));
                        }
                        match sinatuki_exchange::plan(&request, capacity, &entries) {
                            Ok((plan, definition, count)) => {
                                let fits = pick_exchange::fits(
                                    &mut tx, fence, *weights,
                                    &[(&definition, count)], (&request.item.definition, request.offer_count),
                                ).await?;
                                if !fits { return Ok(Err(NpcTradeError::DoesNotFit)); }
                                fish = Some(definition);
                                Some((plan, 0, request.offer_count))
                            }
                            Err(error) => return Ok(Err(error)),
                        }
                    } else { None };
                    if request.cause.side == NpcTradeSide::Exchange && !sinatuki {
                        let knife = request.cause.npc_key == EXCHANGES.uzgod;
                        if knife && !obsidian_knife::ready(&mut tx, fence.character_id).await? {
                            return Ok(Err(NpcTradeError::RequirementNotMet));
                        }
                        let fits = if knife {
                            pick_exchange::fits(&mut tx, fence, *weights, &[(obsidian_knife::steel(), 1), (obsidian_knife::lance(), 1)], (obsidian_knife::knife(), 1)).await?
                        } else if request.cause.npc_key == EXCHANGES.seymour {
                            pick_exchange::fits(&mut tx, fence, *weights, &[(present_exchange::input(), 1)], (present_exchange::output(), 1)).await?
                        } else { pick_exchange::fits(&mut tx, fence, *weights, &[(pick_exchange::input(), 1)], (pick_exchange::output(), 1)).await? };
                        if !fits { return Ok(Err(NpcTradeError::DoesNotFit)); }
                    }
                    let plan = if let Some(currency) = &currency {
                        item_currency::plan(&request, currency, priced, capacity, (&entries, &stock))
                    } else if let Some(plan) = fish_plan { Ok(plan) } else if yeo_position.is_some() {yeo::plan(&request,capacity,&entries,tx.tuple().tuple()).map(|plan|(plan,yeo::UNIT_PRICE,yeo::GLOO_COUNT))} else if hireling_sell {sell_hireling::plan(&request,priced,capacity,&entries,&stock)} else {match (priced, request.cause.side) {
                        (None, _) => plan_sell_all(&request, capacity, &entries, &stock),
                        (Some((total, units)), NpcTradeSide::Buy) => {
                            let total = match shop_options::total(shop.bag_ids.len(), total) {
                                Ok(total) => total,
                                Err(error) => return Ok(Err(error)),
                            };
                            plan_buy(&request, total, units, capacity, &entries, tx.tuple().tuple(), super::bank::fee_payer_is_junior(fence.character_id))
                                .map(|plan| (plan, total, units))
                        },
                        (Some((total, units)), NpcTradeSide::Sell) => plan_sell(&request, total, units, capacity, (&entries, &stock))
                            .map(|plan| (plan, total, units)),
                        (Some(_), NpcTradeSide::Exchange) => {
                            if request.cause.npc_key == EXCHANGES.uzgod { obsidian_knife::plan(&request, capacity, &entries) }
                            else if request.cause.npc_key == EXCHANGES.seymour { pick_exchange::plan_with_input(&request, capacity, &entries, present_exchange::input()) }
                            else { pick_exchange::plan(&request, capacity, &entries) }
                        }.map(|plan| (plan, 0, 1)),
                    }};
                    let (mut plan, total, units) = match plan {
                        Ok(plan) => plan,
                        Err(NpcTradeError::Unavailable(error)) => return Err(error),
                        Err(error) => return Ok(Err(error)),
                    };
                    // Direct slots and the carried tree are independent limits.
                    // Only a whole burn of a carried item frees a place in the carried tree.
                    let direct_delta: i64 = plan.lines.iter().map(|line| {
                        i64::from(line.quantity_before == 0)
                            - i64::from(line.quantity_after == 0 && !shop.equipment.contains_key(&line.item_instance_id))
                    }).sum();
                    let bag_count = u32::try_from(shop.bag_ids.len())
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let added = direct_delta + i64::from(bag_count)
                        + hireling.as_ref().map_or(0, hireling::Extra::nested_outputs);
                    if added > 0 {
                        let carried: i64 = sqlx::query_scalar(
                            "SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)",
                        )
                        .bind(fence.character_id.as_bytes().as_slice())
                        .fetch_one(&mut **tx)
                        .await?;
                        if carried + added > super::item_loop_move::ITEM_LOOP_TREE_ITEMS_MAX {
                            return Ok(Err(NpcTradeError::DoesNotFit));
                        }
                    }
                    if let Some(source) = &hireling
                        && let Err(error) = source.package_preflight(&mut tx, &fence, &request, *weights, &plan, (entries.len(), capacity)).await {
                        return Ok(Err(error));
                    }
                    if let Some(currency) = &currency {
                        let Some(weights) = *weights else { return Ok(Err(NpcTradeError::InvalidInput)); };
                        let weight_check = buy_weight_bounds(&mut tx, &fence, weights).await
                            .and_then(|bounds| item_currency::fits(bounds, &request, currency, &plan));
                        if let Err(error) = weight_check { return Ok(Err(error)); }
                    } else if !matches!(hireling, Some(hireling::Extra::Package(_)))
                        && request.cause.side == NpcTradeSide::Buy
                        && let Some(weights) = *weights {
                        let Some(unit_weight) = request.item.weight else {
                            return Ok(Err(NpcTradeError::InvalidInput));
                        };
                        let required = u64::from(unit_weight) * u64::from(units)
                            + u64::from(request.shopping_bag.as_ref().and_then(|bag| bag.weight).unwrap_or(0))
                                * u64::from(bag_count);
                        let weight_check = buy_weight_bounds(&mut tx, &fence, weights).await
                            .and_then(|bounds| buy_weight_fits(bounds, required, &plan, &request, weights));
                        if let Err(error) = weight_check {
                            return Ok(Err(error));
                        }
                    }
                    // A sell-all records and audits the units it sold as its quantity.
                    let quantity = if sell_all { units } else { request.quantity };

                    if plan.bank_debit_gold_units > 0 {
                        // The complete native Character fence already locked the live payer
                        // root; resolve its actual Account after backpack/coin custody locks.
                        let account_text: String = sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND lifecycle=1")
                            .bind(fence.character_id.as_bytes().as_slice()).bind(world_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
                        let account = uuid_text(&account_text)?;
                        let balance = super::bank::lock_fee_debit_balance(&mut tx, world_id, account).await?;
                        if balance.balance < plan.bank_debit_gold_units { return Ok(Err(NpcTradeError::InsufficientFunds)); }
                        let debit = super::bank::insert_npc_trade_fee_debit_entry(&mut tx, &request.transaction_id, world_id, account,
                            fence.character_id, &balance, plan.bank_debit_gold_units).await?;
                        plan.bank_debit = Some(super::item_fee_burn_audit::OneItemFeeBankDebitV1 {
                            entry_id: debit.entry_id.to_vec(), asset: super::bank_audit::ASSET_GOLD.into(), account_id: account.to_vec(),
                            world_id: world_id.as_bytes().to_vec(), kind: super::item_fee_burn_audit::LEDGER_FEE_DEBIT,
                            line_class: super::item_fee_burn_audit::LINE_CLASS_BURN, debit_gold_units: debit.amount,
                            balance_before_gold_units: debit.balance_before, balance_after_gold_units: debit.balance_after,
                        });
                    }
                    let tuple = tx.tuple().tuple();
                    let denomination = currency.as_ref().map(|facts| &facts.definition);
                    let mut message = trade_message(
                        &fence,
                        world_id,
                        channel_id,
                        &backpack,
                        &request,
                        (quantity, total, sell_all),
                        (&plan, fish.as_ref(), &shop, denomination),
                    );
                    message.hireling_package=hireling.as_ref().and_then(|source|source.package_audit(world_id,plan.item_instance_id));
                    message.house_key=house_key.clone();
                    message.house_furniture_kit=hireling.as_ref().and_then(|source|source.kit_audit(plan.item_instance_id));
                    message.shop_kit_target=kit_target.as_ref().map(audit_definition);
                    let envelope = match encode_npc_trade_event(
                        NpcTradeEventIdentity {
                            event_id: request.event_id,
                            transaction_id: request.transaction_id,
                            occurred_at_unix_ms: request.occurred_at_unix_ms,
                            server_build_id: SERVER_BUILD_ID,
                        },
                        message,
                        tuple,
                    ) {
                        Ok(envelope) => envelope,
                        Err(error) => return Ok(Err(error.into())),
                    };
                    apply_trade(
                        &mut tx,
                        &fence,
                        (world_id, channel_id),
                        &backpack,
                        &request,
                        (quantity, total, units, sell_all),
                        &binding,
                        &plan,
                        &envelope,
                        tuple,
                        (house_key.as_deref(), &shop, denomination),
                    )
                    .await?;
                    if super::quest_state::carlos_trade::is_food_sale(&request) {
                        super::quest_state::carlos_trade::advance(&mut tx, fence.character_id, &request).await?;
                    }
                    if let Some(source)=&hireling
                        && let Err(error)=source.apply_materialized(&mut tx,world_id,&request,plan.item_instance_id).await {return Ok(Err(error));}
                    if let Some(target) = &kit_target {
                        let kits = plan.lines.iter().filter(|line| line.kind == NpcTradeLineKind::ItemMint)
                            .map(|line| line.item_instance_id);
                        super::house_wrap::record_shop_kits(&mut tx, request.transaction_id, kits, target).await?;
                    }
                    grant_missing(
                        &mut tx,
                        fence.character_id,
                        &npc_trade_achievement::keys(&request.cause.npc_key),
                        npc_trade_achievement::SOURCE_KIND,
                        &request.transaction_id,
                    )
                    .await?;
                    super::db::house_command_commit_issued(request.command);
                    #[cfg(any(test, feature = "test-support"))]
                    let (commit, stalled) = if STALL_TRADE_COMMIT.try_with(|_| ()).is_ok() {
                        super::with_stalled_commit_response(tx.commit(deadline)).await
                    } else {
                        (tx.commit(deadline).await, false)
                    };
                    #[cfg(any(test, feature = "test-support"))]
                    {
                        let _ = STALL_TRADE_COMMIT.try_with(|state| state.set(stalled));
                        commit?;
                    }
                    #[cfg(not(any(test, feature = "test-support")))]
                    tx.commit(deadline).await?;
                    #[cfg(feature = "test-support")]
                    if LOSE_NPC_TRADE_ACK.try_with(|lost| !lost.replace(true)) == Ok(true) {
                        return Err(DurabilityError::CommitOutcomeUnknown);
                    }
                    Ok(Ok(NpcTradeOutcome::Committed(CommittedNpcTrade {
                        transaction_id: request.transaction_id,
                        event_id: request.event_id,
                        character_id: fence.character_id,
                        side: request.cause.side,
                        total_gold_units: total,
                        burned_gold_units: plan.burned_gold_units,
                        minted_gold_units: plan.minted_gold_units,
                        lines: plan.lines,
                    })))
                })
            })
            .await?
    }
}

/// The backpack's direct entries, highest ordinal first, each item row locked.
async fn lock_entries(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    backpack: &[u8; 16],
    world_id: WorldId,
    fluid_subtype: u8,
    item_key: &str,
) -> std::result::Result<Vec<Entry>, DurabilityError> {
    let rows = sqlx::query(
        "SELECT i.item_instance_id::text, e.placement_ordinal::text, i.world_id::text, \
                i.definition_family, i.definition_production_key, i.definition_revision_ref, \
                i.quantity, i.lifecycle, \
                EXISTS (SELECT 1 FROM game_item_container_entries c \
                         WHERE c.parent_item_instance_id = i.item_instance_id) \
                OR EXISTS (SELECT 1 FROM game_item_nested_entries c \
                            WHERE c.parent_item_instance_id = i.item_instance_id) \
                OR EXISTS (SELECT 1 FROM game_item_active_timed_states t \
                            WHERE t.item_instance_id = i.item_instance_id) \
                OR COALESCE((SELECT f.fluid_subtype FROM game_item_fluid_states f \
                              WHERE f.item_instance_id = i.item_instance_id),0) <> CASE WHEN i.definition_production_key=$3 THEN $2 ELSE 0 END \
                OR EXISTS (SELECT 1 FROM game_item_imbuements b \
                            WHERE b.item_instance_id = i.item_instance_id) \
                OR EXISTS (SELECT 1 FROM game_item_tiers t \
                            WHERE t.item_instance_id = i.item_instance_id) AS not_default \
           FROM game_item_container_entries e \
           JOIN game_item_instances i ON i.item_instance_id = e.item_instance_id \
          WHERE e.parent_item_instance_id = encode($1,'hex')::uuid \
          ORDER BY e.placement_ordinal DESC FOR UPDATE OF i",
    )
    .bind(backpack.as_slice())
    .bind(i16::from(fluid_subtype))
    .bind(item_key)
    .fetch_all(&mut **tx)
    .await?;
    rows.iter()
        .map(|row| {
            if uuid_text(&row.try_get::<String, _>("world_id")?)? != *world_id.as_bytes() {
                return Err(DurabilityError::InvalidStoredState);
            }
            Ok(Entry {
                item_instance_id: uuid_text(&row.try_get::<String, _>("item_instance_id")?)?,
                placement_ordinal: numeric_u64(row, "placement_ordinal")?,
                definition: TypedDefinitionRef {
                    family: row.try_get("definition_family")?,
                    production_key: row.try_get("definition_production_key")?,
                    revision_ref: row.try_get("definition_revision_ref")?,
                },
                quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                live: row.try_get::<i16, _>("lifecycle")? == 1,
                not_default: row.try_get("not_default")?,
            })
        })
        .collect()
}

fn trade_line_definition<'a>(
    request: &'a NpcTradeRequest,
    line: &NpcTradeLine,
    currency: Option<&'a TypedDefinitionRef>,
) -> &'a TypedDefinitionRef {
    if let Some(currency) = currency
        && item_currency::currency_line(request.cause.side, line)
    {
        currency
    } else {
        yeo::definition(request, line)
    }
}

fn audit_definition(definition: &TypedDefinitionRef) -> OneItemTypedDefinitionRevisionV1 {
    OneItemTypedDefinitionRevisionV1 {
        family: definition.family.clone(),
        production_key: definition.production_key.clone(),
        revision_ref: definition.revision_ref.clone(),
    }
}

/// The audit payload of a materialized trade.
fn trade_message(
    fence: &CurrentCharacterItemFence,
    world_id: WorldId,
    channel_id: crate::foundation::ChannelId,
    backpack: &[u8; 16],
    request: &NpcTradeRequest,
    (quantity, total, sell_all): (u32, u64, bool),
    (plan, fish, shop, currency): (
        &Plan,
        Option<&TypedDefinitionRef>,
        &shop_options::Materialized,
        Option<&TypedDefinitionRef>,
    ),
) -> OneItemNpcTradeV1 {
    let definition = |line: &NpcTradeLine| match line.coin {
        Some(coin) => request.coins.of(coin),
        None if request.cause.side == NpcTradeSide::Exchange
            && line.kind == NpcTradeLineKind::ItemBurn =>
        {
            if let Some(fish) = fish {
                fish
            } else if request.cause.npc_key == EXCHANGES.uzgod {
                obsidian_knife::input_for(line, &plan.lines)
            } else if request.cause.npc_key == EXCHANGES.seymour {
                present_exchange::input()
            } else {
                pick_exchange::input()
            }
        }
        None => trade_line_definition(request, line, currency),
    };
    let state = |line: &NpcTradeLine, quantity: u32| OneItemStateV1 {
        item_instance_id: line.item_instance_id.to_vec(),
        world_id: world_id.as_bytes().to_vec(),
        definition: Some(audit_definition(definition(line))),
        quantity,
        lifecycle: if quantity == 0 {
            ITEM_LIFECYCLE_RETIRED
        } else {
            ITEM_LIFECYCLE_LIVE
        },
        key_number: 0,
    };
    let cause = &request.cause;
    OneItemNpcTradeV1 {
        item_currency: currency.map(audit_definition),
        include_equipped: request.include_equipped,
        fluid_subtype: request.fluid_subtype.map(u32::from),
        full_charges: request.full_charges.map(u32::from),
        cause: Some(OneItemNpcTradeCauseV1 {
            npc_key: cause.npc_key.clone(),
            catalogue_revision: cause.catalogue_revision,
            offer_index: cause.offer_index,
            side: cause.side.code(),
            occurrence: cause.occurrence.to_vec(),
        }),
        command: Some(OneItemCommandRefV1 {
            game_session_id: request.command.game_session_id().as_bytes().to_vec(),
            command_id: request.command.command_id().get(),
        }),
        character_id: fence.character_id.as_bytes().to_vec(),
        world_id: world_id.as_bytes().to_vec(),
        channel_id: channel_id.as_bytes().to_vec(),
        runtime_scope_ownership_generation: fence.scope_ownership_generation.get(),
        backpack_item_instance_id: backpack.to_vec(),
        quantity,
        unit_price: request.unit_price,
        total_gold_units: total,
        burned_gold_units: plan.burned_gold_units,
        minted_gold_units: plan.minted_gold_units,
        bank_debit: plan.bank_debit.clone(),
        sell_all,
        shopping_bag: shop.bag_ids.first().map(|id| id.to_vec()),
        hireling_package: None,
        house_furniture_kit: None,
        shop_kit_target: None,
        house_key: None,
        lines: plan
            .lines
            .iter()
            .map(|line| OneItemNpcTradeLineV1 {
                kind: line_kind_code(line.kind),
                before: line_is_burn(line.kind).then(|| state(line, line.quantity_before)),
                after: Some(state(line, line.quantity_after)),
                source_equipment_slot: shop
                    .equipment
                    .get(&line.item_instance_id)
                    .and_then(|slot| u32::try_from(*slot).ok()),
                placement_ordinal: line.placement_ordinal,
                source_parent_item_instance_id: shop
                    .nested
                    .get(&line.item_instance_id)
                    .map(|bag| bag.to_vec()),
            })
            .collect(),
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one write of the materialized trade"
)]
async fn apply_trade(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    (world_id, channel_id): (WorldId, crate::foundation::ChannelId),
    backpack: &[u8; 16],
    request: &NpcTradeRequest,
    (quantity, total, units, sell_all): (u32, u64, u32, bool),
    binding: &[u8],
    plan: &Plan,
    envelope: &[u8],
    tuple: Type2EventTuple,
    (house_key, shop, currency): (
        Option<&str>,
        &shop_options::Materialized,
        Option<&TypedDefinitionRef>,
    ),
) -> std::result::Result<(), DurabilityError> {
    let gold = |value: u64| i64::try_from(value).map_err(|_| DurabilityError::InvalidStoredState);
    let cause = &request.cause;
    let item = &request.item.definition;
    // Keep the write within the runtime PostgreSQL profile's 32 bind parameters.
    let options = serde_json::json!({
        "currency_key": currency.map(|definition| &definition.production_key),
        "currency_revision": currency.map(|definition| &definition.revision_ref),
        "fluid_subtype": request.fluid_subtype,
        "full_charges": request.full_charges,
        "shopping_bag_item_id": shop.bag_ids.first().map(|id| sqlx::types::Uuid::from_bytes(*id).to_string()),
        "shopping_bag_count": shop.bag_ids.first().map(|_| shop.bag_ids.len()),
        "include_equipped": request.include_equipped,
        "equipment_revision_before": shop.equipment_revision,
    });
    sqlx::query(
        "INSERT INTO game_npc_trades(transaction_id, event_id, occurrence_id, game_session_id, \
           command_id, character_id, request_binding, world_id, channel_id, \
           runtime_scope_ownership_generation, npc_key, catalogue_revision, offer_index, side, \
           quantity, unit_price, total_gold_units, item_definition_family, \
           item_definition_production_key, item_definition_revision_ref, item_instance_id, \
           item_units, backpack_item_instance_id, burned_gold_units, minted_gold_units, \
           line_count, occurred_at, envelope_sha256, committed_at, bank_debit_gold_units, \
           sell_all, house_key, fluid_subtype, full_charges, shopping_bag_item_id, shopping_bag_count, \
           include_equipped, equipment_revision_before, currency_key, currency_revision) \
         SELECT encode($1,'hex')::uuid, encode($2,'hex')::uuid, encode($3,'hex')::uuid, \
           encode($4,'hex')::uuid, $5::text::numeric(20,0), encode($6,'hex')::uuid, $7, \
           encode($8,'hex')::uuid, encode($9,'hex')::uuid, $10::text::numeric(20,0), $11, \
           $12::text::numeric(20,0), $13, $14, $15, $16, $17, $18, $19, $20, \
           encode($21,'hex')::uuid, $22, encode($23,'hex')::uuid, $24, $25, $26, $27, \
           sha256($28), floor(extract(epoch FROM statement_timestamp())*1000)::bigint, $29, \
           $30, $31, options.fluid_subtype, options.full_charges, options.shopping_bag_item_id, \
           options.shopping_bag_count, options.include_equipped, options.equipment_revision_before, options.currency_key, options.currency_revision \
         FROM jsonb_to_record($32::jsonb) AS options(fluid_subtype smallint, full_charges integer, \
           shopping_bag_item_id uuid, shopping_bag_count smallint, \
           include_equipped boolean, equipment_revision_before numeric, currency_key text, currency_revision text)",
    )
    .bind(request.transaction_id.as_slice())
    .bind(request.event_id.as_slice())
    .bind(cause.occurrence.as_slice())
    .bind(request.command.game_session_id().as_bytes().as_slice())
    .bind(request.command.command_id().get().to_string())
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(binding)
    .bind(world_id.as_bytes().as_slice())
    .bind(channel_id.as_bytes().as_slice())
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(&cause.npc_key)
    .bind(cause.catalogue_revision.to_string())
    .bind(i32::try_from(cause.offer_index).map_err(|_| DurabilityError::InvalidStoredState)?)
    .bind(i16::try_from(cause.side.code()).map_err(|_| DurabilityError::InvalidStoredState)?)
    .bind(i64::from(quantity))
    .bind(gold(request.unit_price)?)
    .bind(gold(total)?)
    .bind(&item.family)
    .bind(&item.production_key)
    .bind(&item.revision_ref)
    .bind(plan.item_instance_id.as_slice())
    .bind(i64::from(units))
    .bind(backpack.as_slice())
    .bind(gold(plan.burned_gold_units)?)
    .bind(gold(plan.minted_gold_units)?)
    .bind(i16::try_from(plan.lines.len()).map_err(|_| DurabilityError::InvalidStoredState)?)
    .bind(request.occurred_at_unix_ms)
    .bind(envelope)
    .bind(gold(plan.bank_debit_gold_units)?)
    .bind(sell_all)
    .bind(house_key)
    .bind(options)
    .execute(&mut **tx)
    .await?;

    for (ordinal, line) in (1_i16..).zip(&plan.lines) {
        let definition = trade_line_definition(request, line, currency);
        if line_is_burn(line.kind) {
            let changed = sqlx::query(
                "UPDATE game_item_instances \
                    SET quantity = $2, lifecycle = $3, last_transaction_id = encode($4,'hex')::uuid \
                  WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1 \
                    AND quantity = $5",
            )
            .bind(line.item_instance_id.as_slice())
            .bind(i64::from(line.quantity_after))
            .bind(if line.quantity_after == 0 { 2_i16 } else { 1 })
            .bind(request.transaction_id.as_slice())
            .bind(i64::from(line.quantity_before))
            .execute(&mut **tx)
            .await?;
            if changed.rows_affected() != 1 {
                return Err(DurabilityError::InvalidStoredState);
            }
            if line.quantity_after == 0 && shop.equipment.contains_key(&line.item_instance_id) {
                shop.remove_equipment(tx, fence, line).await?;
            } else if line.quantity_after == 0
                && let Some(bag) = shop.nested.get(&line.item_instance_id)
            {
                super::backpack_tree::remove_from_bag(
                    tx,
                    &line.item_instance_id,
                    bag,
                    line.placement_ordinal,
                )
                .await?;
            } else if line.quantity_after == 0 {
                let removed = sqlx::query(
                    "DELETE FROM game_item_container_entries \
                      WHERE item_instance_id = encode($1,'hex')::uuid \
                        AND parent_item_instance_id = encode($2,'hex')::uuid \
                        AND placement_ordinal = $3::text::numeric(20,0)",
                )
                .bind(line.item_instance_id.as_slice())
                .bind(backpack.as_slice())
                .bind(line.placement_ordinal.to_string())
                .execute(&mut **tx)
                .await?;
                if removed.rows_affected() != 1 {
                    return Err(DurabilityError::InvalidStoredState);
                }
            }
        } else {
            sqlx::query(
                "INSERT INTO game_item_instances(item_instance_id, world_id, definition_family, \
                   definition_production_key, definition_revision_ref, quantity, lifecycle, \
                   minted_transaction_id) \
                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3, $4, $5, $6, 1, \
                   encode($7,'hex')::uuid)",
            )
            .bind(line.item_instance_id.as_slice())
            .bind(world_id.as_bytes().as_slice())
            .bind(&definition.family)
            .bind(&definition.production_key)
            .bind(&definition.revision_ref)
            .bind(i64::from(line.quantity_after))
            .bind(request.transaction_id.as_slice())
            .execute(&mut **tx)
            .await?;
            if !shop.bag_ids.is_empty() && line.kind == NpcTradeLineKind::ItemMint {
                if line.item_instance_id == plan.item_instance_id {
                    shop.insert_bag(tx, (world_id, fence.character_id), backpack, request, plan)
                        .await?;
                }
                shop_options::insert_nested(tx, world_id, &shop.bag_ids, request, plan, line)
                    .await?;
            } else {
                sqlx::query(
                    "INSERT INTO game_item_container_entries(item_instance_id, world_id, \
                       character_id, parent_item_instance_id, placement_ordinal, \
                       placed_transaction_id) \
                     VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                       encode($3,'hex')::uuid, encode($4,'hex')::uuid, $5::text::numeric(20,0), \
                       encode($6,'hex')::uuid)",
                )
                .bind(line.item_instance_id.as_slice())
                .bind(world_id.as_bytes().as_slice())
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(backpack.as_slice())
                .bind(line.placement_ordinal.to_string())
                .bind(request.transaction_id.as_slice())
                .execute(&mut **tx)
                .await?;
            }
        }
        sqlx::query(
            "INSERT INTO game_npc_trade_lines(transaction_id, line_ordinal, line_kind, \
               item_instance_id, placement_ordinal, coin_worth, quantity_before, quantity_after, \
               source_parent_item_instance_id) \
             VALUES (encode($1,'hex')::uuid, $2, $3, encode($4,'hex')::uuid, \
               $5::text::numeric(20,0), $6, $7, $8, encode($9,'hex')::uuid)",
        )
        .bind(request.transaction_id.as_slice())
        .bind(ordinal)
        .bind(
            i16::try_from(line_kind_code(line.kind))
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        )
        .bind(line.item_instance_id.as_slice())
        .bind(line.placement_ordinal.to_string())
        .bind(line.coin.map(|coin| coin.worth()).map(gold).transpose()?)
        .bind(i64::from(line.quantity_before))
        .bind(i64::from(line.quantity_after))
        .bind(
            shop.nested
                .get(&line.item_instance_id)
                .map(|bag| bag.as_slice()),
        )
        .execute(&mut **tx)
        .await?;
        if line.kind == NpcTradeLineKind::ItemMint
            && (currency.is_none() || !item_currency::currency_line(request.cause.side, line))
            && let Some(subtype) = request.fluid_subtype.filter(|s| *s != 0)
        {
            sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid)")
                .bind(line.item_instance_id.as_slice()).bind(world_id.as_bytes().as_slice()).bind(i16::from(subtype)).bind(request.transaction_id.as_slice()).execute(&mut **tx).await?;
        }
    }

    shop.bump_equipment_revision(tx, fence, request).await?;
    sqlx::query(
        "INSERT INTO game_item_audit_outbox(event_id, transaction_id, transaction_ordinal, \
           transaction_count, event_type_id, schema_revision, retention_profile_id, \
           item_instance_id, occurred_at, expires_at, envelope, envelope_sha256, \
           publication_state) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, 1, $3, $4, $5, \
           encode($6,'hex')::uuid, $7, $7 + $8, $9, sha256($9), 1)",
    )
    .bind(request.event_id.as_slice())
    .bind(request.transaction_id.as_slice())
    .bind(i64::from(mint_audit::EVENT_TYPE_ID))
    .bind(i64::from(tuple.schema_revision()))
    .bind(tuple.retention_profile_id())
    .bind(plan.item_instance_id.as_slice())
    .bind(request.occurred_at_unix_ms)
    .bind(mint_audit::AUDIT_RETENTION_P90D_MS)
    .bind(envelope)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The committed trade of `(occurrence, character)`: `Err(ConflictingOccurrence)` when it was
/// bound otherwise, `None` when the occurrence has not committed.
async fn load_trade(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    occurrence: &[u8; 16],
    character_id: CharacterId,
    binding: &[u8],
) -> std::result::Result<Option<Result<CommittedNpcTrade>>, DurabilityError> {
    let Some(row) = sqlx::query(
        "SELECT transaction_id::text, event_id::text, request_binding, side, total_gold_units, \
                burned_gold_units, minted_gold_units \
           FROM game_npc_trades \
          WHERE occurrence_id = encode($1,'hex')::uuid AND character_id = encode($2,'hex')::uuid",
    )
    .bind(occurrence.as_slice())
    .bind(character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(None);
    };
    if row.try_get::<Vec<u8>, _>("request_binding")? != binding {
        return Ok(Some(Err(NpcTradeError::ConflictingOccurrence)));
    }
    let transaction_id = uuid_text(&row.try_get::<String, _>("transaction_id")?)?;
    let gold = |column: &str| -> std::result::Result<u64, DurabilityError> {
        u64::try_from(row.try_get::<i64, _>(column)?)
            .map_err(|_| DurabilityError::InvalidStoredState)
    };
    let side = match row.try_get::<i16, _>("side")? {
        1 => NpcTradeSide::Buy,
        2 => NpcTradeSide::Sell,
        3 => NpcTradeSide::Exchange,
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    let lines = sqlx::query(
        "SELECT line_kind, item_instance_id::text, placement_ordinal::text, coin_worth, \
                quantity_before, quantity_after \
           FROM game_npc_trade_lines \
          WHERE transaction_id = encode($1,'hex')::uuid ORDER BY line_ordinal",
    )
    .bind(transaction_id.as_slice())
    .fetch_all(&mut **tx)
    .await?
    .iter()
    .map(|line| {
        let quantity = |column: &str| -> std::result::Result<u32, DurabilityError> {
            u32::try_from(line.try_get::<i64, _>(column)?)
                .map_err(|_| DurabilityError::InvalidStoredState)
        };
        let coin = match line.try_get::<Option<i64>, _>("coin_worth")? {
            None => None,
            Some(worth) => Some(
                Coin::ALL
                    .into_iter()
                    .find(|coin| i64::try_from(coin.worth()) == Ok(worth))
                    .ok_or(DurabilityError::InvalidStoredState)?,
            ),
        };
        Ok(NpcTradeLine {
            kind: line_kind_of(line.try_get("line_kind")?)
                .ok_or(DurabilityError::InvalidStoredState)?,
            item_instance_id: uuid_text(&line.try_get::<String, _>("item_instance_id")?)?,
            placement_ordinal: numeric_u64(line, "placement_ordinal")?,
            coin,
            quantity_before: quantity("quantity_before")?,
            quantity_after: quantity("quantity_after")?,
        })
    })
    .collect::<std::result::Result<Vec<_>, DurabilityError>>()?;
    Ok(Some(Ok(CommittedNpcTrade {
        transaction_id,
        event_id: uuid_text(&row.try_get::<String, _>("event_id")?)?,
        character_id,
        side,
        total_gold_units: gold("total_gold_units")?,
        burned_gold_units: gold("burned_gold_units")?,
        minted_gold_units: gold("minted_gold_units")?,
        lines,
    })))
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static STALL_TRADE_COMMIT: std::cell::Cell<bool>;
}

/// Observe a lost COMMIT response for an NPC write without stalling its guards or receipt read.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_stalled_trade_commit<F: std::future::Future>(operation: F) -> (F::Output, bool) {
    STALL_TRADE_COMMIT
        .scope(std::cell::Cell::new(false), async {
            let result = operation.await;
            (result, STALL_TRADE_COMMIT.with(std::cell::Cell::get))
        })
        .await
}

#[cfg(test)]
use rules::NPC_TRADE_BUY_GOLD_UNITS_MAX;
#[cfg(test)]
mod tests;

impl DurabilityRoot {
    /// One bounded snapshot for every sell quote. The sale itself locks and checks the tree again.
    pub async fn read_npc_nested_sale_stock(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house_origin: Option<crate::foundation::ChannelId>,
    ) -> std::result::Result<std::collections::BTreeMap<(String, String, i16), u32>, DurabilityError>
    {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                if !super::weapon_proficiency_state::command_receipt_fence(
                    &mut tx, &node, &fence, house_origin,
                ).await? {
                    return Err(DurabilityError::Unavailable);
                }
                let rows: Vec<(String, String, i16, i64)> = sqlx::query_as(
                    "WITH RECURSIVE carried AS (
           SELECT e.item_instance_id,NULL::uuid AS bag,e.placement_ordinal,1 AS depth,
                  ARRAY[e.placement_ordinal]::numeric[] AS path
             FROM game_item_container_slots s
             JOIN game_item_container_entries e ON e.parent_item_instance_id=s.item_instance_id
                                               AND e.character_id=s.character_id
            WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
              AND e.world_id=s.world_id
           UNION ALL
           SELECT n.item_instance_id,n.parent_item_instance_id,n.placement_ordinal,c.depth+1,
                  c.path||n.placement_ordinal
             FROM carried c JOIN game_item_nested_entries n
               ON n.parent_item_instance_id=c.item_instance_id
              AND n.world_id=encode($2,'hex')::uuid
            WHERE c.depth<8
         ), bounded AS MATERIALIZED (
           SELECT * FROM carried LIMIT $3
         )
             SELECT i.definition_production_key, i.definition_revision_ref,
                    COALESCE(f.fluid_subtype,0)::smallint, SUM(i.quantity)::bigint
               FROM bounded c JOIN game_item_instances i USING(item_instance_id)
               LEFT JOIN game_item_fluid_states f USING(item_instance_id)
              WHERE (SELECT COUNT(*) FROM bounded)<$3 AND c.bag IS NOT NULL
                AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND i.definition_family='Item'
                AND NOT EXISTS (SELECT 1 FROM game_item_nested_entries e WHERE e.parent_item_instance_id=i.item_instance_id)
                AND NOT EXISTS (SELECT 1 FROM game_item_container_entries e WHERE e.parent_item_instance_id=i.item_instance_id)
                AND NOT EXISTS (SELECT 1 FROM game_item_active_timed_states t WHERE t.item_instance_id=i.item_instance_id)
                AND NOT EXISTS (SELECT 1 FROM game_item_imbuements b WHERE b.item_instance_id=i.item_instance_id)
                AND NOT EXISTS (SELECT 1 FROM game_item_tiers t WHERE t.item_instance_id=i.item_instance_id)
                AND NOT EXISTS (SELECT 1 FROM game_item_bindings o WHERE o.item_instance_id=i.item_instance_id)
              GROUP BY 1,2,3",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                .bind(510_i64)
                .fetch_all(&mut *tx).await?;
                commit_semantic_read(tx, deadline).await?;
                rows.into_iter().map(|(key, revision, subtype, units)| {
                    let units = u32::try_from(units).ok().filter(|n| *n <= 50_000)
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    Ok(((key, revision, subtype), units))
                }).collect()
            })).await
    }

    /// Recover the value paid by a committed SELL_ALL without reopening a shop.
    pub async fn read_npc_sell_all_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house_origin: Option<crate::foundation::ChannelId>,
        transport: crate::foundation::AuthenticatedTransportRefV1,
        original: CommandRef,
    ) -> std::result::Result<Option<(u32, u64)>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if !super::weapon_proficiency_state::command_receipt_fence(
                        &mut tx,
                        &node,
                        &fence,
                        house_origin,
                    )
                    .await?
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let active: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions
                      WHERE game_session_id=encode($1,'hex')::uuid
                        AND session_state=2 AND current_transport_ref=$2)",
                    )
                    .bind(fence.game_session_id.as_bytes().as_slice())
                    .bind(transport.to_bytes().as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    if !active {
                        return Err(DurabilityError::Unavailable);
                    }
                    let row: Option<(i64, i64)> = sqlx::query_as(
                        "SELECT quantity,total_gold_units FROM game_npc_trades
                      WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
                        AND character_id=encode($3,'hex')::uuid AND world_id=encode($4,'hex')::uuid
                        AND side=2 AND sell_all",
                    )
                    .bind(original.game_session_id().as_bytes().as_slice())
                    .bind(original.command_id().get().to_string())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    row.map(|(units, gold)| {
                        Ok((
                            u32::try_from(units)
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            u64::try_from(gold).map_err(|_| DurabilityError::InvalidStoredState)?,
                        ))
                    })
                    .transpose()
                })
            })
            .await
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Exchanges {
    pub(super) al_dee: &'static str,
    pub(super) uzgod: &'static str,
    pub(super) seymour: &'static str,
    pub(super) pick_input: &'static str,
    pub(super) pick_output: &'static str,
    pub(super) steel: &'static str,
    pub(super) lance: &'static str,
    pub(super) knife: &'static str,
    pub(super) present: &'static str,
    pub(super) present_reward: &'static str,
    fish: [&'static str; 2],
    min_fish: u32,
    max_fish: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static EXCHANGES: std::sync::LazyLock<Exchanges> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/services/trade/exchanges.json"
    ))
    .expect("invalid services/trade/exchanges.json")
});

#[test]
fn loads_exchanges() {
    assert!(
        EXCHANGES.min_fish > 0
            && EXCHANGES.min_fish <= EXCHANGES.max_fish
            && EXCHANGES.fish[0] != EXCHANGES.fish[1]
    );
}

fn is_fixed_exchange(npc: &str) -> bool {
    [
        EXCHANGES.al_dee,
        EXCHANGES.seymour,
        sinatuki_exchange::NPC,
        EXCHANGES.uzgod,
    ]
    .contains(&npc)
}
