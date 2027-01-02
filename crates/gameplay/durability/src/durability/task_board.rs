//! P04/P05 extend the quest revision/receipt owner with generated Task Board state.
//! Balances and talisman upgrades remain in the existing quest tracks. The JSON row
//! stores only the generated board and bounty selection; it is never a second wallet.

use std::collections::BTreeMap;
use std::sync::Arc;

use oteryn_gameplay_quests::quest::task_board::full::{
    TaskBoardAction, TaskBoardBalances, TaskBoardCreature, TaskBoardData,
    TaskBoardRefusal as RuleRefusal,
};
use serde::{Deserialize, Serialize};

use super::quest_state::{CommittedQuestTransition, QuestCause};

mod achievements;
mod availability;
mod catalogue;
mod custody;
mod entitlements;
mod expansion;
mod mint;
mod progression;
mod soulseal_catalogue;
mod soulseal_debit;
mod state;
pub(crate) use soulseal_catalogue::soulseal_fight;
pub use soulseal_catalogue::{SoulsealFight, soulseal_fights};
pub(crate) use soulseal_debit::spend_soulseals_in_transaction;
mod talisman;
mod writer;
pub use entitlements::read_promotion_points_in_transaction;
pub use talisman::{
    BountyTalismanSnapshot, read_talisman_in_item_transaction, read_talisman_in_transaction,
};
pub(super) use talisman::{observe_board, observe_talisman};

/// Immutable, bounded server content resolved from the active native generation.
#[derive(Debug, Clone)]
pub struct TaskBoardCatalogue {
    /// Server artifact digest used to bind generated creature tasks.
    pub content_generation: Option<[u8; 32]>,
    pub creatures: Vec<TaskBoardCreature>,
    /// The same Character content pin used by the existing quest owner.
    pub gameplay_content_revision: String,
    pub progression: Option<oteryn_gameplay_content::content::character_progression_content::CharacterProgressionContent>,
    /// Native appearance mapping revision, kept separate from the gameplay pin.
    pub content_revision: String,
    pub items: BTreeMap<u16, TaskBoardItem>,
    pub cosmetics: Option<oteryn_gameplay_content::content::native_gameplay::NativeCosmeticsView>,
}

#[derive(Debug, Clone)]
pub struct TaskBoardItem {
    pub definition_ref: std::num::NonZeroU32,
    pub key: String,
    pub revision: String,
    pub stackable: bool,
    /// Existing Item owner's complete admitted facts; absent for nonportable or
    /// otherwise unqualified reward outputs. Delivery matching remains separate.
    pub mint: Option<super::item_transfer::ItemDefinitionFacts>,
}

/// Snapshot after a command. A receipt retains these exact bytes for command replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskBoardView {
    pub data: TaskBoardData,
    pub balances: TaskBoardBalances,
    pub tracks: BTreeMap<String, i64>,
    pub level: u32,
    /// Monday's day ordinal, derived only from the committed World reset owner.
    pub period: i64,
    pub database_now: i64,
    pub reroll_tokens: u64,
    #[serde(default)]
    pub daily_reroll_at: u64,
    /// Committed reset day used by the command and frozen with its receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_reset_day: Option<i64>,
    /// Canonical Item references from the catalogue used for this receipt.
    #[serde(default)]
    pub delivery_definition_refs: BTreeMap<u16, u32>,
    /// Informative source-width snapshot for unfinished delivery rows. This is
    /// frozen with the receipt; internal kill receipts do not project item counts.
    #[serde(default)]
    pub delivery_available: BTreeMap<u16, u32>,
    /// Durable canonical-key counts captured with this receipt.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bestiary_counts: BTreeMap<String, u32>,
}

#[derive(Debug, Clone)]
pub struct TaskBoardCommand {
    pub cause: QuestCause,
    pub action: TaskBoardAction,
    /// Original bounded command bytes, not a semantic re-encoding. This distinguishes
    /// legacy/full query representations sharing command 89 and a CommandRef.
    pub payload_binding: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskBoardRefusal {
    Rule(RuleRefusal),
    InsufficientItems,
    InsufficientGold,
    UnavailableItem,
    CapacityExceeded,
    UnsupportedEntitlement,
}

/// Whether the receipt of `action` proves the step a quest asks of the board: an accepted
/// weekly programme, or a shop offer the player owns. An offer bought before the quest asked for
/// it cannot be bought again, so the refusal that names it as owned proves it too.
pub fn proves_quest_step(action: &TaskBoardAction, refusal: Option<&TaskBoardRefusal>) -> bool {
    matches!(
        (action, refusal),
        (
            TaskBoardAction::StartWeekly { .. } | TaskBoardAction::BuyShop { .. },
            None
        ) | (
            TaskBoardAction::BuyShop { .. },
            Some(TaskBoardRefusal::Rule(RuleRefusal::AlreadyPurchased))
        )
    )
}

#[derive(Debug, Clone)]
pub struct TaskBoardCommit {
    pub view: TaskBoardView,
    pub refusal: Option<TaskBoardRefusal>,
    pub transition: Option<CommittedQuestTransition>,
    pub replayed: bool,
}

/// State is constrained by the donor's maximum nine kill/nine delivery slots and
/// bounded five-entry lists; this byte cap also rejects malformed persisted JSON.
pub const MAX_TASK_BOARD_STATE_BYTES: usize = 1_048_576;
pub const MAX_TASK_BOARD_PAYLOAD_BYTES: usize = 1_024;
pub const SOULSEALS: &str = "oteryn:taskboard/weekly/soulseals";
pub const BOARD_REVISION: &str = "oteryn:taskboard/weekly/board-revision";
