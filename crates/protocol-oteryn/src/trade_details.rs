//! Negotiated display metadata for the existing NPC and player trade domains.
pub const CAPABILITY_TRADE_DETAILS_V1: u32 = 501;
/// Packed buy limits and detailed packed purchase refusals.
pub const CAPABILITY_NPC_PACKED_QUOTES_V1: u32 = 743;

pub const NPC_SHOPPING_BAG_SLOTS: u32 = 20;
pub const NPC_SHOPPING_BAG_PRICE: u64 = 20;

/// Nested backpack stock on sell quotes only.
pub const CAPABILITY_NPC_SALE_STOCK_V1: u32 = 806;

/// One NPC offer's authoritative presentation and transaction bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcQuoteDetails {
    /// Eligible units inside bags below the direct backpack, at quote time.
    pub nested_sell_units: u32,
    pub name: String,
    pub maximum_quantity: u32,
    pub packed: Option<NpcPackedQuote>,
}

/// The server's packed limit in offers and its stack size in item units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcPackedQuote {
    pub maximum_quantity: u32,
    pub stack_maximum: core::num::NonZeroU32,
}

impl NpcPackedQuote {
    pub fn bags(self, units: u64) -> u64 {
        units
            .div_ceil(u64::from(self.stack_maximum.get()))
            .div_ceil(u64::from(NPC_SHOPPING_BAG_SLOTS))
    }
}
