//! Core part of `gameplay_transport::cosmetic_item_use`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::UseCommand;
use super::spell_premium_coordinator::RegisteredSpellAccessOwner;
use crate::durability::consume_transform_cosmetics::ItemCosmeticPremium;
use crate::foundation::ExactActorRef;

impl ItemCosmeticPremium for RegisteredSpellAccessOwner {
    fn current(&self, account: [u8; 16]) -> bool {
        self.account_id() == Some(account) && self.premium_gate().premium_current()
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolBindings {
    #[serde(rename = "capture")]
    pub _capture: serde::de::IgnoredAny,
    pub corpse_tool: String,
    #[serde(rename = "night_message")]
    pub _night_message: serde::de::IgnoredAny,
    #[serde(rename = "tracking")]
    pub _tracking: serde::de::IgnoredAny,
    pub thermometer: String,
    #[serde(rename = "melted")]
    pub _melted: serde::de::IgnoredAny,
    #[serde(rename = "report")]
    pub _report: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static TOOLS: std::sync::LazyLock<ToolBindings> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/tool-bindings.json"
    ))
    .expect("invalid embedded quests/tool-bindings.json")
});

#[cfg(test)]
#[test]
fn loads_tools() {
    assert!(!TOOLS.corpse_tool.is_empty() && !TOOLS.thermometer.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarriedItemUse {
    pub reload: [u64; 2],
    pub recover: [u64; 2],
    pub repair: String,
    pub matchmaker: String,
    pub damaged: [u16; 2],
    pub repair_stage: i64,
    pub repair_limit: i64,
    pub match_stage: i64,
    pub matched: i64,
    pub repair_message: String,
    pub match_message: String,
    pub horns: [String; 2],
    pub hotkeys: [String; 2],
    pub mission_crystal_keeper: String,
    pub repaired_crystal_count: String,
    pub mission_matchmaker: String,
    pub matchmaker_status: String,
    pub matchmaker_id_needed: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static CARRIED: std::sync::LazyLock<CarriedItemUse> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/carried-item-use.json"
    ))
    .expect("invalid embedded quests/carried-item-use.json")
});

#[cfg(test)]
#[test]
fn loads_carried() {
    assert!(CARRIED.reload[0] <= CARRIED.reload[1] && CARRIED.recover[0] <= CARRIED.recover[1]);
}

#[derive(Clone, Copy)]
pub struct QuestItemCommand {
    pub actor: ExactActorRef,
    pub command: UseCommand,
}
