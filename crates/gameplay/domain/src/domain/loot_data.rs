//! Immutable loot table shapes and corpse entry limits.

/// `GAMEITEM01-CORPSE-CONTAINER-ENTRIES-MAX` (D3 §4.2): a corpse container
/// holds at most this many entries; a loot entry's `placement_ordinal` is
/// `1..=` this.
pub const CORPSE_CONTAINER_ENTRIES_MAX: u32 = 48;

/// `GAMEITEM01-CORPSE-CONTAINER-ENTRIES-MAX` (D3 §4.2): a corpse container
/// holds at most 48 entries (CORPSE48 owner decision 2026-11-17, Tibia
/// Global; it superseded SUMMER owner decision 20's 30). The independent
/// `COMBAT01-LOOT-PLAN-ITEMS` ceiling still bounds generated loot plans. Checked against the whole plan,
/// before the corpse or any entry is frozen.
pub const GAMEITEM01_CORPSE_CONTAINER_ENTRIES_MAX: usize = CORPSE_CONTAINER_ENTRIES_MAX as usize;

/// This module's own minimal, `Clone`/`PartialEq` typed-identity shape:
/// field-compatible with both `content::reference_playable::TypedDefinitionRef`
/// (`family`/`key`/`revision`) and `durability::item_mint::TypedDefinitionRef`
/// (`family`/`production_key`/`revision_ref`, all `String`) without importing
/// either (see module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LootDefinitionRef {
    pub family: String,
    pub production_key: String,
    pub revision_ref: String,
}

impl LootDefinitionRef {
    pub fn new(
        family: impl Into<String>,
        production_key: impl Into<String>,
        revision_ref: impl Into<String>,
    ) -> Self {
        Self {
            family: family.into(),
            production_key: production_key.into(),
            revision_ref: revision_ref.into(),
        }
    }
}

/// Mirrors `content::reference_playable::ReferenceLootSelectionAlgorithm`
/// (same variant names); only `IndependentBernoulliPpm` is implemented here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LootSelectionAlgorithm {
    IndependentBernoulliPpm,
    /// Daily boost: up to three additional independent rolls of the original entries.
    DailyBoosted {
        extra_rolls: u8,
        boosted_entries: usize,
    },
    WeightedSingleSelection,
    GuaranteedEntries,
    NestedGroups,
}

/// Mirrors `content::reference_playable::ReferenceLootEntry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LootTableEntry {
    pub item: LootDefinitionRef,
    pub min_count: u32,
    pub max_count: u32,
    pub probability_ppm: Option<u32>,
    pub details: LootEntryDetails,
}

/// Per-entry container and item state carried by the admitted loot table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LootEntryDetails {
    pub children: Vec<LootTableEntry>,
    pub container_capacity: Option<u32>,
    /// Full native charges; a fresh non-stackable item starts at its definition default.
    pub charges: Option<u32>,
    /// Stackable charged items use the count as their stack quantity.
    pub stackable: bool,
    /// Proven stack ceiling for corpse yields. Stackable entries without one use the pickup default.
    pub corpse_stack_maximum: Option<std::num::NonZeroU32>,
    pub subtype: Option<u16>,
    pub unique: bool,
    /// An already selected corpse stack with a fixed count, such as Fiendish slivers.
    pub direct_corpse_drop: bool,
    /// A Global creature product (client market category "Creature Products").
    pub creature_product: bool,
    /// The loot owner's Gut Charm bonus on this creature product, in hundredths of a percent;
    /// set on the kill's own copy of the table, never in content.
    pub gut_bonus_hundredths: u32,
    /// How many extra rolls keep that bonus: those that a loot rate of whole multiples adds to
    /// the base roll. The extra rolls of a daily boost have none (Crystal
    /// `ondroploot_boosted.lua:27`, `gut = false`).
    pub gut_extra_rolls: u8,
    /// The configured loot rate's uncapped chance when it exceeds the ppm scale (Crystal
    /// `functions.lua:68-71` divides the draw instead of capping), bounded at twice the scale;
    /// set on the kill's own copy, never in content.
    pub rated_probability_ppm: Option<u32>,
}

/// Mirrors `content::reference_playable::ReferenceLootDefinition`: the
/// already-loaded, already-validated loot table this module plans from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LootTableDefinition {
    pub algorithm: LootSelectionAlgorithm,
    pub entries: Vec<LootTableEntry>,
}
