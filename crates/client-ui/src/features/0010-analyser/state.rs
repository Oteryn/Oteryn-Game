#[path = "state/items.rs"]
pub(super) mod items;
#[path = "state/measurements.rs"]
mod measurements;
pub use items::ItemStats;
pub(super) use measurements::HOUR_SECONDS;
pub use measurements::{Clock, Series, chart_values, eta_seconds, per_hour};
mod report;
pub use report::Report;
#[derive(Debug, Clone, Copy, Default)]
pub struct Capabilities {
    pub party_interval: bool,
    pub party_valuation: bool,
    pub npc_prices: bool,
}

// Measurements continue while the window is closed; charts retain at most 60 minute buckets.
#[derive(Debug, Clone, Default)]
pub struct Panel {
    pub display: super::display::Preferences,
    pub high_revision: u64,
    pub impact_high: [u64; 2],
    pub reports: std::collections::BTreeMap<&'static str, Report>,
    pub open_tools: Vec<Tool>,
    pub recent: [measurements::Recent; 3],
    pub reset_at: [u64; 14],
    pub party_split_error: Option<&'static str>,
    pub party_import: Option<super::party_import::Summary>,
    /// Imported while a party read was on its way; that older answer leaves the import alone.
    pub party_import_newer: bool,
    pub boss_drops: std::collections::VecDeque<super::bosses::Drop>,
    pub boss_drops_truncated: bool,
    pub tool: Tool,
    pub capabilities: Capabilities,
    pub party_interval: Option<super::party::Interval>,
    pub party: Vec<oteryn_client_runtime::analyser::party::Member>,
    pub party_adjustments: super::party::Adjustments,
    pub party_pending: bool,
    pub party_feedback: Option<&'static str>,
    pub party_revision: u64,
    pub party_pending_revision: u64,
    pub clock: Clock,
    pub kill_chart: Series,
    pub xp_chart: Series,
    pub raw_xp_chart: Series,
    pub gold_chart: Series,
    pub loot_gold_window: measurements::LootWindow,
    pub omitted_loot_window: measurements::LootWindow,
    pub damage_chart: Series,
    pub healing_chart: Series,
    pub received_chart: Series,
    pub input_types: std::collections::BTreeMap<u32, u64>,
    pub input_sources: std::collections::BTreeMap<(u8, u32), u64>,
    /// The same amounts for each element of a source.
    pub input_source_types: std::collections::BTreeMap<((u8, u32), u32), u64>,
    pub impact_types: std::collections::BTreeMap<u32, u64>,
    pub loot: std::collections::BTreeMap<u32, ItemStats>,
    pub auto_track_value: u64,
    pub auto_tracked: std::collections::BTreeSet<u32>,
    pub loot_receipt_sequence: u64,
    // These field names are also used by the mailbox activity-scope reset.
    pub pending_drop_groups: super::tracking::DeferredReceipts,
    pub pending_drop_values: super::tracking::DeferredReceiptOmissions,
    pub tracked_loot_receipts: u64,
    pub pending_drop_alerts: super::tracking::DropAlerts,
    pub loot_tracked: std::collections::BTreeSet<u32>,
    pub loot_only_tracked: bool,
    pub drop_race_names: std::collections::BTreeMap<u32, String>,
    pub loot_drops: std::sync::Arc<std::collections::VecDeque<super::tracking::Drop>>,
    pub omitted_drops: u64,
    pub supply: std::collections::BTreeMap<u32, ItemStats>,
    pub supply_prices: std::collections::BTreeMap<u32, u64>,
    pub omitted_supplies: u64,
    pub item_info: std::collections::BTreeMap<u32, oteryn_client_runtime::analyser::ItemInfo>,
    pub catalogue_pending: Vec<u32>,
    pub npc_prices: std::sync::Arc<std::collections::BTreeMap<u32, Option<u64>>>,
    pub supply_quotes: std::collections::BTreeMap<u32, Option<u64>>,
    pub supply_quote_pending: bool,
    pub supply_quote_retry_at: Option<std::time::Instant>,
    pub supply_quote_refusals: u8,
    pub npc_prices_pending: Vec<u32>,
    pub loot_sources: std::collections::BTreeMap<u32, super::PriceSource>,
    /// Items whose source behind an own value is the market.
    pub loot_market: std::collections::BTreeSet<u32>,
    pub loot_prices: std::sync::Arc<std::collections::BTreeMap<u32, u64>>,
    pub price_input: [String; 2],
    pub omitted_items: u64,
    pub goal_xp: Option<u64>,
    pub goal_input: String,
    pub feedback: Option<&'static str>,
    pub selected: bool,
    pub open: bool,
    pub kills: u64,
    pub kills_by_race: std::collections::BTreeMap<u32, u64>,
    pub kill_goals: std::collections::BTreeMap<u32, u64>,
    pub task_progress: Option<Vec<super::kills::TaskProgress>>,
    pub task_feedback: Option<&'static str>,
    pub export_path: String,
    pub raw_xp: u64,
    pub gained_xp: u64,
    pub gold: u64,
    pub loot_items: u64,
    pub supplies: u64,
    pub damage: u64,
    pub healing: u64,
    pub received: u64,
    pub dropped: u64,
}

impl Panel {
    /// The settings the player keeps per character; automatic tracking belongs to one hunt.
    pub fn take_preferences(&mut self) -> Self {
        let automatic = std::mem::take(&mut self.auto_tracked);
        let mut tracked = std::mem::take(&mut self.loot_tracked);
        tracked.retain(|item| !automatic.contains(item));
        Self {
            display: std::mem::take(&mut self.display),
            auto_track_value: self.auto_track_value,
            loot_tracked: tracked,
            loot_only_tracked: self.loot_only_tracked,
            loot_sources: std::mem::take(&mut self.loot_sources),
            loot_market: std::mem::take(&mut self.loot_market),
            loot_prices: std::mem::take(&mut self.loot_prices),
            supply_prices: std::mem::take(&mut self.supply_prices),
            ..Self::default()
        }
    }
}

/// Dedicated cyclopedia and analytics views over the same confirmed session facts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Overview,
    Hunting,
    Experience,
    Loot,
    Supplies,
    Damage,
    Healing,
    Impact,
    Input,
    Session,
    Party,
    LootTracker,
    Kills,
    Bosses,
}
impl Tool {
    pub const CYCLOPEDIA: [Self; 7] = [
        Self::Overview,
        Self::Hunting,
        Self::Experience,
        Self::Loot,
        Self::Supplies,
        Self::Damage,
        Self::Healing,
    ];
    pub const ALL: [Self; 14] = [
        Self::Overview,
        Self::Hunting,
        Self::Experience,
        Self::Loot,
        Self::Supplies,
        Self::Damage,
        Self::Healing,
        Self::Impact,
        Self::Input,
        Self::Session,
        Self::Party,
        Self::LootTracker,
        Self::Kills,
        Self::Bosses,
    ];
    #[allow(
        non_upper_case_globals,
        reason = "Preserve the analytics selector API while sharing the cyclopedia Experience tool"
    )]
    pub const Xp: Self = Self::Experience;
    #[allow(
        non_upper_case_globals,
        reason = "Preserve the analytics selector API while sharing the cyclopedia Supplies tool"
    )]
    pub const Supply: Self = Self::Supplies;
    pub const fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Hunting => "hunting",
            Self::Experience => "xp",
            Self::Loot => "loot",
            Self::Supplies => "supply",
            Self::Damage => "damage",
            Self::Healing => "healing",
            Self::Impact => "impact",
            Self::Input => "input",
            Self::Session => "session",
            Self::Party => "party",
            Self::LootTracker => "loot-tracker",
            Self::Kills => "kills",
            Self::Bosses => "bosses",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => tr!("Overview"),
            Self::Hunting => tr!("Hunting"),
            Self::Experience => tr!("Experience"),
            Self::Loot => tr!("Loot"),
            Self::Supplies => tr!("Supplies"),
            Self::Damage => tr!("Damage"),
            Self::Healing => tr!("Healing"),
            Self::Impact => tr!("Impact"),
            Self::Input => tr!("Input"),
            Self::Session => tr!("Hunting Session"),
            Self::Party => tr!("Party Hunt"),
            Self::LootTracker => tr!("Loot Tracker"),
            Self::Kills => tr!("Kill Tracker"),
            Self::Bosses => tr!("Boss Tracker"),
        }
    }
}
