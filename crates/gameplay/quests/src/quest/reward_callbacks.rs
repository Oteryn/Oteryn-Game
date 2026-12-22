//! Bounded NPC exchanges composed by the fenced quest writer, never by dialogue text.
use super::world_callbacks::Storage;
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

#[cfg(test)]
mod capture_tests;
mod carried;
mod carried_bounds;
mod survey;
pub use survey::Survey;
#[cfg(test)]
mod carried_exchange_tests;
mod colours_peer;
mod corpse;
mod inventory;
mod published_markers;
mod questpc7_registry_bounds;
#[cfg(test)]
mod questpc8_exchange_tests;
#[cfg(test)]
mod r4a3_callback_entries;
pub use corpse::CorpseTarget;
#[cfg(test)]
mod corpse_tests;
#[cfg(test)]
mod peer_tests;
#[cfg(test)]
mod qready1_craft_tests;
#[cfg(test)]
mod recipe_tests;
mod state_ops;
mod temporal_binding;
pub use inventory::InventoryRequirement;
#[cfg(test)]
mod inventory_tests;
mod temporal_payment;
#[cfg(test)]
mod temporal_payment_tests;
pub mod weighted_exchange;
pub use state_ops::{StateCondition, StateMutation, StateOperation};

fn is_false(value: &bool) -> bool {
    !*value
}

pub const PROVENANCE: &str = "crystal-9f5a72c-quest-rewards-v1";
pub const GNOMADNESS_RIPPTOR: &str = "oteryn:quest-reward/gnomadness-ripptor";

/// Typed NPC hand-ins (callback, item, count, fluid subtype), each the exact
/// `player:removeItem(item, count, subType)` of Crystal 201189f8.
const FLUID_HAND_INS: &[(&str, &str, u16, u8)] = &[
    // data-global/npc/bozo.lua:159, 18 vials of wine.
    (
        "oteryn:quest-reward/foolish-stage-07",
        "oteryn:item.tibia.i2874",
        18,
        2,
    ),
    // data-global/npc/lazaran.lua:153, one flask of Firewater.
    (
        "oteryn:quest-reward/unnatural-selection/firewater-return",
        "oteryn:item.tibia.i3465",
        1,
        3,
    ),
];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ItemAmount {
    pub item: String,
    pub count: u16,
    /// A variable-fluid vessel subtype for a grant or an exact NPC hand-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fluid_subtype: Option<u8>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ItemReward {
    /// Recheck the live account gate before a fresh value grant.
    #[serde(default, skip_serializing_if = "is_false")]
    pub premium: bool,
    pub item: String,
    pub count: u16,
    #[serde(default)]
    pub contents: Vec<ItemAmount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_number: Option<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backpack_outputs: Vec<ItemAmount>,
    /// Literal initial text on the root or its ordered container children.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<RewardText>,
    /// Independent top-level items committed in the same quest receipt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional: Vec<ItemAmount>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WeightedReward {
    pub chance: u8,
    pub reward: ItemReward,
}

/// An equal-chance world reward table. The fixed item remains eligible in both pools.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MountFilteredRewards {
    pub mount: String,
    pub alternatives: Vec<MountFilteredReward>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MountFilteredReward {
    pub item: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exclude_if_owned: bool,
}

impl MountFilteredRewards {
    pub fn eligible_items<'a>(
        &'a self,
        ordinary: &'a ItemReward,
        owns_mount: bool,
    ) -> impl Iterator<Item = &'a str> + Clone {
        std::iter::once(ordinary.item.as_str()).chain(
            self.alternatives
                .iter()
                .filter(move |entry| !owns_mount || !entry.exclude_if_owned)
                .map(|entry| entry.item.as_str()),
        )
    }

    pub(super) fn valid(&self, ordinary: &ItemReward) -> bool {
        let mut seen = std::collections::BTreeSet::from([ordinary.item.as_str()]);
        ordinary.valid()
            && ordinary.count == 1
            && !ordinary.premium
            && ordinary.contents.is_empty()
            && ordinary.additional.is_empty()
            && ordinary.backpack_outputs.is_empty()
            && ordinary.key_number.is_none()
            && ordinary.text.is_none()
            && self.mount.len() <= 160
            && self
                .mount
                .strip_prefix("oteryn:content.mount.")
                .is_some_and(|slug| {
                    !slug.is_empty()
                        && slug
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                })
            && (1..=8).contains(&self.alternatives.len())
            && self.alternatives.iter().any(|entry| entry.exclude_if_owned)
            && self.alternatives.iter().all(|entry| {
                entry.item.starts_with("oteryn:item.")
                    && super::valid_quest_key(&entry.item)
                    && seen.insert(&entry.item)
            })
    }
}

impl ItemReward {
    /// Validate all initial text before constructing a durable MINT plan.
    pub fn valid_literal_text(&self) -> bool {
        self.text
            .as_ref()
            .is_none_or(|text| text.valid_for(self.count, &self.contents))
    }
}

mod reward_text;
mod sinatuki;

impl RewardCallback {
    pub fn consumes_fish_stack(&self) -> bool {
        self.key.starts_with("oteryn:quest-reward/sinatuki/stack-")
    }
}

pub fn is_sinatuki_fish(key: &str) -> bool {
    matches!(key, "oteryn:item.tibia.i7158" | "oteryn:item.tibia.i7159")
}
pub use reward_text::{RewardContentText, RewardText};

#[cfg(test)]
mod literal_text_tests;
#[cfg(test)]
mod native_claim_tests;
#[cfg(test)]
mod reward_contents_text_tests;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OutfitReward {
    pub outfit: String,
    /// Bits 1 and 2 earn the respective addons.
    pub addons: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sex: Option<CreationSex>,
}

/// Account exclusivity for a paid start and the matching deferred addon grant.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum AccountReservation {
    Start {
        key: String,
        track: String,
        pending_value: i64,
    },
    Finish {
        key: String,
    },
}

impl AccountReservation {
    pub fn key(&self) -> &str {
        match self {
            Self::Start { key, .. } | Self::Finish { key } => key,
        }
    }
}

/// Exact source price; only the durable fee owner may consume the funds.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MonetaryFee {
    pub gold: u64,
    pub include_bank: bool,
}

/// Immutable creation-sex eligibility, independent of selected appearance.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CreationSex {
    Female,
    Male,
}

/// A bounded, source-authored write through another quest's existing owner.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct QuestParticipant {
    pub quest: String,
    pub storage: Vec<Storage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state_ops: Vec<StateOperation>,
}

impl QuestParticipant {
    pub fn tracks(&self) -> impl Iterator<Item = &str> {
        self.storage
            .iter()
            .map(|s| s.track.as_str())
            .chain(self.state_ops.iter().map(|s| s.track.as_str()))
    }
}

/// A read-only prerequisite: its original quest retains ownership and writes.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TrackRequirement {
    pub track: String,
    pub minimum: i64,
    pub maximum: i64,
}

impl TrackRequirement {
    pub fn holds(&self, catalogue: &QuestStateCatalogue, stored: &BTreeMap<String, i64>) -> bool {
        catalogue.track(&self.track).is_some_and(|track| {
            QuestComparison::Between(self.minimum, self.maximum)
                .holds(stored.get(&self.track).copied().unwrap_or(track.initial), 0)
        })
    }
}

/// Current native actor conditions admitted for one source command.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ActorConditionRequirement {
    Fire,
    Drunk,
}

pub use super::map_marks::{MapMarkKind as QuestMapMarkIcon, QuestMapMark};

/// Inclusive native bounds for an exact self-target carried quest action.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SelfTarget {
    pub minimum: super::world_callbacks::Position,
    pub maximum: super::world_callbacks::Position,
}

impl SelfTarget {
    pub fn contains(&self, x: i32, y: i32, floor: i16) -> bool {
        floor == -i16::from(self.minimum.floor)
            && (i32::from(self.minimum.x)..=i32::from(self.maximum.x)).contains(&x)
            && (i32::from(self.minimum.y)..=i32::from(self.maximum.y)).contains(&y)
    }

    fn valid(&self) -> bool {
        self.minimum.floor == self.maximum.floor
            && (-15..=0).contains(&self.minimum.floor)
            && self.minimum.x <= self.maximum.x
            && self.minimum.y <= self.maximum.y
            && self.maximum.x - self.minimum.x <= 16
            && self.maximum.y - self.minimum.y <= 16
    }
}

/// One paid source occurrence advances the existing Character achievement owner.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AchievementProgress {
    pub key: String,
    pub target: u32,
}

/// Immutable evidence survives a source track being reset for another task run.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct ReceiptPredicate {
    pub transition: String,
    pub track: String,
    pub value: i64,
}

/// Immutable native RewardClaim authority. The shared map binder proves the
/// semantic digest before the physical USE owner may call the reward writer.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NativeClaimBinding {
    pub key: String,
    pub revision: String,
    pub authority_sha256: String,
}

/// A branch of a server-owned opposed dice roll in NPC dialogue.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DiceOutcome {
    Win,
    Loss,
}

/// A temporary encounter actor owned by one committed bare USE.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TemporaryCreature {
    pub creature: String,
    pub lifetime_ms: u32,
}

/// Live prerequisites for a fresh exchange. All configured checks must pass.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProgressRequirements {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_drome_points: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub achievements: Vec<String>,
}

impl ProgressRequirements {
    fn valid(&self) -> bool {
        self != &Self::default()
            && self.minimum_drome_points != Some(0)
            && self.titles.len() <= 8
            && self.titles.iter().copied().collect::<BTreeSet<_>>().len() == self.titles.len()
            && self.titles.iter().all(|id| *id != 0)
            && self.achievements.len() <= 8
            && self.achievements.iter().collect::<BTreeSet<_>>().len() == self.achievements.len()
            && self.achievements.iter().all(|key| {
                key.len() <= 160
                    && key.strip_prefix("oteryn:achievement/").is_some_and(|name| {
                        name.split('_').all(|part| {
                            !part.is_empty()
                                && part
                                    .bytes()
                                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                        })
                    })
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BlessingPurchase {
    pub service: String,
    pub discount_gold: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BlessingTurnIn {
    pub required: Vec<String>,
    pub refund_below_level: u32,
}

impl BlessingTurnIn {
    pub fn refund_applies(&self, level: i64) -> bool {
        level < i64::from(self.refund_below_level)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum RewardWeekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl RewardWeekday {
    /// The weekday's Monday-zero index, the order the Server Save calendar uses.
    pub fn monday_index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardMintDecay {
    pub duration_millis: u32,
    pub target: String,
}

/// A World-wide first defeat becomes eligible after a committed reset.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RaidResetRequirement {
    pub raid_key: String,
}

impl RaidResetRequirement {
    pub fn holds(first_defeat_epoch: Option<u64>, current_epoch: u64) -> bool {
        first_defeat_epoch.is_some_and(|epoch| epoch < current_epoch)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardCallback {
    #[serde(default, skip_serializing_if = "is_false")]
    pub completes: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub repeatable: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_claims: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counter: Option<RewardCounter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirements: Option<RewardRequirements>,
    /// Personal display fact created atomically with this dialogue progress receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_mark: Option<super::map_marks::QuestMapMark>,
    pub key: String,
    pub quest: String,
    pub npc: String,
    /// Limit a dialogue to one physical outpost when several NPCs share a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc_area: Option<SelfTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survey: Option<Survey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<RewardWeekday>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mint_decay: Option<RewardMintDecay>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub fragile_on_drop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_claim: Option<NativeClaimBinding>,
    /// Ordinary carried USE binding; NPC dialogue cannot execute this callback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temporary_creature: Option<TemporaryCreature>,
    /// Spawn these creatures and release focus on the first committed greeting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub greeting_encounter: Vec<String>,
    /// Explicit selected-instance exchange; legacy tools retain their no-grant contract.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carried_exchange: bool,
    /// Exact second carried operand; its selected instance must accompany the ingress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_target: Option<String>,
    /// Read-only condition on the selected other live player, checked atomically.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_requires: Option<TrackRequirement>,
    /// Exact native species; live unless a source corpse predicate is provided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creature_target: Option<String>,
    /// Exact current self entity, inside the source-authored native area.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_target: Option<SelfTarget>,
    /// Read-only source corpse sampling retains its native decay and contents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpse_target: Option<CorpseTarget>,
    /// Remove the exact living target only after its tool/progress receipt commits.
    #[serde(default, skip_serializing_if = "is_false")]
    pub capture_creature: bool,
    /// Sample the exact original fresh Ground corpse instead of a live creature.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fresh_corpse: bool,
    pub keywords: Vec<String>,
    /// Earlier donor branches consume these words before this reward can match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_keywords: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub msg_contains: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_topic_on_refusal: bool,
    pub topic: u16,
    pub next_topic: u16,
    /// Complete this owning quest in the same receipt as its final dialogue.
    pub storage: Vec<Storage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state_ops: Vec<StateOperation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub participants: Vec<QuestParticipant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation_sex: Option<CreationSex>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_premium: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blessing_purchase: Option<BlessingPurchase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blessing_turn_in: Option<BlessingTurnIn>,
    /// This hand-in earns only the listed addon bits.
    #[serde(default, skip_serializing_if = "is_false")]
    pub addon_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_level: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_requirements: Option<ProgressRequirements>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_level: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_completed_quests: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_raid_reset: Option<RaidResetRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_outfits: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_addons: Vec<OutfitReward>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids_outfits: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires_actor_conditions: Vec<ActorConditionRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids_addons: Vec<OutfitReward>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_reservation: Option<AccountReservation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<TrackRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_receipts: Vec<ReceiptPredicate>,
    pub take: Vec<ItemAmount>,
    /// World owner policy whose resource is debited by this repeatable hand-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_contribution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee: Option<MonetaryFee>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dice_outcome: Option<DiceOutcome>,
    /// Carried evidence checked under the same locks, without consuming it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub present: Vec<ItemAmount>,
    /// Inclusive carried-quantity guards, rechecked before a fresh reward write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inventory: Vec<InventoryRequirement>,
    pub give: Option<ItemReward>,
    /// Alternative bundles selected by a uniform percentile. The ordinary
    /// bundle receives the probability not assigned to alternatives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weighted_rewards: Vec<WeightedReward>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weighted_exchange: Option<weighted_exchange::WeightedExchange>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub per_occurrence_mint: bool,
    pub outfit: Option<OutfitReward>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outfits: Vec<OutfitReward>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact_take: bool,
    pub achievement: Option<String>,
    /// Award the achievement when this hand-in completes the account-owned pair.
    #[serde(default, skip_serializing_if = "is_false")]
    pub achievement_requires_full_outfit: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub achievement_progress: Vec<AchievementProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experience: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub magic_effects: Vec<super::npc_magic::Cue>,
    pub reply: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failure_reply: Vec<String>,
    /// Source-authored dialogue topic after a definitive refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_topic: Option<u16>,
    pub sources: Vec<String>,
}

/// Crystal stores a deadline and refuses while deadline >= now. Native
/// commissions store the last report time instead.
pub fn spike_commission_wait(
    accept: &str,
    tracks: &std::collections::BTreeMap<String, i64>,
    now: i64,
) -> Option<i64> {
    let track = match accept {
        "oteryn:quest-reward/l12-spike-parcel-accept" => {
            "oteryn:quest-progress/spike/lower/parcel/reported_at"
        }
        "oteryn:quest-reward/l12-spike-temperature-accept" => {
            "oteryn:quest-progress/spike/temperature/reported_at"
        }
        "oteryn:quest-reward/l12-spike-tracking-accept" => {
            "oteryn:quest-progress/spike/tracking/reported_at"
        }
        _ => return None,
    };
    let reported = *tracks.get(track)?;
    let remaining = reported.saturating_add(72_000).saturating_sub(now);
    (reported > 0 && remaining >= 0).then_some(remaining)
}

impl RewardCallback {
    // Ongulf's authored finale grants settlement access in the completing receipt.
    // Imported saves prove the same prerequisite through the mission-six track.
    fn frontier_settlement_track(&self) -> Option<&'static str> {
        (self.key == "oteryn:quest-reward/l2-alliance-start")
            .then_some("oteryn:quest-progress/quest/u8_54/the_new_frontier/settlement_access")
    }

    pub fn prerequisite_tracks(&self) -> impl Iterator<Item = &str> {
        self.requires
            .iter()
            .map(|gate| gate.track.as_str())
            .chain(self.frontier_settlement_track())
    }

    pub fn meets_track_requirements(
        &self,
        catalogue: &QuestStateCatalogue,
        stored: &BTreeMap<String, i64>,
    ) -> bool {
        self.requires.iter().all(|gate| {
            gate.holds(catalogue, stored)
                || (gate.track == "oteryn:quest-progress/quest/u8_54/the_new_frontier/mission06"
                    && self
                        .frontier_settlement_track()
                        .and_then(|key| stored.get(key))
                        == Some(&1))
        })
    }

    /// Select the entire bundle using a zero-based percentile. The ordinary
    /// bundle comes first, followed by the alternatives in authored order.
    pub fn reward_for_percentile(&self, percentile: u8) -> Option<&ItemReward> {
        if percentile >= 100 {
            return None;
        }
        let ordinary_chance = self
            .weighted_rewards
            .iter()
            .try_fold(100_u8, |left, entry| left.checked_sub(entry.chance))?;
        let Some(mut percentile) = percentile.checked_sub(ordinary_chance) else {
            return self.give.as_ref();
        };
        for alternative in &self.weighted_rewards {
            if let Some(remaining) = percentile.checked_sub(alternative.chance) {
                percentile = remaining;
            } else {
                return Some(&alternative.reward);
            }
        }
        None
    }

    /// A plain Use of the original runtime corpse, without a carried tool.
    pub fn direct_corpse_use(&self) -> bool {
        self.fresh_corpse && self.carried_item.is_none()
    }

    fn valid_weighted_rewards(&self) -> bool {
        self.weighted_rewards.is_empty()
            || (self.give.is_some()
                && self.world_claim.is_none()
                && (self.carried_item.is_none() || self.carried_exchange)
                && self.counter.is_none()
                && self.weighted_rewards.len() <= 8
                && self.weighted_rewards.iter().all(|entry| {
                    entry.chance > 0 && entry.reward.valid() && entry.reward.key_number.is_none()
                })
                && self
                    .weighted_rewards
                    .iter()
                    .map(|entry| u16::from(entry.chance))
                    .sum::<u16>()
                    < 100)
    }

    /// Syntax-only reset shape. Current save authority is resolved by the writer;
    /// the catalogue separately validates owned tracks and their initial values.
    pub(crate) fn is_save_restart_only(&self) -> bool {
        if self.key != super::shared_world_progress::save_event_restart_key(&self.quest)
            || self.storage.is_empty()
            || self
                .storage
                .iter()
                .any(|state| state.preserve || state.increment || state.at_least)
        {
            return false;
        }
        let pure = serde_json::from_value::<Self>(serde_json::json!({
            "key":self.key,"quest":self.quest,"npc":self.npc,"keywords":self.keywords,
            "topic":self.topic,"next_topic":self.next_topic,"storage":self.storage,
            "take":[],"give":null,"outfit":null,"achievement":null,
            "reply":self.reply,"sources":self.sources
        }));
        pure.is_ok_and(|callback| callback == *self)
    }
}

#[cfg(test)]
mod fresh_corpse_tests;
#[cfg(test)]
mod ice_paint_tests;
#[cfg(test)]
mod token_exchanges_tests;

impl OutfitReward {
    pub fn grant_key(&self, addon: u8) -> String {
        match self.sex {
            None => format!("{}/quest-grant/{addon}", self.outfit),
            Some(sex) => format!(
                "{}/quest-grant/{}/{addon}",
                self.outfit,
                match sex {
                    CreationSex::Female => "female",
                    CreationSex::Male => "male",
                }
            ),
        }
    }
}
impl RewardCallback {
    /// Jorge scans the donor's souvenir table in source order.
    pub fn accepts_npc_match(&self, another_match: bool) -> bool {
        !another_match
            || (self.npc == "oteryn:npc.jorge"
                && ((self.topic == 101
                    && self.key.starts_with("oteryn:quest-reward/jorge-exchange-"))
                    || (self.topic == 1
                        && self.give.is_some()
                        && self.key.starts_with("oteryn:quest-reward/questpc7-tokens-"))))
    }

    pub fn matches_keyword(&self, text: &str) -> bool {
        !self
            .exclude_keywords
            .iter()
            .any(|word| super::npc_rules::msg_contains(text, word))
            && self.keywords.iter().any(|word| {
                if self.msg_contains {
                    super::npc_rules::msg_contains(text, word)
                } else {
                    word == text
                }
            })
    }

    /// Retain the exact selected source and its USE intent in the reward receipt.
    pub fn retains_carried_source(&self) -> bool {
        self.carried_item.is_some()
            && self.take.is_empty()
            && (self.survey.is_some() || self.mount.is_some())
    }

    /// An NPC-targeted tool proves custody without consuming the selected item.
    pub fn npc_tool_target(&self) -> Option<&str> {
        self.creature_target
            .as_deref()
            .filter(|key| key.starts_with("oteryn:npc."))
    }

    pub fn corpse_transform(&self) -> Option<&super::world_callbacks::CorpseTransform> {
        self.corpse_target.as_ref()?.transform.as_ref()
    }

    fn valid_carried_inputs(&self) -> bool {
        if self.corpse_transform().is_some() {
            return self.carried_target.is_none() && self.take.is_empty();
        }
        let selected = |key: &str| {
            self.take
                .iter()
                .any(|input| input.item == key && input.count == 1 && input.fluid_subtype.is_none())
        };
        match (&self.carried_item, &self.carried_target) {
            (Some(source), Some(target)) => {
                source != target
                    && selected(source)
                    && selected(target)
                    && self.give.is_some()
                    && self.peer_requires.is_none()
                    && self.creature_target.is_none()
            }
            (None, Some(_)) => false,
            (Some(source), None) if self.temporary_creature.is_some() => {
                self.take.is_empty()
                    && self.present.iter().any(|input| {
                        input.item == *source && input.count == 1 && input.fluid_subtype.is_none()
                    })
            }
            (Some(_), None)
                if self
                    .corpse_target
                    .as_ref()
                    .is_some_and(|target| target.advance_decay) =>
            {
                true
            }
            (Some(source), None) if self.retains_carried_source() => {
                self.give.is_none()
                    && self.present.len() == 1
                    && self.present[0].item == *source
                    && self.present[0].count == 1
            }
            (Some(source), None) => {
                if let Some(npc) = self.npc_tool_target() {
                    return self.npc == npc
                        && self.keywords.is_empty()
                        && self.take.is_empty()
                        && self.give.is_none()
                        && !self.capture_creature
                        && self.corpse_target.is_none()
                        && self
                            .present
                            .iter()
                            .any(|item| item.item == *source && item.count == 1);
                }
                (matches!(self.take.as_slice(), [input]
                    if input.item == *source && input.count == 1 && input.fluid_subtype.is_none())
                    && (self.give.is_none() || self.creature_target.is_some()))
                    || (self.corpse_target.is_some()
                        && self.take.is_empty()
                        && matches!(self.present.as_slice(), [tool]
                            if tool.item == *source && tool.count == 1 && tool.fluid_subtype.is_none()))
            }
            (None, None) => true,
        }
    }
    pub fn cosmetic_targets(&self) -> impl Iterator<Item = &OutfitReward> {
        self.outfit.iter().chain(&self.outfits)
    }
    /// Paid exchanges and exact carried recipes repeat under distinct CommandRefs.
    pub fn is_paid_exchange(&self) -> bool {
        let guarded_sale = self.repeatable
            && !self.completes
            && self.carried_item.is_none()
            && self.world_claim.is_none()
            && self.state_ops.is_empty()
            && self.storage.iter().all(|state| state.preserve);
        ((self.storage.is_empty() && self.state_ops.is_empty())
            || self.carried_target.is_some()
            || guarded_sale)
            && self.participants.is_empty()
            && !self.take.is_empty()
            && self.give.is_some()
    }
    /// The lost-item turns reuse the normal reward writer with stricter custody.
    pub fn recovery_item(&self) -> Option<&str> {
        let suffix = self
            .key
            .strip_prefix("oteryn:quest-reward/qc-twenty-miles-recover-")?;
        let item = match suffix {
            "skull" => "oteryn:item.tibia.i21770",
            "cursed-gold" => "oteryn:item.tibia.i21746",
            "wedding-ring" => "oteryn:item.tibia.i21745",
            "blue-slab" | "blue-slab-after-report" => "oteryn:item.tibia.i21753",
            "yellow-slab" | "yellow-slab-after-report" => "oteryn:item.tibia.i21861",
            "red-slab" => "oteryn:item.tibia.i21862",
            "sea-ear" | "sea-ear-after-report" => "oteryn:item.tibia.i21754",
            "time-compass" => "oteryn:item.tibia.i21795",
            _ => return None,
        };
        (self.quest == "oteryn:quest.twenty_miles_beneath_the_sea_quest"
            && self.npc == "oteryn:npc.guardian_of_the_deep_seas"
            && self.per_occurrence_mint
            && self.take.is_empty()
            && self.give.as_ref().is_some_and(|reward| {
                reward.item == item
                    && reward.count == 1
                    && reward.contents.is_empty()
                    && reward.additional.is_empty()
            })
            && matches!(self.storage.as_slice(), [stage] if
                stage.track == "oteryn:quest-progress/qc/twenty_miles/stage" && stage.preserve)
            && matches!(self.state_ops.as_slice(), [StateOperation {
                track, from: StateCondition::Any, effect: StateMutation::Add { value: 1 },
            }] if track == "oteryn:quest-progress/qc/twenty_miles/replacements"))
        .then_some(item)
    }

    fn pays_from_track(&self) -> bool {
        self.per_occurrence_mint
            && self.give.is_some()
            && !self.completes
            && self.storage.is_empty()
            && self.take.is_empty()
            && self.fee.is_none()
            && matches!(self.state_ops.first(), Some(StateOperation {
                from: StateCondition::Between { minimum, .. },
                effect: StateMutation::Add { value },
                ..
            }) if *value < 0 && value.checked_neg().is_some_and(|price| price <= *minimum))
    }

    fn value_only_guarded(&self) -> bool {
        // Repeatable source trades spend exact admitted inputs and produce a
        // native backpack MINT in the same fenced transaction.
        self.weighted_exchange.is_some()
            || self.recovery_item().is_some()
            || self.corpse_transform().is_some()
            || temporal_payment::guarded(self)
            || super::world_contributions::ship_coal(self).is_some()
            || (self.per_occurrence_mint
                && (self.state_ops.iter().any(|operation| {
                    matches!(&operation.from, StateCondition::ElapsedAtLeast { seconds } if *seconds > 0)
                        && matches!(operation.effect, StateMutation::SetNow)
                }) || oteryn_gameplay_world_change::owner::timed_hatch::reward(&self.key, &self.quest)
                    .is_some_and(|event| self.npc == event.hatch.npc
                        && self.give.as_ref().is_some_and(|give| give.item == event.hatch.reward_item
                            && give.count == 1 && give.contents.is_empty()
                            && give.additional.is_empty() && give.backpack_outputs.is_empty()))))
            || self.pays_from_track()
            || (self.repeatable
                && (!self.take.is_empty() || self.fee.is_some())
                && (self.give.is_some() || self.experience.is_some() || self.world_contribution.is_some()))
            || (!self.take.is_empty() && self.give.is_some())
            || self.cosmetic_targets().any(|target| {
                (target.addons == 0
                    && target.sex.is_none()
                    && self.forbids_outfits.contains(&target.outfit))
                    || self.forbids_addons.iter().any(|guard| {
                        target.outfit == guard.outfit
                            && target.addons & guard.addons != 0
                            && (target.sex.is_none()
                                || target.sex == guard.sex.or(self.creation_sex))
                    })
            })
    }

    /// A dialogue can advance its topic under the existing quest and Premium
    /// guards while leaving durable progress and inventory unchanged.
    fn is_guarded_topic_change(&self) -> bool {
        if self.topic == self.next_topic
            || self.storage.is_empty()
            || self.storage.iter().any(|state| {
                state.set_if.is_some()
                    || state.add.is_some()
                    || state.increment
                    || state.at_least
                    || state.read_only
                    || (!state.preserve
                        && (state.minimum != state.maximum || state.set != state.minimum))
            })
        {
            return false;
        }
        // Opt in only to conversation state and read predicates. Comparing the
        // closed shape also excludes newly added reward effects by default.
        let dialogue = serde_json::from_value::<Self>(serde_json::json!({
            "key": self.key, "quest": self.quest, "npc": self.npc, "keywords": self.keywords,
            "topic": self.topic, "next_topic": self.next_topic, "storage": self.storage,
            "requires": self.requires, "requires_premium": self.requires_premium,
            "minimum_level": self.minimum_level, "npc_area": self.npc_area,
            "take": [], "give": null, "outfit": null, "achievement": null,
            "reply": self.reply, "failure_reply": self.failure_reply, "sources": self.sources
        }));
        dialogue.is_ok_and(|callback| callback == *self)
    }
}

/// Source-bound track metadata; writable declarations name the exact existing owner.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackDeclaration {
    #[serde(default)]
    writable: bool,
    key: String,
    quest: String,
    initial: i64,
    min: i64,
    max: i64,
    sources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    #[serde(default)]
    item_disguises: Vec<super::item_disguises::Rule>,
    #[serde(default)]
    tracks: Vec<TrackDeclaration>,
    callbacks: Vec<RewardCallback>,
}

const SHADOWS_OF_YALAHAR: &str =
    include_str!("../../../../../content/quests/npc-callbacks/shadows-of-yalahar.json");

/// Preserve the already shipped mission-one pin while adding the later callbacks.
pub(super) fn retain_shadows_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.shadows_of_yalahar_quest";
    let document: Document = serde_json::from_str(SHADOWS_OF_YALAHAR).map_err(|e| e.to_string())?;
    let mut additions = BTreeSet::new();
    for callback in &document.callbacks {
        additions.insert(reward_rule_key(callback)?);
        additions.insert(callback.key.clone());
    }
    let map_callbacks = super::world_callbacks::load()?;
    for callback in map_callbacks
        .iter()
        .filter(|c| c.key.starts_with("oteryn:quest-callback/shadows-"))
    {
        additions.insert(callback.key.clone());
        if callback.item_reward().is_some() {
            additions.insert(super::world_callbacks::value_marker_key(callback)?);
        }
    }
    let mut tracks = catalogue.tracks.clone();
    tracks
        .remove("oteryn:quest-progress/crystalserver/quest/u8_5/shadows_of_yalahar/m02_dispenser");
    tracks.remove("oteryn:quest-progress/quest/u8_5/shadows_of_yalahar/door_02");
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(key, transition)| transition.quest == QUEST && !additions.contains(*key))
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    if catalogue.definition_hash(QUEST).is_some() {
        let hash = super::definition_hash(QUEST, &tracks, &transitions);
        catalogue
            .predecessors
            .entry(QUEST.into())
            .or_default()
            .push(super::NpcDefinitionPredecessor {
                hash,
                defaults: BTreeMap::new(),
            });
    }
    Ok(())
}

// Cartography 101's captured assignment stays offline pending the landmark and report bindings.
const DOCUMENTS: &[&str] = &[
    include_str!("../../../../../content/quests/shared-reward-callbacks.json"),
    include_str!("../../../../../content/quests/npc-callbacks/q115-secret-library.json"),
    include_str!("../../../../../content/quests/chosen-reward-callbacks.json"),
    include_str!("../../../../../content/quests/npc-callbacks/classic-missions.json"),
    include_str!("../../../../../content/quests/native-reward-callbacks/engclaim.json"),
    OUTFIT_COMPLETIONS,
    include_str!("../../../../../content/quests/npc-callbacks/ape-city.json"),
    include_str!("../../../../../content/quests/npc-callbacks/beginning.json"),
    include_str!("../../../../../content/quests/npc-callbacks/bewitched.json"),
    include_str!("../../../../../content/quests/npc-callbacks/cartography-101.json"),
    include_str!("../../../../../content/quests/npc-callbacks/classic-quest-rewards.json"),
    include_str!("../../../../../content/quests/npc-callbacks/classic-quests.json"),
    include_str!("../../../../../content/quests/npc-callbacks/fibula.json"),
    include_str!("../../../../../content/quests/npc-callbacks/frosty-sleighs.json"),
    include_str!("../../../../../content/quests/npc-callbacks/gnome-dailies.json"),
    include_str!("../../../../../content/quests/npc-callbacks/hunting-tasks.json"),
    include_str!("../../../../../content/quests/npc-callbacks/l13-outfits.json"),
    include_str!("../../../../../content/quests/npc-callbacks/horse-station.json"),
    include_str!("../../../../../content/quests/npc-callbacks/hunter-glove-sales.json"),
    include_str!("../../../../../content/quests/npc-callbacks/hunter-hymn.json"),
    include_str!("../../../../../content/quests/npc-callbacks/isle-of-evil.json"),
    include_str!("../../../../../content/quests/npc-callbacks/battle-mage-completions.json"),
    include_str!("../../../../../content/quests/npc-callbacks/emael-catalysts.json"),
    include_str!("../../../../../content/quests/npc-callbacks/forbidden-fruit.json"),
    include_str!("../../../../../content/quests/npc-callbacks/gravedigger-of-drefia.json"),
    include_str!("../../../../../content/quests/npc-callbacks/l2-ready-stories.json"),
    include_str!("../../../../../content/quests/npc-callbacks/l6-stories.json"),
    include_str!("../../../../../content/quests/npc-callbacks/last-creep.json"),
    include_str!("../../../../../content/quests/npc-callbacks/token-exchanges.json"),
    include_str!("../../../../../content/quests/npc-callbacks/wrath-city.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m09-rookie.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m13-goblin-capture.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m13-guardcatcher.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m13-rotworm-sample.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m13-siflind-paint.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m13-slug-sample.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m16-targuna-marker.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m20-cursed-crystal-recipes.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m56-cursed-crystal-wax.json"),
    include_str!("../../../../../content/quests/npc-callbacks/m39-stories.json"),
    include_str!("../../../../../content/quests/npc-callbacks/machinery-of-war.json"),
    include_str!("../../../../../content/quests/npc-callbacks/no-rest-for-the-wicked.json"),
    NOMADS_LAND,
    include_str!("../../../../../content/quests/npc-callbacks/numbered-keys.json"),
    include_str!("../../../../../content/quests/npc-callbacks/newhaven-gustavo.json"),
    include_str!("../../../../../content/quests/npc-callbacks/lantern-standard.json"),
    include_str!("../../../../../content/quests/npc-callbacks/oramond-native-roots.json"),
    include_str!("../../../../../content/quests/npc-callbacks/orc-king-greeting.json"),
    include_str!("../../../../../content/quests/npc-callbacks/podzilla-rathleton.json"),
    include_str!("../../../../../content/quests/npc-callbacks/q115-rookie-guard.json"),
    include_str!("../../../../../content/quests/npc-callbacks/qc-programmes.json"),
    include_str!("../../../../../content/quests/npc-callbacks/radiant-expedition.json"),
    include_str!("../../../../../content/quests/npc-callbacks/qc-twenty-miles.json"),
    include_str!("../../../../../content/quests/npc-callbacks/q115-dream-warden.json"),
    include_str!("../../../../../content/quests/npc-callbacks/qd-sams-old-backpack.json"),
    include_str!("../../../../../content/quests/npc-callbacks/qd-steal-from-thieves.json"),
    include_str!("../../../../../content/quests/npc-callbacks/rathleton-civic.json"),
    include_str!("../../../../../content/quests/npc-callbacks/q115-pits.json"),
    include_str!("../../../../../content/quests/npc-callbacks/qnpcfx-koshei.json"),
    include_str!("../../../../../content/quests/npc-callbacks/qnpcfx-m10.json"),
    include_str!("../../../../../content/quests/npc-callbacks/quest-contacts.json"),
    include_str!("../../../../../content/quests/npc-callbacks/quest-handoffs.json"),
    QUESTPC7_PROGRAMMES,
    include_str!("../../../../../content/quests/npc-callbacks/rift-runner.json"),
    include_str!("../../../../../content/quests/npc-callbacks/ripptor.json"),
    include_str!("../../../../../content/quests/npc-callbacks/rookgaard-exchanges.json"),
    include_str!("../../../../../content/quests/npc-callbacks/rottin-wood.json"),
    SHADOWS_OF_YALAHAR,
    include_str!("../../../../../content/quests/npc-callbacks/sinatuki.json"),
    include_str!("../../../../../content/quests/npc-callbacks/stampor.json"),
    include_str!("../../../../../content/quests/npc-callbacks/travora-tickets.json"),
    WARRIOR_COMPLETIONS,
    include_str!("../../../../../content/quests/native-reward-callbacks/nrwicked.json"),
    // Append Explorer Society so its corpse targets follow the retained live creature callbacks.
    include_str!("../../../../../content/quests/npc-callbacks/explorer-society.json"),
    include_str!("../../../../../content/quests/npc-callbacks/sea-of-light.json"),
    include_str!("../../../../../content/quests/npc-callbacks/secret-service-packages.json"),
    include_str!("../../../../../content/quests/npc-callbacks/spirithunters.json"),
    include_str!("../../../../../content/quests/npc-callbacks/tibia-tales.json"),
    include_str!("../../../../../content/quests/npc-callbacks/too-hot-finale.json"),
    include_str!("../../../../../content/quests/npc-callbacks/too-hot-to-handle.json"),
    include_str!("../../../../../content/quests/npc-callbacks/tower-defence.json"),
    UNNATURAL_SELECTION_JOURNEY,
    include_str!("../../../../../content/quests/npc-callbacks/vampire-hunter.json"),
    include_str!("../../../../../content/quests/npc-callbacks/wrath-payback.json"),
    include_str!("../../../../../content/quests/npc-callbacks/what-a-foolish-quest.json"),
];

const OUTFIT_COMPLETIONS: &str =
    include_str!("../../../../../content/quests/npc-callbacks/outfit-completions.json");

const UNNATURAL_SELECTION_JOURNEY: &str =
    include_str!("../../../../../content/quests/npc-callbacks/unnatural-selection-journey.json");

/// Retain saves from before the Firewater Burn NPC transitions; the earlier
/// pre-journey definition stays pinned in `published_quest_pins`.
pub(super) fn retain_unnatural_selection_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    const FIREWATER: &str = "oteryn:quest-reward/unnatural-selection/firewater-";
    let quest = "oteryn:quest.unnatural_selection_quest";
    let mut previous = catalogue
        .transitions
        .iter()
        .filter(|(_, transition)| transition.quest == quest)
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect::<BTreeMap<_, _>>();
    for callback in parse(UNNATURAL_SELECTION_JOURNEY)? {
        if callback.key.starts_with(FIREWATER) {
            previous.remove(&callback.key);
            previous.remove(&reward_rule_key(&callback)?);
        }
    }
    let hash = super::definition_hash(quest, &catalogue.tracks, &previous);
    catalogue
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

const WARRIOR_COMPLETIONS: &str =
    include_str!("../../../../../content/quests/npc-callbacks/warrior-completions.json");
const NOMADS_LAND: &str =
    include_str!("../../../../../content/quests/npc-callbacks/nomads-land.json");

const QUESTPC7_PROGRAMMES: &str =
    include_str!("../../../../../content/quests/npc-callbacks/questpc7-programmes.json");

/// The alternate commissioners share the original tracks. Existing commissions
/// retain their definition witness while continuing through the same stages.
pub(super) fn retain_golden_reward_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    let quest = "oteryn:quest.golden_outfits_quest";
    let mut previous = catalogue.transitions.clone();
    for callback in parse(QUESTPC7_PROGRAMMES)?.into_iter().filter(|callback| {
        callback.quest == quest
            && matches!(
                callback.npc.as_str(),
                "oteryn:npc.emperor_kruzak" | "oteryn:npc.queen_eloise"
            )
    }) {
        if previous.remove(&callback.key).is_none()
            || previous.remove(&reward_rule_key(&callback)?).is_none()
        {
            return Err(format!(
                "missing alternate Golden commission {}",
                callback.key
            ));
        }
    }
    let hash = super::definition_hash(quest, &catalogue.tracks, &previous);
    catalogue
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

/// Accept the previously published Oramond pin. The added participants keep
/// the native vote track's owner, range and default.
pub(super) fn retain_oramond_civic_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    let election =
        oteryn_gameplay_world_change::owner::civic::rathleton().ok_or("missing civic election")?;
    let owner = catalogue
        .track(&election.rights)
        .ok_or("missing Oramond vote track")?
        .quest
        .clone();
    let mut previous = catalogue.transitions.clone();
    for ballot in &election.ballots {
        previous.remove(&participant_key(&ballot.transition, 0));
    }
    let mut report = load()?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-reward/oramond/native-roots-report")
        .ok_or("missing Oramond root report")?;
    let current_marker = reward_rule_key(&report)?;
    let marker = previous.remove(&current_marker);
    report.state_ops.clear();
    previous.insert(report.key.clone(), primary_transition(&report)?);
    if let Some(mut marker) = marker {
        marker.key = reward_rule_key(&report)?;
        if published_markers::needs_marker(&report, &published_markers::keys()?) {
            previous.insert(marker.key.clone(), marker);
        }
    }
    let hash = super::definition_hash(&owner, &catalogue.tracks, &previous);
    catalogue
        .predecessors
        .entry(owner)
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

/// The two completion branches add transitions without changing any prior track defaults.
pub(super) fn retain_warrior_reward_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    retain_additive_reward_predecessor(
        catalogue,
        "oteryn:quest.outfit_and_addon_quests",
        parse(WARRIOR_COMPLETIONS)?,
    )
}

/// Arito adds two transitions to the existing shared Tibia Tales state.
pub(super) fn retain_arito_reward_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    retain_additive_reward_predecessor(
        catalogue,
        "oteryn:quest.tibia_tales",
        parse(NOMADS_LAND)?
            .into_iter()
            .filter(|row| row.npc == "oteryn:npc.arito"),
    )
}

fn retain_additive_reward_predecessor(
    catalogue: &mut QuestStateCatalogue,
    quest: &str,
    callbacks: impl IntoIterator<Item = RewardCallback>,
) -> Result<(), String> {
    let mut previous = catalogue.transitions.clone();
    for callback in callbacks {
        if previous.remove(&callback.key).is_none()
            || previous.remove(&reward_rule_key(&callback)?).is_none()
        {
            return Err(format!("missing additive reward callback {}", callback.key));
        }
    }
    let hash = super::definition_hash(quest, &catalogue.tracks, &previous);
    catalogue
        .predecessors
        .entry(quest.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: BTreeMap::new(),
        });
    Ok(())
}

/// Keep the pre-exchange Friends and Traders save readable. Only these three
/// callbacks, their value markers and their counters changed the definition.
pub(super) fn retain_cyclops_predecessor(active: &mut QuestStateCatalogue) -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.friends_and_traders";
    let mut tracks: BTreeMap<_, _> = active
        .tracks
        .iter()
        .filter(|(_, track)| track.quest == QUEST)
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let mut transitions: BTreeMap<_, _> = active
        .transitions
        .iter()
        .filter(|(_, transition)| transition.quest == QUEST)
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    let callbacks = load()?;
    for key in [
        "oteryn:quest-reward/qc-friends-soul-orbs",
        "oteryn:quest-reward/qc-friends-melt-gold",
        "oteryn:quest-reward/qc-friends-gear-wheel",
    ] {
        let row = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
        let counter = &row.counter.as_ref().ok_or(key)?.track;
        tracks.remove(counter).ok_or(key)?;
        transitions.remove(key).ok_or(key)?;
        transitions.remove(&reward_rule_key(row)?).ok_or(key)?;
    }
    let hash = super::definition_hash(QUEST, &tracks, &transitions);
    active
        .predecessors
        .entry(QUEST.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash,
            defaults: tracks
                .into_iter()
                .map(|(key, track)| (key, track.initial))
                .collect(),
        });
    Ok(())
}

/// The commission adds tracks and changes the two addon authority markers.
pub(super) fn retain_dream_warden_predecessors(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    const TRACK: &str = "oteryn:quest-progress/roshamuul/dream-warden/";
    let mut previous = catalogue.transitions.clone();
    previous.retain(|_, transition| {
        !transition
            .effects
            .iter()
            .any(|effect| effect.track.starts_with(TRACK))
    });
    for callback in embedded_document(&[], &[])?
        .callbacks
        .iter()
        .filter(|callback| {
            callback.key.starts_with("oteryn:quest-reward/q115-")
                || callback
                    .key
                    .starts_with("oteryn:quest-reward/l8-dream-warden-")
        })
    {
        let Some(mut marker) = previous.remove(&reward_rule_key(callback)?) else {
            continue;
        };
        if callback
            .key
            .starts_with("oteryn:quest-reward/l8-dream-warden-")
        {
            let mut prior = callback.clone();
            prior.addon_only = false;
            marker.key = reward_rule_key(&prior)?;
            previous.insert(marker.key.clone(), marker);
        }
    }
    let mut tracks = catalogue.tracks.clone();
    tracks.retain(|key, _| !key.starts_with(TRACK));
    for quest in [
        "oteryn:quest.outfit_and_addon_quests",
        "oteryn:quest.roshamuul_quest",
    ] {
        let hash = super::definition_hash(quest, &tracks, &previous);
        let hash = super::published_quest_pins::published_hash(quest, hash);
        catalogue
            .predecessors
            .entry(quest.into())
            .or_default()
            .push(super::NpcDefinitionPredecessor {
                hash,
                defaults: BTreeMap::new(),
            });
    }
    Ok(())
}

/// The current immutable catalogue's explicit authored callbacks plus the retained source owners.
pub fn load_for(catalogue: &QuestStateCatalogue) -> Result<Vec<RewardCallback>, String> {
    Ok(resolved_callbacks(catalogue)?.to_vec())
}

/// Borrow the validated reward records for this immutable catalogue.
pub fn resolved_callbacks(catalogue: &QuestStateCatalogue) -> Result<&[RewardCallback], String> {
    match &catalogue.authored_bindings {
        Some(bindings) => Ok(&bindings.rewards),
        None => {
            let callbacks = embedded_callbacks()?;
            if callbacks.len() > super::authored_bindings::MAX_BOUND_STAGES {
                return Err("authored/base reward binding collision or bound".into());
            }
            Ok(callbacks)
        }
    }
}

/// Both reward authoring paths must resolve receipts within the callback's quest.
pub(super) fn validate_receipt_predicates(
    catalogue: &QuestStateCatalogue,
    callback: &RewardCallback,
) -> Result<(), String> {
    for requirement in &callback.required_receipts {
        if !catalogue
            .transition(&requirement.transition)
            .is_some_and(|transition| transition.quest == callback.quest)
            || !catalogue.track(&requirement.track).is_some_and(|track| {
                track.quest == callback.quest
                    && (track.min..=track.max).contains(&requirement.value)
            })
        {
            return Err(format!(
                "foreign or invalid receipt predicate {}",
                callback.key
            ));
        }
    }
    Ok(())
}

pub(super) fn compose_callbacks(
    bindings: &super::authored_bindings::Bindings,
) -> Result<Vec<RewardCallback>, String> {
    let mut callbacks = load()?;
    callbacks.extend(bindings.reward_callbacks().cloned());
    if callbacks.len() > super::authored_bindings::MAX_BOUND_STAGES
        || callbacks
            .iter()
            .map(|c| &c.key)
            .collect::<BTreeSet<_>>()
            .len()
            != callbacks.len()
    {
        return Err("authored/base reward binding collision or bound".into());
    }
    Ok(callbacks)
}

/// NPC offer selection excludes donor-unavailable missions. Raw callbacks remain
/// available to immutable receipt reconciliation and catalogue validation.
pub fn offered_for(catalogue: &QuestStateCatalogue) -> Result<Vec<RewardCallback>, String> {
    let mut callbacks = load_for(catalogue)?;
    // A replacement can retire a source offer only in a catalogue that admits it.
    callbacks.retain(|callback| {
        callback.blessing_purchase.is_none()
            && catalogue.transition(&callback.key).is_some()
            && !phantom_army_source_only(&callback.key)
            && !superseded_arito_offer(&callback.key)
            && super::authored_bindings::personal_event_offered(callback)
    });
    retain_offered_callbacks(&mut callbacks);
    // Civic confirmations must match the exact ballot prepared by Marvin.
    if let Some(election) = oteryn_gameplay_world_change::owner::civic::rathleton() {
        callbacks.retain(|callback| callback.quest != election.quest);
    }
    Ok(callbacks)
}

// Arito's #3497 callbacks (Crystal 201189f8 data-global/npc/arito.lua:74-105) stay bound
// so their transitions and receipts resolve, but Nomads' Land owns the offered referral
// and payout (nomads-land-arito-referral, nomads-land-arito-acquitted), so no NPC offers
// the same keyword, topic and storage step twice.
fn superseded_arito_offer(key: &str) -> bool {
    matches!(
        key,
        "oteryn:quest-reward/aritos-task/accept" | "oteryn:quest-reward/aritos-task/acquitted"
    )
}

// Battlefield settlement is still held. The chosen saved-state report is the
// sole executable reward owner, including for characters already at stage 20.
pub(super) fn phantom_army_source_only(key: &str) -> bool {
    matches!(
        key,
        "oteryn:quest-reward/l2-zalamon-phantom-accept" | "oteryn:quest-reward/l2-zalamon-finish"
    )
}

/// Select one carried-use programme before evaluating its writable guards.
/// The complete callback catalogue still owns replay for either programme.
pub fn fresh_carried_source(
    callback: &RewardCallback,
    catalogue: &QuestStateCatalogue,
    tracks: &BTreeMap<String, i64>,
) -> bool {
    const AUTHORED_SLUG: &str = "oteryn:quest-reward/questpc7-goblin-slug-sample";
    const OLD_SLUG: &str = "oteryn:quest-reward/goblin-merchant/slug-sample";
    const ODOURS: &str = "oteryn:quest-progress/questpc7/goblin/odours";
    if callback.key == OLD_SLUG {
        return catalogue.transition(AUTHORED_SLUG).is_none()
            || tracks.get(ODOURS).is_none_or(|value| *value < 0);
    }
    const CHOSEN_VERSES: &str = "oteryn:quest-reward/chosen/hunter-outfits/verse-";
    const SOURCE_VERSES: &str = "oteryn:quest-reward/hunter-hymn-verse-";
    let chosen = callback.key.strip_prefix(CHOSEN_VERSES);
    let source = callback.key.strip_prefix(SOURCE_VERSES);
    let Some(verse) = chosen.or(source) else {
        return true;
    };
    if catalogue
        .transition(&format!("{CHOSEN_VERSES}{verse}"))
        .is_none()
        || catalogue
            .transition(&format!("{SOURCE_VERSES}{verse}"))
            .is_none()
    {
        return true;
    }
    let chosen_progress = (1..=4).any(|index| {
        tracks.get(&format!(
            "oteryn:quest-progress/hunter-outfits/verse-{index}"
        )) == Some(&1)
    });
    let source_progress = (1..=4).any(|index| {
        tracks.get(&format!(
            "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet{index:02}"
        )) == Some(&1)
    });
    chosen.is_some() == (chosen_progress || !source_progress)
}

#[cfg(test)]
#[test]
fn hunter_sheets_admit_one_fresh_family_and_continue_an_existing_verse() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let saved_source = BTreeMap::from([(
        "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet01".into(),
        1,
    )]);
    let empty = BTreeMap::new();
    for (number, item) in (1..=4).zip(6087..=6090) {
        let item = format!("oteryn:item.tibia.i{item}");
        let candidates = callbacks
            .iter()
            .filter(|row| row.carried_item.as_deref() == Some(&item))
            .collect::<Vec<_>>();
        assert_eq!(candidates.len(), 2, "{item} keeps both receipt keys");
        assert!(
            candidates.iter().all(|row| row.take.len() == 1
                && row.take[0].item == item
                && row.take[0].count == 1)
        );
        for (tracks, key) in [
            (
                &empty,
                format!("oteryn:quest-reward/chosen/hunter-outfits/verse-{number}"),
            ),
            (
                &saved_source,
                format!("oteryn:quest-reward/hunter-hymn-verse-{number}"),
            ),
        ] {
            let routed = candidates
                .iter()
                .filter(|callback| fresh_carried_source(callback, catalogue, tracks))
                .map(|callback| callback.key.as_str())
                .collect::<Vec<_>>();
            assert_eq!(routed, [key], "{item}");
        }
    }
    Ok(())
}

fn retain_offered_callbacks(callbacks: &mut Vec<RewardCallback>) {
    // Elane's common sale handles free accounts and completed outfits. Keep the
    // earlier free-only transition available to replay its durable receipts.
    let elane_sale = callbacks.iter().any(|callback| {
        callback.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale"
    });
    let elane_addon = callbacks
        .iter()
        .any(|callback| callback.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves");
    callbacks.retain(|callback| {
        // Historical Sinatuki exchanges still resolve for receipt recovery.
        !sinatuki::historical(callback)
            && super::authored_bindings::personal_event_offered(callback)
            && (!elane_sale
                || callback.key != "oteryn:quest-reward/l8-hunter-elane-gloves-sale-free")
            && (!elane_addon || callback.key != "oteryn:quest-reward/l8-hunter-elane-gloves")
    });
}

#[cfg(test)]
#[test]
fn elane_has_one_fresh_addon_hand_in_and_both_receipt_keys() -> Result<(), String> {
    const CHOSEN: &str = "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves";
    const LEGACY: &str = "oteryn:quest-reward/l8-hunter-elane-gloves";
    let callbacks = load()?;
    let mut fresh = callbacks
        .iter()
        .filter(|callback| matches!(callback.key.as_str(), CHOSEN | LEGACY))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(fresh.len(), 2);
    assert!(fresh.iter().all(|callback| {
        callback.topic == 8
            && callback.requires_premium
            && callback.take.len() == 1
            && callback.take[0].item == "oteryn:item.tibia.i5875"
            && callback.take[0].count == 1
    }));
    retain_offered_callbacks(&mut fresh);
    assert_eq!(
        fresh.iter().map(|row| row.key.as_str()).collect::<Vec<_>>(),
        [CHOSEN]
    );
    assert!(fresh[0].addon_only);
    Ok(())
}

#[cfg(test)]
#[test]
fn the_common_elane_sale_is_the_only_fresh_sale_when_both_are_registered() -> Result<(), String> {
    let callbacks = load()?;
    let common = callbacks
        .iter()
        .find(|callback| {
            callback.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale"
        })
        .ok_or("common Elane sale")?;
    let mut free_sale = common.clone();
    free_sale.key = "oteryn:quest-reward/l8-hunter-elane-gloves-sale-free".into();
    let mut legola = free_sale.clone();
    legola.npc = "oteryn:npc.legola".into();
    legola.key = "oteryn:quest-reward/l8-hunter-gloves-sale-free".into();
    let mut composed = vec![free_sale, common.clone(), legola.clone()];
    retain_offered_callbacks(&mut composed);
    assert_eq!(composed, [common.clone(), legola]);
    let payment = common.give.as_ref().ok_or("Elane sale payment")?;
    assert_eq!(
        (payment.item.as_str(), payment.count),
        ("oteryn:item.tibia.i3035", 20)
    );
    assert_eq!(common.take.len(), 1);
    assert_eq!(
        (common.take[0].item.as_str(), common.take[0].count),
        ("oteryn:item.tibia.i5875", 1)
    );
    Ok(())
}

pub const PARCEL_TRACK_PREFIX: &str = "oteryn:quest-progress/spike/lower/parcel/";
pub const PARCEL_GREETING: &str = "Do you have something to deliver?";

static CALLBACK_DOCUMENT: OnceLock<Result<Document, String>> = OnceLock::new();

pub fn parcel_outpost(x: i32, y: i32, floor: i16) -> Option<&'static str> {
    let rows = embedded_callbacks().ok()?;
    let row = rows.iter().find(|row| {
        row.npc == "oteryn:npc.gnome_trooper"
            && row
                .npc_area
                .as_ref()
                .is_some_and(|area| area.contains(x, y, floor))
    })?;
    Some(&row.storage.first()?.track)
}

pub fn accepts_parcel(site: &str, tracks: &BTreeMap<String, i64>) -> bool {
    (1..=4).contains(
        tracks
            .get("oteryn:quest-progress/spike/lower/parcel/progress")
            .unwrap_or(&0),
    ) && tracks.get(site).copied().unwrap_or(0) == 0
}

pub use colours_peer::ColoursFaction;

/// The event vote belongs to a successful native pairing callback.
pub fn colours_competition_entrant(key: &str) -> Option<ColoursFaction> {
    colours_peer::entrant(key)
}

/// Authored reward callbacks and their retained source owners.
pub fn load() -> Result<Vec<RewardCallback>, String> {
    Ok(embedded_callbacks()?.to_vec())
}

pub fn breaks_on_drop(item: &str, revision: &str) -> bool {
    revision == "definition-r1"
        && embedded_callbacks().is_ok_and(|callbacks| {
            callbacks.iter().any(|callback| {
                callback.fragile_on_drop
                    && callback.give.as_ref().is_some_and(|give| give.item == item)
            })
        })
}

fn embedded_callbacks() -> Result<&'static [RewardCallback], String> {
    Ok(&load_document()?.callbacks)
}

fn embedded_document(native: &[(&str, &str)], npc: &[(&str, &str)]) -> Result<Document, String> {
    let mut document = parse_documents(DOCUMENTS)?;
    let first = sinatuki::feeding_rows(&document.callbacks)?;
    let template = first.first().ok_or("empty Sinatuki feeding catalogue")?;
    document.tracks.push(TrackDeclaration {
        key: sinatuki::CONTRIBUTION.into(),
        quest: template.quest.clone(),
        initial: 0,
        min: 0,
        max: 99,
        writable: true,
        sources: template.sources.clone(),
    });
    document.callbacks.extend(first);
    document
        .callbacks
        .extend(super::world_change_journals::npc_callbacks()?);
    let capacity = questpc7_registry_bounds::PER_DOCUMENT * DOCUMENTS.len();
    let mut document = validate_document_with_capacity(document, capacity)?;
    if native.is_empty() && npc.is_empty() {
        return Ok(document);
    }

    let entry_budget = super::authored_bindings::MAX_BOUND_STAGES;
    if native.len().saturating_add(npc.len()) > entry_budget {
        return Err("reward callback entry document bounds".into());
    }
    let mut owners = Vec::new();
    // Preserve the published precedence and check only collisions involving new rows.
    for &(name, text) in native.iter().chain(npc) {
        let entry = parse_registry_document(text).map_err(|error| format!("{name}: {error}"))?;
        for callback in entry.callbacks {
            if document.callbacks.iter().any(|existing| {
                existing.key == callback.key || same_callback_event(existing, &callback)
            }) {
                return Err(format!(
                    "{name}: reward callback collision {}",
                    callback.key
                ));
            }
            owners.push((callback.key.clone(), name));
            document.callbacks.push(callback);
        }
        for track in entry.tracks {
            if document
                .tracks
                .iter()
                .any(|existing| existing.key == track.key)
            {
                return Err(format!("{name}: duplicate reward track {}", track.key));
            }
            owners.push((track.key.clone(), name));
            document.tracks.push(track);
        }
        document.item_disguises.extend(entry.item_disguises);
        if !super::item_disguises::valid(&document.item_disguises) {
            return Err(format!("{name}: invalid quest item disguises"));
        }
        if document.callbacks.len() > capacity + entry_budget
            || document.tracks.len() > capacity + entry_budget
        {
            return Err(format!("{name}: reward callback entry bounds"));
        }
    }
    validate_document_with_capacity(document, capacity + entry_budget)
        .map_err(|error| crate::r4_entries::name_entries(error, &owners))
}

pub(super) fn same_callback_event(left: &RewardCallback, right: &RewardCallback) -> bool {
    match (&left.world_claim, &right.world_claim) {
        (Some(left), Some(right)) => return left.key == right.key,
        (Some(_), None) | (None, Some(_)) => return false,
        (None, None) => {}
    }
    match (&left.carried_item, &right.carried_item) {
        (Some(left_item), Some(right_item)) => {
            return left_item == right_item
                && left.carried_target == right.carried_target
                && left.creature_target == right.creature_target
                && left.fresh_corpse == right.fresh_corpse
                && left.corpse_target.is_some() == right.corpse_target.is_some()
                && left.self_target.is_some() == right.self_target.is_some()
                && left.peer_requires.is_some() == right.peer_requires.is_some()
                && areas_overlap(
                    left.survey.as_ref().and_then(Survey::constellation_site),
                    right.survey.as_ref().and_then(Survey::constellation_site),
                )
                && areas_overlap(left.self_target.as_ref(), right.self_target.as_ref());
        }
        (Some(_), None) | (None, Some(_)) => return false,
        (None, None) => {}
    }
    left.npc == right.npc
        && left.topic == right.topic
        && areas_overlap(left.npc_area.as_ref(), right.npc_area.as_ref())
        // Two phrase selectors can both accept a single utterance.
        && (left.msg_contains && right.msg_contains
            || left.keywords.iter().chain(&right.keywords)
                .any(|word| left.matches_keyword(word) && right.matches_keyword(word)))
}

fn areas_overlap(left: Option<&SelfTarget>, right: Option<&SelfTarget>) -> bool {
    left.zip(right).is_none_or(|(left, right)| {
        left.minimum.floor == right.minimum.floor
            && left.minimum.x <= right.maximum.x
            && right.minimum.x <= left.maximum.x
            && left.minimum.y <= right.maximum.y
            && right.minimum.y <= left.maximum.y
    })
}

pub(super) fn item_disguises() -> Result<Vec<super::item_disguises::Rule>, String> {
    Ok(load_document()?.item_disguises.clone())
}

fn parse_registry_document(text: &str) -> Result<Document, String> {
    let document: Document = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if document.callbacks.len() > questpc7_registry_bounds::PER_DOCUMENT
        || document.tracks.len() > questpc7_registry_bounds::PER_DOCUMENT
    {
        return Err("reward callback bounds".into());
    }
    if document.schema != 1 {
        return Err("reward callback schema".into());
    }
    Ok(document)
}

fn parse_documents(sources: &[&str]) -> Result<Document, String> {
    let maximum = questpc7_registry_bounds::combined_capacity(sources.len())?;
    let mut combined = Document {
        schema: 1,
        item_disguises: Vec::new(),
        tracks: Vec::new(),
        callbacks: Vec::new(),
    };
    if sources.is_empty() || sources.len() > DOCUMENTS.len() {
        return Err("reward callback source bounds".into());
    }
    for source in sources {
        let document = parse_registry_document(source)?;
        combined.item_disguises.extend(document.item_disguises);
        combined.tracks.extend(document.tracks);
        combined.callbacks.extend(document.callbacks);
    }
    colours_peer::append_after_opening(&mut combined)?;
    append_storkus_dust_deposits(&mut combined.callbacks)?;
    validate_document_with_capacity(combined, maximum)
}

// Stored 1 means collection has started and 21 means twenty dust were paid.
// Deposits update only the counter. The later mission report advances the quest.
fn append_storkus_dust_deposits(callbacks: &mut Vec<RewardCallback>) -> Result<(), String> {
    const HAND_IN: &str = "oteryn:quest-reward/inquisition-vampire-hunt-dust";
    const COLLECT: &str = "oteryn:quest-reward/inquisition-vampire-hunt-dust/collect";
    let Some(full) = callbacks.iter().find(|row| row.key == COLLECT).cloned() else {
        return Ok(());
    };
    let [questline, mission, dust] = full.storage.as_slice() else {
        return Err("Storkus dust storage".into());
    };
    let [payment] = full.take.as_slice() else {
        return Err("Storkus dust payment".into());
    };
    if !questline.preserve
        || !mission.preserve
        || dust.minimum != 1
        || dust.maximum != 1
        || dust.set != i64::from(payment.count) + 1
        || !(1..=20).contains(&payment.count)
    {
        return Err("Storkus dust counter bounds".into());
    }
    for saved in dust.minimum..dust.set {
        let remaining = payment
            .count
            .min(u16::try_from(dust.set - saved).map_err(|e| e.to_string())?);
        for count in 1..=remaining {
            if saved == dust.minimum && count == payment.count {
                continue;
            }
            let mut deposit = full.clone();
            deposit.key = format!("{HAND_IN}/deposit-{saved}-{count}");
            deposit.take[0].count = count;
            let finished = count == remaining;
            deposit.inventory = vec![InventoryRequirement {
                item: payment.item.clone(),
                minimum: u32::from(count),
                maximum: if finished { u32::MAX } else { u32::from(count) },
            }];
            deposit.storage[2].minimum = saved;
            deposit.storage[2].maximum = saved;
            deposit.storage[2].set = saved + i64::from(count);
            deposit.reply = vec![storkus_dust_reply(count, deposit.storage[2].set)];
            callbacks.push(deposit);
        }
    }
    Ok(())
}

/// The report unlocks at 21 because accepting the mission starts the counter at 1.
#[must_use]
pub fn storkus_dust_reply(count: u16, saved: i64) -> String {
    let remaining = 21 - saved;
    if remaining > 0 {
        format!("Ye've brought me {count} vampire dusts. Ye' need to bring {remaining} more.")
    } else {
        format!(
            "Ye've brought me {count} vampire dusts. Ask me for a mission to continue your quest."
        )
    }
}

pub(crate) fn validate_callbacks(callbacks: &[RewardCallback]) -> Result<(), String> {
    parse(&serde_json::json!({"schema":1,"callbacks":callbacks}).to_string()).map(|_| ())
}

pub(crate) fn valid_item_reward(reward: &ItemReward) -> bool {
    let item = |key: &str, count: u16| {
        key.len() <= 256
            && key.strip_prefix("oteryn:item.").is_some_and(|tail| {
                !tail.is_empty()
                    && tail.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"._/:-".contains(&b)
                    })
            })
            && (1..=100).contains(&count)
    };
    item(&reward.item, reward.count)
        && reward.valid_literal_text()
        && reward.additional.len() <= 19
        && (reward.additional.is_empty() || reward.backpack_outputs.is_empty())
        && reward
            .additional
            .iter()
            .all(|entry| item(&entry.item, entry.count) && entry.fluid_subtype.is_none())
        && reward.key_number.is_none_or(|key| {
            key != 0
                && reward.count == 1
                && reward.contents.is_empty()
                && reward.backpack_outputs.is_empty()
        })
        && (reward.contents.is_empty() || reward.backpack_outputs.is_empty())
        && reward.backpack_outputs.len() <= 19
        && reward.contents.len() <= 20
        && reward
            .contents
            .iter()
            .chain(&reward.backpack_outputs)
            .all(|entry| {
                item(&entry.item, entry.count)
                    && !entry
                        .fluid_subtype
                        .is_some_and(|fluid| fluid == 0 || entry.count != 1)
            })
}

fn parse(text: &str) -> Result<Vec<RewardCallback>, String> {
    parse_documents(&[text]).map(|document| document.callbacks)
}

fn external_track_owners() -> Result<&'static [(String, String)], String> {
    static OWNERS: std::sync::OnceLock<Result<Vec<(String, String)>, String>> =
        std::sync::OnceLock::new();
    OWNERS
        .get_or_init(|| {
            let mut owners = Vec::new();
            for callback in super::world_callbacks::load()? {
                owners.extend(
                    callback
                        .operations()
                        .filter(|operation| {
                            !matches!(operation.effect, StateMutation::Add { value: 0 })
                        })
                        .map(|operation| (callback.quest.clone(), operation.track.clone())),
                );
                for storage in callback.storage {
                    if !storage.read_only {
                        owners.push((callback.quest.clone(), storage.track));
                    }
                }
            }
            for objective in super::death_objectives::load()? {
                owners.push((objective.quest.clone(), objective.stage.clone()));
                owners.push((objective.quest.clone(), objective.counter.clone()));
            }
            Ok(owners)
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

fn load_document() -> Result<&'static Document, String> {
    CALLBACK_DOCUMENT
        .get_or_init(|| {
            embedded_document(
                crate::r4_entries::R4_NATIVE_REWARD_CALLBACKS,
                crate::r4_entries::R4_NPC_CALLBACKS,
            )
        })
        .as_ref()
        .map_err(Clone::clone)
}
#[cfg(test)]
fn parse_document(text: &str) -> Result<Document, String> {
    parse_documents(&[text])
}
fn validate_document_with_capacity(
    document: Document,
    capacity: usize,
) -> Result<Document, String> {
    if !super::item_disguises::valid(&document.item_disguises) {
        return Err("invalid quest item disguises".into());
    }
    let mut keys = BTreeSet::new();
    let slug = |value: &str, prefix: &str, alphabet: &[u8], maximum: usize| {
        value.len() <= maximum
            && value.strip_prefix(prefix).is_some_and(|tail| {
                !tail.is_empty()
                    && tail.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || alphabet.contains(&b)
                    })
            })
    };
    if document.schema != 1
        || document.callbacks.len() > capacity
        || document.tracks.len() > capacity
    {
        return Err("reward callback bounds".into());
    }
    let mut declarations = BTreeSet::new();
    // Journal callbacks are validated while their owner catalogue is initializing.
    // Only writable declarations need cross-catalogue ownership discovery.
    let external = if document.tracks.iter().any(|track| track.writable) {
        external_track_owners()?
    } else {
        &[]
    };
    for track in &document.tracks {
        if !slug(&track.key, "oteryn:", b"._/:-", 128)
            || !slug(&track.quest, "oteryn:", b"._/:-", 128)
            || !declarations.insert(&track.key)
            || track.min > track.initial
            || track.initial > track.max
            || track.sources.is_empty()
            || track.sources.len() > 8
            || track.sources.iter().any(|s| s.is_empty() || s.len() > 1024)
            || if track.writable {
                let owners: Vec<_> = document
                    .callbacks
                    .iter()
                    .flat_map(|c| {
                        c.storage
                            .iter()
                            .map(|s| (&c.quest, s.track.as_str()))
                            .chain(c.state_ops.iter().map(|s| (&c.quest, s.track.as_str())))
                            .chain(
                                c.participants
                                    .iter()
                                    .flat_map(|p| p.tracks().map(|key| (&p.quest, key))),
                            )
                    })
                    .chain(
                        external
                            .iter()
                            .map(|(quest, track)| (quest, track.as_str())),
                    )
                    .filter(|(_, key)| *key == track.key)
                    .map(|(owner, _)| owner)
                    .collect();
                owners.is_empty()
                    || owners
                        .iter()
                        .any(|owner| owner.as_str() != track.quest.as_str())
            } else {
                !document.callbacks.iter().any(|c| {
                    c.requires
                        .iter()
                        .chain(c.peer_requires.iter())
                        .any(|r| r.track == track.key)
                }) || document.callbacks.iter().any(|c| {
                    c.storage
                        .iter()
                        .map(|s| s.track.as_str())
                        .chain(c.state_ops.iter().map(|s| s.track.as_str()))
                        .chain(c.participants.iter().flat_map(QuestParticipant::tracks))
                        .any(|key| key == track.key)
                })
            }
        {
            return Err(format!(
                "invalid reward prerequisite declaration {}",
                track.key
            ));
        }
    }
    for c in &document.callbacks {
        if c.key == GNOMADNESS_RIPPTOR
            && (c.npc != "oteryn:npc.gnomadness"
                || c.mount.as_deref() != Some("oteryn:content.mount.noxious_ripptor")
                || c.carried_item.is_some()
                || !c.take.is_empty()
                || c.fee.is_some())
        {
            return Err(format!("invalid hazard reward {}", c.key));
        }
        if c.mount.as_ref().is_some_and(|mount| {
            !slug(mount, "oteryn:content.mount.", b"_", 160)
                || c.repeatable
                || c.storage.is_empty()
                || c.world_claim.is_some()
                || c.carried_exchange
                || c.carried_target.is_some()
                || c.survey.is_some()
                || if c.carried_item.is_some() {
                    !c.retains_carried_source() || c.requires_completed_quests.is_empty()
                } else {
                    c.take.is_empty() && c.key != GNOMADNESS_RIPPTOR
                }
                || c.cosmetic_targets().next().is_some()
                || c.give.is_some()
                || c.per_occurrence_mint
        }) || c.requirements.as_ref().is_some_and(|r| !r.valid())
            || c.give.as_ref().is_some_and(|g| !g.valid())
            || !c.valid_weighted_rewards()
        {
            return Err(format!("invalid lane reward extension {}", c.key));
        }
        if c.weighted_exchange
            .as_ref()
            .is_some_and(|exchange| !exchange.valid(c))
            || c.give
                .as_ref()
                .is_some_and(|reward| !valid_item_reward(reward))
            || (c.per_occurrence_mint
                && (c.give.is_none()
                    || c.cosmetic_targets().next().is_some()
                    // The PostgreSQL occurrence receipt requires an item-only mint.
                    || c.achievement.is_some()
                    || !c.achievement_progress.is_empty()))
            || c.experience
                .is_some_and(|amount| !(1..=super::QUESTGATE0_RL_05).contains(&amount))
        {
            return Err(format!("invalid reward value extension {}", c.key));
        }
        if c.blessing_purchase.as_ref().is_some_and(|purchase| {
            !slug(&purchase.service, "oteryn:service.blessing.", b"_", 128)
                || purchase.discount_gold > i64::MAX as u64
                || c.storage.len() != 1
                || c.storage[0].minimum != c.storage[0].maximum
                || c.storage[0].minimum.checked_add(1) != Some(c.storage[0].set)
                || c.storage[0].preserve
                || c.storage[0].at_least
                || c.completes
                || c.repeatable
                || c.topic != 0
                || c.next_topic != 0
                || c.world_claim.is_some()
                || c.carried_item.is_some()
                || c.requirements.is_some()
                || !c.requires.is_empty()
                || !c.required_claims.is_empty()
                || !c.required_receipts.is_empty()
                || !c.requires_completed_quests.is_empty()
                || !c.requires_outfits.is_empty()
                || !c.forbids_outfits.is_empty()
                || !c.requires_addons.is_empty()
                || !c.forbids_addons.is_empty()
                || !c.requires_actor_conditions.is_empty()
                || c.creation_sex.is_some()
                || !c.inventory.is_empty()
                || !c.present.is_empty()
                || c.map_mark.is_some()
                || c.account_reservation.is_some()
                || c.blessing_turn_in.is_some()
                || c.give.is_some()
                || c.fee.is_some()
                || !c.take.is_empty()
                || !c.state_ops.is_empty()
                || !c.participants.is_empty()
                || !c.weighted_rewards.is_empty()
                || c.counter.is_some()
                || c.cosmetic_targets().next().is_some()
                || c.achievement.is_some()
                || !c.achievement_progress.is_empty()
                || c.experience.is_some()
        }) || c.blessing_turn_in.as_ref().is_some_and(|turn_in| {
            !c.completes
                || c.repeatable
                || c.give.is_none()
                || !c.weighted_rewards.is_empty()
                || turn_in.refund_below_level <= 1
                || !(1..=8).contains(&turn_in.required.len())
                || turn_in.required.iter().collect::<BTreeSet<_>>().len() != turn_in.required.len()
                || turn_in
                    .required
                    .iter()
                    .any(|key| !slug(key, "oteryn:blessing.", b"_", 128))
        }) {
            return Err(format!("invalid quest blessing terms {}", c.key));
        }
        if (c.weekday.is_some() && c.npc != "oteryn:npc.rashid")
            || ((c.mint_decay.is_some() || c.fragile_on_drop)
                && (c.give.as_ref().is_none_or(|give| give.count != 1)
                    || !c.weighted_rewards.is_empty()
                    || c.world_claim.is_some()
                    || c.carried_item.is_some()))
            || c.mint_decay.as_ref().is_some_and(|decay| {
                decay.duration_millis == 0
                    || !slug(&decay.target, "oteryn:item.", b"_/-.", 128)
                    || c.give
                        .as_ref()
                        .is_some_and(|give| give.item == decay.target)
            })
        {
            return Err(format!("invalid quest mint or weekday policy {}", c.key));
        }
        let tracks: BTreeSet<_> = c.storage.iter().map(|s| &s.track).collect();
        let op_keys: BTreeSet<_> = c.state_ops.iter().map(|s| &s.track).collect();
        let participant_keys: BTreeSet<_> = c
            .participants
            .iter()
            .flat_map(|p| {
                p.storage
                    .iter()
                    .map(|s| &s.track)
                    .chain(p.state_ops.iter().map(|s| &s.track))
            })
            .collect();
        let participant_count: usize = c
            .participants
            .iter()
            .map(|p| p.storage.len() + p.state_ops.len())
            .sum();
        if (!c.participants.is_empty() && participant_key(&c.key, 0).len() > 128)
            || c.participants.len() > 3
            || c.participants
                .iter()
                .map(|p| &p.quest)
                .collect::<BTreeSet<_>>()
                .len()
                != c.participants.len()
            || op_keys.len() != c.state_ops.len()
            || !op_keys.is_disjoint(&tracks)
            || c.state_ops.iter().any(|s| !s.valid())
            || participant_keys.len() != participant_count
            || !participant_keys.is_disjoint(&op_keys)
            || !participant_keys.is_disjoint(&tracks)
            || c.requires
                .iter()
                .any(|r| participant_keys.contains(&r.track) || op_keys.contains(&r.track))
            || c.storage.len()
                + c.state_ops.len()
                + participant_count
                + usize::from(c.counter.is_some())
                > super::QUESTSTATE0_RL_02
            || c.participants.iter().any(|p| {
                p.quest == c.quest
                    || !slug(&p.quest, "oteryn:", b"._/:-", 128)
                    || (p.storage.is_empty() && p.state_ops.is_empty())
                    // Foreign participant receipts retain their separate eight-track contract.
                    || p.storage.len() + p.state_ops.len() > 8
                    || p.state_ops.iter().any(|s| !s.valid())
                    || p.storage
                        .iter()
                        .any(|s| !slug(&s.track, "oteryn:", b"._/:-", 128) || s.minimum > s.maximum)
            })
        {
            return Err(format!("invalid reward participants {}", c.key));
        }
        let inputs: BTreeSet<_> = c.take.iter().map(|s| &s.item).collect();
        let evidence: BTreeSet<_> = c.present.iter().map(|s| &s.item).collect();
        let requires: BTreeSet<_> = c.requires.iter().map(|s| &s.track).collect();
        if c.map_mark
            .as_ref()
            .is_some_and(|mark| !mark.valid() || c.carried_item.is_some())
            || !(slug(&c.key, "oteryn:quest-reward/", b"_/-", 128)
                || (c.is_save_restart_only()
                    && slug(
                        &c.key,
                        super::shared_world_progress::SAVE_EVENT_RESTART_PREFIX,
                        b"._/-",
                        128,
                    )))
            || c.survey.as_ref().is_some_and(|survey| {
                !survey.valid()
                    || !survey.valid_constellation(c)
                    || c.carried_item.is_none()
                    || c.carried_exchange
                    || c.carried_target.is_some()
                    || c.creature_target.is_some()
                    || c.self_target.is_some()
                    || c.peer_requires.is_some()
                    || c.corpse_target.is_some()
            })
            || c.npc_area.as_ref().is_some_and(|area| {
                !area.valid() || c.carried_item.is_some() || c.world_claim.is_some()
            })
            || c.self_target.as_ref().is_some_and(|area| {
                !area.valid()
                    || c.carried_item.is_none()
                    || c.carried_target.is_some()
                    || c.peer_requires.is_some()
                    || c.creature_target.is_some()
                    || c.storage.iter().all(|s| s.preserve)
            })
            || (!c.greeting_encounter.is_empty()
                && (c.greeting_encounter.len() > 8
                    || c.greeting_encounter
                        .iter()
                        .any(|key| !slug(key, "oteryn:creature.", b"_", 160))
                    || c.world_claim.is_some()
                    || c.carried_item.is_some()
                    || c.dice_outcome.is_some()
                    || c.topic != 0
                    || c.next_topic != 0
                    || c.keywords
                        .iter()
                        .any(|word| !matches!(word.as_str(), "hi" | "hello" | "hail"))
                    || !c.storage.iter().any(|state| {
                        state.maximum == state.minimum
                            && !state.preserve
                            && !state.increment
                            && !state.at_least
                            && state.add.is_none()
                            && state.set_if.is_none()
                            && state.maximum != state.set
                    })))
            || c.temporary_creature.as_ref().is_some_and(|spawn| {
                !slug(&spawn.creature, "oteryn:creature.", b"_", 160)
                    || !(1..=60_000).contains(&spawn.lifetime_ms)
                    || c.carried_exchange
                    || c.carried_item.is_none()
                    || c.carried_target.is_some()
                    || c.peer_requires.is_some()
                    || c.creature_target.is_some()
                    || c.self_target.is_some()
                    || c.corpse_target.is_some()
                    || c.storage.iter().all(|storage| storage.preserve)
            })
            || c.corpse_target
                .as_ref()
                .is_some_and(|target| !target.valid(c))
            || (c.fresh_corpse && c.creature_target.is_none())
            || (c.direct_corpse_use()
                && (c.world_claim.is_some()
                    || c.corpse_target.is_some()
                    || c.counter.is_some()
                    || c.per_occurrence_mint
                    || c.repeatable
                    || c.fee.is_some()
                    || !c.take.is_empty()
                    || c.give.is_none()
                    || !c.keywords.is_empty()
                    || c.topic != 0
                    || c.next_topic != 0
                    || c.storage
                        .iter()
                        .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set))))
            || (c.capture_creature && (c.fresh_corpse || c.creature_target.is_none()))
            || c.creature_target.as_ref().is_some_and(|key| {
                (c.carried_item.is_none() && !c.direct_corpse_use())
                    || c.peer_requires.is_some()
                    || c.give.as_ref().is_some_and(|give| {
                        give.count != 1 || !give.contents.is_empty() || !give.additional.is_empty()
                    })
                    || !(slug(key, "oteryn:creature.", b"_", 160) || c.npc_tool_target().is_some())
            })
            || c.peer_requires.as_ref().is_some_and(|requirement| {
                c.carried_item.is_none()
                    || c.storage.iter().all(|state| state.preserve)
                    || !slug(&requirement.track, "oteryn:", b"._/:-", 128)
                    || requirement.minimum > requirement.maximum
            })
            || c.world_contribution.as_ref().is_some_and(|key| {
                !slug(key, "", b"_", 64)
                    || !c.repeatable
                    || c.take.len() != 1
                    || c.carried_item.is_some()
                    || c.world_claim.is_some()
                    || c.give.is_some()
                    || c.fee.is_some()
                    || c.experience.is_some()
            })
            || c.required_claims.len() > 8
            || c.required_claims.iter().collect::<BTreeSet<_>>().len() != c.required_claims.len()
            || c.required_claims
                .iter()
                .any(|key| !slug(key, "oteryn:reward-claim.", b"._/:-", 128))
            || (c.repeatable
                && (!((c.fee.is_some() && c.give.is_some())
                    || (!c.take.is_empty()
                        && (c.give.is_some()
                            || c.experience.is_some()
                            || c.world_contribution.is_some()
                            || super::world_contributions::ship_coal(c).is_some())))
                    || c.outfit.is_some()
                    || !c.outfits.is_empty()
                    || c.achievement.is_some()
                    || c.completes
                    || !(c.state_ops.is_empty()
                        || (!c.take.is_empty()
                            && c.experience.is_some()
                            && matches!(c.state_ops.as_slice(), [StateOperation {
                                from: StateCondition::ElapsedAtLeast { seconds },
                                effect: StateMutation::SetNow, ..
                            }] if *seconds > 0)))
                    || !c.participants.is_empty()
                    || c.counter.is_some()
                    || !c.achievement_progress.is_empty()
                    || c.storage.iter().any(|s| !s.preserve)))
            || c.give.as_ref().is_some_and(|r| {
                r.key_number.is_some_and(|key| {
                    key == 0
                        || r.count != 1
                        || !r.contents.is_empty()
                        || !r.backpack_outputs.is_empty()
                })
            })
            || !slug(&c.quest, "oteryn:", b"._/:-", 128)
            || !keys.insert(&c.key)
            || match &c.world_claim {
                None if c.direct_corpse_use() => !c.npc.is_empty(),
                None => !slug(&c.npc, "oteryn:npc.", b"_", 128),
                Some(binding) => {
                    !c.npc.is_empty()
                        || !c.keywords.is_empty()
                        || c.topic != 0
                        || c.next_topic != 0
                        || c.carried_item.is_some()
                        || c.fee.is_some()
                        || c.storage.is_empty()
                        || !slug(&binding.key, "oteryn:reward-claim.", b"._/-", 128)
                        || binding.revision.is_empty()
                        || binding.revision.len() > 128
                        || !binding
                            .revision
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._/:-".contains(&b))
                        || binding.authority_sha256.len() != 64
                        || !binding
                            .authority_sha256
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }
            }
            || if c.carried_exchange {
                !c.valid_carried_use()
                    || !carried_bounds::valid(c)
                    || c.carried_target.is_some()
                    || c.peer_requires.is_some()
                    || c.creature_target.is_some()
                    || c.self_target.is_some()
                    || c.corpse_target.is_some()
            } else {
                !c.valid_carried_inputs()
            }
            || c.carried_item.is_some()
                && (c.fee.is_some() || !c.requires_actor_conditions.is_empty())
            || c.forbids_outfits.len() > 8
            || c.forbids_outfits.iter().collect::<BTreeSet<_>>().len() != c.forbids_outfits.len()
            || c.forbids_outfits
                .iter()
                .any(|key| !slug(key, "oteryn:outfit.", b"_", 128))
            || (c.storage.is_empty() && c.state_ops.is_empty() && !c.value_only_guarded())
            || c.magic_effects.len() > 8
            || c.magic_effects.iter().any(|cue| cue.effect_id().is_none())
            || c.storage.len() > super::QUESTSTATE0_RL_02
            || c.progress_requirements
                .as_ref()
                .is_some_and(|requirements| !requirements.valid())
            || c.requires_raid_reset.as_ref().is_some_and(|requirement| {
                !slug(&requirement.raid_key, "raid:", b"._/-", 128)
                    && !slug(&requirement.raid_key, "oteryn:raid.", b"._/-", 128)
            })
            || c.minimum_level == Some(0)
            || c.maximum_level
                .is_some_and(|max| c.minimum_level.is_none_or(|min| max < min))
            || tracks.len() != c.storage.len()
            || c.requires_actor_conditions.len() > 8
            || c.requires_actor_conditions
                .iter()
                .collect::<BTreeSet<_>>()
                .len()
                != c.requires_actor_conditions.len()
            || c.account_reservation.as_ref().is_some_and(|reservation| {
                !slug(reservation.key(), "oteryn:quest-reservation/", b"-", 128)
                    || match reservation {
                        AccountReservation::Start {
                            track,
                            pending_value,
                            ..
                        } => {
                            c.take.is_empty()
                                || c.forbids_addons.is_empty()
                                || c.cosmetic_targets().next().is_some()
                                || !c
                                    .storage
                                    .iter()
                                    .any(|step| &step.track == track && step.set == *pending_value)
                        }
                        AccountReservation::Finish { .. } => {
                            !c.cosmetic_targets().any(|outfit| outfit.addons > 0)
                        }
                    }
            })
            || c.forbids_addons.len() > 8
            || c.forbids_addons
                .iter()
                .map(|r| (&r.outfit, r.addons, r.sex))
                .collect::<BTreeSet<_>>()
                .len()
                != c.forbids_addons.len()
            || c.forbids_addons.iter().any(|r| {
                !slug(&r.outfit, "oteryn:outfit.", b"_", 128) || !(1..=3).contains(&r.addons)
            })
            || c.minimum_level == Some(0)
            || c.requires_completed_quests.len() > 8
            || c.requires_completed_quests
                .iter()
                .collect::<BTreeSet<_>>()
                .len()
                != c.requires_completed_quests.len()
            || c.requires_completed_quests
                .iter()
                .any(|key| key == &c.quest || !slug(key, "oteryn:quest.", b"._", 128))
            || (c.achievement_requires_full_outfit
                && (c.achievement.is_none()
                    || !c.addon_only
                    || c.outfit.as_ref().is_none_or(|reward| {
                        !matches!(reward.addons, 1 | 2)
                            || reward.sex.is_some()
                            || !c.forbids_addons.contains(reward)
                    })
                    || !c.outfits.is_empty()))
            || c.requires_addons.len() > 8
            || c.requires_addons
                .iter()
                .map(|r| (&r.outfit, r.addons, r.sex))
                .collect::<BTreeSet<_>>()
                .len()
                != c.requires_addons.len()
            || c.requires_addons.iter().any(|r| {
                !slug(&r.outfit, "oteryn:outfit.", b"_", 128) || !(1..=3).contains(&r.addons)
            })
            || c.requires_outfits.len() > 8
            || c.requires_outfits.iter().collect::<BTreeSet<_>>().len() != c.requires_outfits.len()
            || c.requires_outfits
                .iter()
                .any(|key| !slug(key, "oteryn:outfit.", b"_", 128))
            || c.requires.len() > 8
            || requires.len() != c.requires.len()
            || !requires.is_disjoint(&tracks)
            || c.requires
                .iter()
                .any(|r| !slug(&r.track, "oteryn:", b"._/:-", 128) || r.minimum > r.maximum)
            || c.storage
                .iter()
                .any(|s| !slug(&s.track, "oteryn:", b"._/:-", 128) || s.minimum > s.maximum)
            || c.counter.as_ref().is_some_and(|counter| {
                !slug(&counter.track, "oteryn:quest-progress/", b"._/:-", 256)
                    || !(1..=1_000_000_000_000).contains(&counter.maximum)
                    || c.completes
                    || tracks.contains(&counter.track)
                    || op_keys.contains(&counter.track)
                    || participant_keys.contains(&counter.track)
                    || requires.contains(&counter.track)
            })
            || (!c.repeatable
                && c.counter.is_none()
                && !c.value_only_guarded()
                && !sinatuki::advances_contribution(c)
                && !c.is_save_restart_only()
                // A lost, paid dice round must settle even at a zero streak.
                && !(c.dice_outcome == Some(DiceOutcome::Loss) && c.fee.is_some())
                // A foreign participant can close eligibility in the same transaction.
                && c.storage
                    .iter()
                    .chain(c.participants.iter().flat_map(|p| &p.storage))
                    .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set))
                && !c.is_guarded_topic_change()
                && !civic_ballot_is_valid(c))
            || c.required_receipts.len() > 8
            || c.required_receipts.iter().collect::<BTreeSet<_>>().len()
                != c.required_receipts.len()
            || c.required_receipts.iter().any(|requirement| {
                !super::valid_quest_key(&requirement.transition)
                    || !super::valid_quest_key(&requirement.track)
                    || requirement.transition == c.key
            })
            || c.present.len() > 8
            || evidence.len() != c.present.len()
            || c.present
                .iter()
                .any(|s| !slug(&s.item, "oteryn:item.", b"._/:-", 256) || s.count == 0)
            || c.dice_outcome.is_some_and(|outcome| {
                c.world_claim.is_some()
                    || c.carried_item.is_some()
                    || c.storage.is_empty()
                    || c.repeatable
                    || match outcome {
                        DiceOutcome::Win => c.fee.is_some(),
                        DiceOutcome::Loss => c.fee.is_none(),
                    }
            })
            || c.fee.as_ref().is_some_and(|fee| {
                fee.gold == 0
                    || fee.gold > 1_000_000_000_000
                    || c.take.iter().any(|item| {
                        matches!(
                            item.item.as_str(),
                            "oteryn:item.tibia.i3031"
                                | "oteryn:item.tibia.i3035"
                                | "oteryn:item.tibia.i3043"
                        )
                    })
            })
            || c.present.iter().any(|item| item.fluid_subtype.is_some())
            || c.take.len() > 16
            || inputs.len() != c.take.len()
            || c.take.iter().any(|s| {
                !slug(&s.item, "oteryn:item.", b"._/:-", 256)
                    || s.count == 0
                    // A typed NPC hand-in is exactly its donor removeItem call and never
                    // claims a world item or a carried vessel.
                    || s.fluid_subtype.is_some_and(|subtype| {
                        c.world_claim.is_some()
                            || c.carried_item.is_some()
                            || !FLUID_HAND_INS.iter().any(|&(key, item, count, fluid)| {
                                key == c.key && item == s.item && count == s.count && fluid == subtype
                            })
                    })
            })
            || c.give
                .as_ref()
                .is_some_and(|reward| !valid_item_reward(reward))
            || (!c.outfits.is_empty() && c.outfit.is_some())
            || c.outfits.len() > 4
            || (c.addon_only
                && (c.cosmetic_targets().next().is_none()
                    || c.cosmetic_targets().any(|reward| reward.addons == 0)))
            || c.cosmetic_targets()
                .map(|r| (&r.outfit, r.addons, r.sex))
                .collect::<BTreeSet<_>>()
                .len()
                != c.cosmetic_targets().count()
            || c.cosmetic_targets()
                .any(|r| !slug(&r.outfit, "oteryn:outfit.", b"_", 160) || r.addons > 3)
            || (c.keywords.is_empty()
                && c.world_claim.is_none()
                && c.carried_item.is_none()
                && !c.direct_corpse_use())
            || c.keywords.len() > 8
            || c.keywords.iter().collect::<BTreeSet<_>>().len() != c.keywords.len()
            || c.exclude_keywords.len() > 12
            || c.exclude_keywords
                .iter()
                .any(|word| c.keywords.contains(word))
            || c.exclude_keywords.iter().collect::<BTreeSet<_>>().len() != c.exclude_keywords.len()
            || c.keywords.iter().chain(&c.exclude_keywords).any(|s| {
                s.is_empty() || s.len() > 64 || !s.is_ascii() || s != &s.to_ascii_lowercase()
            })
            || c.experience
                .is_some_and(|amount| !(1..=100_000_000).contains(&amount))
            || (c.repeatable
                && ((c.take.is_empty() && c.fee.is_none())
                    || (c.give.is_none()
                        && c.experience.is_none()
                        && c.world_contribution.is_none()
                        && super::world_contributions::ship_coal(c).is_none())
                    || c.cosmetic_targets().next().is_some()
                    || c.achievement.is_some()
                    || !c.achievement_progress.is_empty()))
            || c.inventory.len() > 8
            || c.inventory
                .iter()
                .map(|rule| &rule.item)
                .collect::<BTreeSet<_>>()
                .len()
                != c.inventory.len()
            || c.inventory.iter().any(|rule| {
                !slug(&rule.item, "oteryn:item.", b"._/:-", 256) || rule.minimum > rule.maximum
            })
            || (c.failure_topic.is_some()
                && (c.failure_reply.is_empty() || c.carried_item.is_some()))
            || c.failure_reply.len() > 8
            || c.failure_reply.iter().any(|line| {
                line.is_empty() || line.len() > 512 || line.chars().any(char::is_control)
            })
            || (c.reply.is_empty() && c.weighted_exchange.is_none())
            || c.achievement_progress.len() > 8
            || c.achievement_progress
                .iter()
                .map(|p| &p.key)
                .collect::<BTreeSet<_>>()
                .len()
                != c.achievement_progress.len()
            || c.achievement_progress
                .iter()
                .any(|p| !slug(&p.key, "oteryn:achievement/", b"_", 160) || p.target == 0)
            || c.reply.len() > 8
            || c.reply
                .iter()
                .any(|s| s.is_empty() || s.len() > 512 || s.chars().any(char::is_control))
            || c.achievement
                .as_ref()
                .is_some_and(|key| !slug(key, "oteryn:achievement/", b"_/-", 128))
            || c.sources.len() > 8
            || c.sources.iter().any(|s| s.is_empty() || s.len() > 1024)
            || c.sources.is_empty()
        {
            return Err(format!("invalid reward callback {}", c.key));
        }
    }
    Ok(document)
}

// Ungated published callbacks retain their original Set encoding. For newly
// gated callbacks, reuse PC3's bound Set so changing admission/value terms also
// changes the owning unfinished quest pin; speech/citations are not reward terms.
/// Optional binding of newly gated admission/value terms; absent legacy gates keep old hashes.
pub fn gated_binding(callback: &RewardCallback) -> Result<Option<[u8; 32]>, String> {
    if callback.blessing_purchase.is_none()
        && callback.blessing_turn_in.is_none()
        && callback.minimum_level.is_none()
        && callback.progress_requirements.is_none()
        && callback.weekday.is_none()
        && callback.mint_decay.is_none()
        && !callback.fragile_on_drop
        && callback.inventory.is_empty()
        && callback.world_claim.is_none()
        && callback.peer_requires.is_none()
        && callback.creature_target.is_none()
        && callback.map_mark.is_none()
        && callback.mount.is_none()
        && callback.weighted_rewards.is_empty()
        && callback.weighted_exchange.is_none()
        && !(callback.repeatable && callback.is_paid_exchange() && !callback.storage.is_empty())
        && callback.carried_target.is_none()
        && !temporal_payment::guarded(callback)
        && super::world_contributions::ship_coal(callback).is_none()
        && callback.self_target.is_none()
        && callback.npc_area.is_none()
        && callback.survey.is_none()
        && !callback
            .key
            .starts_with("oteryn:quest-reward/worldchg-m31/")
    {
        return Ok(None);
    }
    use sha2::{Digest, Sha256};
    let mut terms = serde_json::to_value(callback).map_err(|e| e.to_string())?;
    let terms = terms.as_object_mut().ok_or("reward terms")?;
    terms.remove("reply");
    terms.remove("failure_reply");
    terms.remove("failure_topic");
    terms.remove("sources");
    let bytes = serde_json::to_vec(terms).map_err(|e| e.to_string())?;
    Ok(Some(Sha256::digest(bytes).into()))
}

/// Recipe receipts have their own selected-input proof, separate from one-input tools.
/// Legacy tool plans retain their exact serialized shape.
pub fn durable_plan(callback: &RewardCallback) -> Result<serde_json::Value, String> {
    let mut value = serde_json::to_value(callback).map_err(|e| e.to_string())?;
    if callback.carried_target.is_some() {
        let object = value.as_object_mut().ok_or("recipe plan")?;
        let source = object.remove("carried_item").ok_or("recipe source")?;
        object.insert("recipe_source".into(), source);
    }
    if let Some(counter) = callback
        .counter
        .as_ref()
        .filter(|_| callback.per_occurrence_mint)
    {
        // The occurrence receipt validates its changed tracks against the exact source plan.
        // Keep the counter claim identity and expose its implicit effect to that validator.
        let operations = value
            .as_object_mut()
            .ok_or("occurrence plan")?
            .entry("state_ops")
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .ok_or("occurrence state operations")?;
        operations.push(serde_json::json!({
            "track": counter.track,
            "from": {"kind": "between", "minimum": 0, "maximum": counter.maximum - 1},
            "effect": {"kind": "add", "value": 1}
        }));
    }
    Ok(value)
}

pub fn mount_grant_key(mount: &str) -> String {
    format!("{mount}/quest-grant")
}

pub fn participant_key(callback: &str, index: usize) -> String {
    format!("{callback}/participant/{index}")
}

fn value_plan(callback: &RewardCallback) -> Result<Vec<u8>, String> {
    let legacy = serde_json::to_vec(&(
        &callback.key,
        &callback.quest,
        &callback.required_receipts,
        &callback.npc,
        &callback.keywords,
        callback.topic,
        callback.next_topic,
        &callback.storage,
        &callback.take,
        &callback.present,
        &callback.give,
        &callback.outfit,
        &callback.achievement,
        callback.completes,
        callback.experience,
    ))
    .map_err(|e| e.to_string())?;
    let current =
        if callback.state_ops.is_empty() && callback.fee.is_none() && !callback.requires_premium {
            legacy
        } else {
            serde_json::to_vec(&(
                "oteryn:quest-reward-extended-v1",
                legacy,
                &callback.state_ops,
                &callback.fee,
                callback.requires_premium,
            ))
            .map_err(|error| error.to_string())?
        };
    let current = if callback.requires_completed_quests.is_empty() {
        current
    } else {
        serde_json::to_vec(&(
            "oteryn:quest-reward-completed-parents-v1",
            current,
            &callback.requires_completed_quests,
        ))
        .map_err(|error| error.to_string())?
    };
    let current = if let Some(requirement) = &callback.requires_raid_reset {
        serde_json::to_vec(&("oteryn:quest-reward-raid-reset-v1", current, requirement))
            .map_err(|error| error.to_string())?
    } else {
        current
    };
    let current = if callback.weighted_rewards.is_empty() {
        current
    } else {
        serde_json::to_vec(&(
            "oteryn:quest-reward-weighted-v1",
            current,
            &callback.weighted_rewards,
        ))
        .map_err(|error| error.to_string())?
    };
    let current = if callback.addon_only {
        serde_json::to_vec(&("oteryn:quest-reward-addon-only-v1", current))
            .map_err(|error| error.to_string())?
    } else {
        current
    };
    let current = if callback.achievement_requires_full_outfit {
        serde_json::to_vec(&("oteryn:quest-reward-full-outfit-v1", current))
            .map_err(|error| error.to_string())?
    } else {
        current
    };
    let current = if let Some(key) = &callback.world_contribution {
        serde_json::to_vec(&("oteryn:quest-reward-world-contribution-v1", current, key))
            .map_err(|error| error.to_string())?
    } else {
        current
    };
    let current = if let Some(requirements) = &callback.progress_requirements {
        serde_json::to_vec(&(
            "oteryn:quest-reward-live-progress-v1",
            current,
            requirements,
        ))
        .map_err(|error| error.to_string())?
    } else {
        current
    };
    if callback.per_occurrence_mint {
        serde_json::to_vec(&("oteryn:quest-reward-occurrence-mint-v1", current))
            .map_err(|error| error.to_string())
    } else {
        Ok(current)
    }
}

// Civic ballots are command receipts with equal and opposite bounded vote
// changes across the two existing quest owners. They carry no item rewards.
fn civic_ballot_is_valid(callback: &RewardCallback) -> bool {
    let Some(election) = oteryn_gameplay_world_change::owner::civic::rathleton() else {
        return false;
    };
    let Some(ballot) = election.ballot(&callback.key) else {
        return false;
    };
    let [credit] = callback.state_ops.as_slice() else {
        return false;
    };
    let [participant] = callback.participants.as_slice() else {
        return false;
    };
    let [debit] = participant.state_ops.as_slice() else {
        return false;
    };
    callback.quest == election.quest
        && callback.npc == election.npc
        && callback.requires_premium
        && ballot.amount > 0
        && callback.storage.is_empty()
        && participant.storage.is_empty()
        && credit.track == election.spent_track
        && credit.effect
            == (StateMutation::Add {
                value: ballot.amount,
            })
        && debit.track == election.rights
        && debit.from
            == (StateCondition::Between {
                minimum: ballot.amount,
                maximum: i64::from(i32::MAX),
            })
        && debit.effect
            == (StateMutation::Add {
                value: -ballot.amount,
            })
        && callback.take.is_empty()
        && callback.give.is_none()
        && callback.fee.is_none()
        && callback.cosmetic_targets().next().is_none()
        && callback.achievement.is_none()
        && callback.achievement_progress.is_empty()
        && callback.experience.is_none()
        && !callback.completes
}

pub(super) fn reward_rule_key(callback: &RewardCallback) -> Result<String, String> {
    let digest: String = Sha256::digest(value_plan(callback)?)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(format!("oteryn:quest-reward-rule/{digest}"))
}

/// Declare authored bounds before world and death adapters validate their stages.
/// Their complete rewards and provenance are still installed by `extend` afterward.
pub(crate) fn declare_tracks(
    catalogue: QuestStateCatalogue,
) -> Result<QuestStateCatalogue, String> {
    // The generated Sinatuki track is installed with the full callback registry.
    let declarations = load_document()?
        .tracks
        .iter()
        .filter(|track| track.key != sinatuki::CONTRIBUTION && !later_outfit_track(&track.key))
        .cloned()
        .collect();
    extend_callbacks(catalogue, Vec::new(), declarations)
}

// Active Outfit definition on main at 871c1dec7, after NPC and reward activation.
const MAIN_OUTFIT_DEFINITION: [u8; 32] = [
    0xf0, 0x3f, 0xaa, 0x35, 0xab, 0xd9, 0xaf, 0x89, 0xc2, 0x81, 0xd3, 0xb4, 0xf7, 0xdb, 0x2d, 0xd5,
    0x69, 0xae, 0x32, 0xea, 0xdd, 0x91, 0x87, 0x72, 0x7e, 0x78, 0x82, 0xe4, 0xc9, 0x0e, 0x3c, 0xcf,
];

// Active Outfit definition captured by quest_definition_hashes at 3e0991642.
const OUTFIT_BEFORE_SOURCE_ACTIONS: [u8; 32] = super::published_quest_pins::hash(
    b"ce65daca1c0a3c499c3f23fe60ae01aeb517e1aaea4689022c055971de786e6f",
);
pub(super) const OUTFIT_REWARDS_BEFORE_CITIZEN: [u8; 32] = super::published_quest_pins::hash(
    b"bd44ba2f572315de58bc53958ee1bf398a7039ae5badf3e796017965d051f6c8",
);
const OUTFIT_TRACKS_BEFORE_CITIZEN: [u8; 32] = super::published_quest_pins::hash(
    b"8ae9fff068d9af51c1be88777aad3ac82e5c6551314a5ac185b17ce766a6ef1f",
);
const OUTFIT_PKQ4_REWARDS_BEFORE_CITIZEN: [u8; 32] = super::published_quest_pins::hash(
    b"97baa2233c218843fe0f6064ba4c8d4d79e079ffe1e229a7ffc59afe23042d2f",
);
const OUTFIT_PKQ3_REWARDS_BEFORE_CITIZEN: [u8; 32] = super::published_quest_pins::hash(
    b"07a7bd955f9e7c83357f91bbfd039f306ca1b69debc80afab943ae4dd8c3efc2",
);
const OUTFIT_TRAIN_REWARDS_BEFORE_CITIZEN: [u8; 32] = super::published_quest_pins::hash(
    b"f1267841995a84edbc1ffc43fbbd9707214f32ec2a423e9e81dd6f0675908f9e",
);
const OUTFIT_SOURCE_ACTION_TRACKS: &[&str] = &[
    "oteryn:quest-progress/quest/u7_8/druid_outfits/wolf_tooth_chain",
    "oteryn:quest-progress/quest/u7_8/hunter_outfits/elane_crossbow",
    "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet01",
    "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet02",
    "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet03",
    "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_music_sheet04",
];
// Active Sam's Old Backpack definition captured by quest_definition_hashes at 3e0991642.
const SAMS_BACKPACK_BEFORE_KROOX_ALIAS: [u8; 32] = super::published_quest_pins::hash(
    b"e618fcebed1f65d871a0228c3f508c8fa74abae80f6c162585dda4dcff2e0364",
);

pub const MAKESHIFT_QUEST: &str = "oteryn:quest.makeshift_warrior_outfits_quest";
pub const MAKESHIFT_QUALIFICATION: &str =
    "oteryn:quest-progress/quest/makeshift_warrior/qualification";
pub const MAKESHIFT_BASE_USE: &str = "oteryn:quest-transition/makeshift-base-use";
pub const MAKESHIFT_FINAL_USE: &str = "oteryn:quest-transition/makeshift-final-use";

/// The base use admits qualification 0 on purpose: using the tradeable plan for a makeshift
/// armour (i27655) grants the outfit by itself, with no NPC step before it, so the first use
/// both starts the quest and sets the outfit stage.
pub fn makeshift_item_transition(key: &str) -> Option<QuestTransition> {
    let (maximum, stage, completes) = match key {
        MAKESHIFT_BASE_USE => (1, 2, false),
        MAKESHIFT_FINAL_USE => (2, 3, true),
        _ => return None,
    };
    Some(QuestTransition {
        key: key.into(),
        quest: MAKESHIFT_QUEST.into(),
        world_change: None,
        effects: vec![QuestEffect {
            track: MAKESHIFT_QUALIFICATION.into(),
            from: QuestComparison::Between(0, maximum),
            effect: QuestEffectKind::Set(stage),
        }],
        completes,
        experience: None,
    })
}

// Active Makeshift definition captured from main e2750951e before native token ownership.
const MAKESHIFT_NPC_PREDECESSOR: [u8; 32] = super::published_quest_pins::hash(
    b"67836840fef082524a7d0518889d28a0e482940995475f4094004da869c5b15a",
);

// The published Rookgaard definition before Norma's mission-zero restart.
const ROOK_CITIZEN_BEFORE_NORMA_RESTART: [u8; 32] = [
    0xb7, 0xfb, 0x18, 0x3d, 0x7d, 0xfa, 0x0a, 0xd8, 0x8b, 0x80, 0x6e, 0xcc, 0xb3, 0xcf, 0xc7, 0xdb,
    0x3b, 0x94, 0x9b, 0x19, 0x08, 0x96, 0x3c, 0x93, 0x5a, 0x57, 0xfb, 0x99, 0x24, 0x4d, 0xef, 0x4a,
];

// Active definitions on main at 3e0991642318 before the source reward changes.
const SOURCE_REWARD_PREDECESSORS: [(&str, [u8; 32]); 2] = [
    (
        "oteryn:quest.nightmare_outfits_quest",
        [
            0x34, 0xb3, 0x42, 0x08, 0xae, 0xb0, 0x32, 0x1b, 0xb2, 0xa6, 0x0b, 0xb2, 0x0d, 0xe7,
            0x52, 0x1a, 0x34, 0x85, 0x15, 0x3d, 0x03, 0x38, 0xc1, 0xe8, 0xb7, 0x12, 0x69, 0xc2,
            0x2e, 0x83, 0x6d, 0x9d,
        ],
    ),
    (
        "oteryn:quest.oramond_quest",
        [
            0x8f, 0xfb, 0x41, 0x42, 0x09, 0xf6, 0x42, 0xf1, 0xfe, 0x04, 0x6e, 0x24, 0x47, 0x68,
            0x45, 0x7c, 0x3d, 0x68, 0x22, 0x5e, 0x28, 0x9e, 0xb2, 0x07, 0x20, 0xed, 0xb3, 0x8c,
            0x25, 0xc1, 0x9e, 0xd6,
        ],
    ),
];

// Active definitions on 3e099164 before adding full-outfit reward branches.
const BEFORE_FULL_OUTFIT_REWARDS: [(&str, [u8; 32]); 5] = [
    (
        "oteryn:quest.battle_mage_outfits_quest",
        [
            0x5a, 0xd0, 0xbf, 0xba, 0xd1, 0xd5, 0x80, 0x75, 0x0f, 0xf1, 0x70, 0xaf, 0x78, 0x86,
            0x93, 0x57, 0x1d, 0xdf, 0x9d, 0xcd, 0x7c, 0xd5, 0x44, 0xa4, 0xa0, 0x01, 0xc3, 0x15,
            0xe7, 0x4f, 0x38, 0xb9,
        ],
    ),
    (
        "oteryn:quest.elementalist_outfits_quest",
        [
            0x43, 0xd2, 0xf6, 0x18, 0x76, 0x5c, 0x66, 0xed, 0x20, 0x97, 0x93, 0x72, 0x60, 0x2b,
            0xa4, 0x43, 0x03, 0xe3, 0xf7, 0x67, 0x0a, 0x55, 0x0f, 0x05, 0x4a, 0x4e, 0x13, 0xa9,
            0x1d, 0xf7, 0x40, 0x4e,
        ],
    ),
    (
        "oteryn:quest.outfit_and_addon_quests",
        [
            0xce, 0x65, 0xda, 0xca, 0x1c, 0x0a, 0x3c, 0x49, 0x9c, 0x3f, 0x23, 0xfe, 0x60, 0xae,
            0x01, 0xae, 0xb5, 0x17, 0xe1, 0xaa, 0xea, 0x46, 0x89, 0x02, 0x2c, 0x05, 0x59, 0x71,
            0xde, 0x78, 0x6e, 0x6f,
        ],
    ),
    (
        "oteryn:quest.the_new_frontier_quest",
        [
            0xe9, 0x47, 0xf2, 0x48, 0x5c, 0xdf, 0x2c, 0x30, 0x94, 0xba, 0x30, 0x1e, 0x71, 0x36,
            0x9a, 0x20, 0x8d, 0x98, 0xb0, 0x17, 0xd0, 0x8a, 0xef, 0x8e, 0x72, 0x77, 0x05, 0xa9,
            0x92, 0xb6, 0xf0, 0xbe,
        ],
    ),
    (
        "oteryn:quest.wayfarer_outfits_quest",
        [
            0x68, 0xa6, 0x04, 0x5e, 0xa8, 0x8c, 0xf2, 0x41, 0xd8, 0xec, 0x6f, 0x88, 0x12, 0x45,
            0x13, 0x1a, 0x90, 0x76, 0xd8, 0xd4, 0x23, 0x72, 0x25, 0x44, 0x57, 0x3e, 0x9c, 0x3b,
            0x45, 0xda, 0xe4, 0x2c,
        ],
    ),
];

pub fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    // Item actions own the grants. Quest transitions record the apprenticeship.
    let mut catalogue = catalogue
        .with_quest(
            vec![QuestTrack {
                key: MAKESHIFT_QUALIFICATION.into(),
                quest: MAKESHIFT_QUEST.into(),
                initial: 0,
                min: 0,
                max: 3,
            }],
            [MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE]
                .into_iter()
                .filter_map(makeshift_item_transition)
                .collect(),
        )
        .map_err(|error| format!("{error:?}"))?;
    catalogue
        .predecessors
        .entry(MAKESHIFT_QUEST.into())
        .or_default()
        .push(super::NpcDefinitionPredecessor {
            hash: MAKESHIFT_NPC_PREDECESSOR,
            defaults: BTreeMap::from([(MAKESHIFT_QUALIFICATION.into(), 0)]),
        });
    let document = load_document()?;
    // Keep published quest snapshots readable after the dialogue and selector changes.
    for (quest, hash) in [
        (colours_peer::QUEST, colours_peer::OPENING_PIN),
        (
            "oteryn:quest.citizen_outfits_quest_on_rook",
            ROOK_CITIZEN_BEFORE_NORMA_RESTART,
        ),
        (
            "oteryn:quest.outfit_and_addon_quests",
            MAIN_OUTFIT_DEFINITION,
        ),
        (
            "oteryn:quest.outfit_and_addon_quests",
            OUTFIT_BEFORE_SOURCE_ACTIONS,
        ),
        (
            "oteryn:quest.outfit_and_addon_quests",
            OUTFIT_REWARDS_BEFORE_CITIZEN,
        ),
        (
            "oteryn:quest.outfit_and_addon_quests",
            OUTFIT_TRACKS_BEFORE_CITIZEN,
        ),
    ]
    .into_iter()
    .chain(BEFORE_FULL_OUTFIT_REWARDS)
    .chain(SOURCE_REWARD_PREDECESSORS)
    {
        let predecessors = catalogue.predecessors.entry(quest.into()).or_default();
        if !predecessors.iter().any(|entry| entry.hash == hash) {
            predecessors.push(super::NpcDefinitionPredecessor {
                hash,
                defaults: BTreeMap::new(),
            });
        }
    }
    extend_callbacks(
        catalogue,
        document.callbacks.clone(),
        document.tracks.clone(),
    )
}

#[cfg(test)]
fn extend_fixture_callbacks(
    catalogue: QuestStateCatalogue,
    callbacks: &[RewardCallback],
) -> Result<QuestStateCatalogue, String> {
    extend_document(
        catalogue,
        Document {
            schema: 1,
            item_disguises: Vec::new(),
            tracks: Vec::new(),
            callbacks: callbacks.to_vec(),
        },
    )
}

#[cfg(test)]
fn extend_document(
    catalogue: QuestStateCatalogue,
    document: Document,
) -> Result<QuestStateCatalogue, String> {
    extend_callbacks(catalogue, document.callbacks, document.tracks)
}
fn extend_callbacks(
    catalogue: QuestStateCatalogue,
    mut callbacks: Vec<RewardCallback>,
    declarations: Vec<TrackDeclaration>,
) -> Result<QuestStateCatalogue, String> {
    callbacks.retain(|callback| !phantom_army_source_only(&callback.key));
    let npc_legacy = catalogue.npc_legacy.clone();
    let published = published_markers::keys()?;
    let mut tracks: Vec<_> = catalogue.tracks.values().cloned().collect();
    let mut transitions: Vec<_> = catalogue.transitions.values().cloned().collect();
    let explicit: BTreeSet<_> = declarations.iter().map(|d| d.key.clone()).collect();
    for declaration in declarations {
        let declared = QuestTrack {
            key: declaration.key,
            quest: declaration.quest,
            initial: declaration.initial,
            min: declaration.min,
            max: declaration.max,
        };
        if let Some(existing) = tracks.iter().find(|t| t.key == declared.key) {
            if existing != &declared {
                return Err(format!(
                    "conflicting reward prerequisite declaration {}",
                    declared.key
                ));
            }
        } else {
            tracks.push(declared);
        }
    }
    let requires: Vec<_> = callbacks
        .iter()
        .flat_map(|c| c.requires.iter().chain(c.peer_requires.iter()))
        .collect();
    for callback in &callbacks {
        if let Some(counter) = &callback.counter {
            if !(1..=1_000_000_000_000).contains(&counter.maximum) {
                return Err(format!("invalid reward counter {}", counter.track));
            }
            if let Some(track) = tracks.iter().find(|t| t.key == counter.track) {
                if track.quest != callback.quest
                    || track.initial != 0
                    || track.min != 0
                    || track.max != counter.maximum
                {
                    return Err(format!("foreign reward counter {}", counter.track));
                }
            } else {
                tracks.push(QuestTrack {
                    key: counter.track.clone(),
                    quest: callback.quest.clone(),
                    initial: 0,
                    min: 0,
                    max: counter.maximum,
                });
            }
        }
        for operation in &callback.state_ops {
            let track = tracks
                .iter()
                .find(|track| track.key == operation.track)
                .ok_or_else(|| format!("undeclared reward operation {}", operation.track))?;
            if track.quest != callback.quest
                || !operation.valid()
                || ((matches!(operation.effect, StateMutation::SetNow)
                    || matches!(
                        operation.from,
                        StateCondition::ElapsedAtLeast { .. }
                            | StateCondition::ElapsedLessThan { .. }
                    ))
                    && (track.initial != 0 || track.min != 0 || track.max != i64::MAX))
            {
                return Err(format!(
                    "foreign or invalid reward operation {}",
                    operation.track
                ));
            }
        }
        for (index, participant) in callback.participants.iter().enumerate() {
            for state in &participant.storage {
                let Some(track) = tracks.iter().find(|t| t.key == state.track) else {
                    return Err(format!("unknown participant track {}", state.track));
                };
                if track.quest != participant.quest
                    || state.minimum < track.min
                    || state.maximum > track.max
                    || !(track.min..=track.max).contains(&state.set)
                {
                    return Err(format!(
                        "foreign or unbounded participant track {}",
                        state.track
                    ));
                }
            }
            if participant.state_ops.iter().any(|op| {
                tracks
                    .iter()
                    .find(|t| t.key == op.track)
                    .is_none_or(|t| t.quest != participant.quest)
            }) {
                return Err(format!("foreign participant operation {}", callback.key));
            }
            transitions.push(QuestTransition {
                world_change: None,
                key: participant_key(&callback.key, index),
                quest: participant.quest.clone(),
                effects: participant
                    .storage
                    .iter()
                    .map(|s| QuestEffect {
                        track: s.track.clone(),
                        from: QuestComparison::Between(s.minimum, s.maximum),
                        effect: if callback
                            .counter
                            .as_ref()
                            .is_some_and(|counter| counter.track == s.track)
                        {
                            QuestEffectKind::Add(1)
                        } else if s.preserve {
                            QuestEffectKind::Add(0)
                        } else {
                            QuestEffectKind::Set(s.set)
                        },
                    })
                    .chain(
                        participant
                            .state_ops
                            .iter()
                            .map(StateOperation::quest_effect),
                    )
                    .collect(),
                completes: false,
                experience: None,
            });
        }
        validate_receipt_predicates(&catalogue, callback)?;

        // Value participants are part of the pinned quest contract. Reply copy and
        // source citations remain journal metadata and do not invalidate progress.
        if (!callback.storage.is_empty() || !callback.state_ops.is_empty())
            && published_markers::needs_marker(callback, &published)
        {
            transitions.push(QuestTransition {
                world_change: None,
                key: reward_rule_key(callback)?,
                quest: callback.quest.clone(),
                effects: vec![QuestEffect {
                    track: callback
                        .storage
                        .first()
                        .map(|storage| storage.track.clone())
                        .or_else(|| {
                            callback
                                .state_ops
                                .first()
                                .map(|operation| operation.track.clone())
                        })
                        .ok_or("reward storage/operation")?,
                    from: QuestComparison::Any,
                    effect: QuestEffectKind::Computed,
                }],
                completes: false,
                experience: None,
            });
        }
        for s in &callback.storage {
            if let Some(track) = tracks.iter_mut().find(|t| t.key == s.track) {
                if track.quest != callback.quest {
                    return Err(format!("foreign reward track {}", s.track));
                }
                if explicit.contains(&s.track)
                    && (s.minimum < track.min
                        || s.maximum > track.max
                        || !(track.min..=track.max).contains(&s.set))
                {
                    return Err(format!(
                        "unbounded explicitly declared reward track {}",
                        s.track
                    ));
                }
                if !explicit.contains(&s.track) {
                    track.max = track.max.max(s.maximum).max(s.set);
                    track.min = track.min.min(s.minimum);
                }
            } else {
                tracks.push(QuestTrack {
                    key: s.track.clone(),
                    quest: callback.quest.clone(),
                    initial: -1,
                    min: s.minimum.min(-1).min(s.set),
                    max: s.maximum.max(s.set),
                });
            }
        }
        transitions.push(primary_transition(callback)?);
    }
    if let Some(required) = requires
        .iter()
        .find(|r| !tracks.iter().any(|t| t.key == r.track))
    {
        return Err(format!("undeclared reward prerequisite {}", required.track));
    }
    let mut updated = QuestStateCatalogue::new(catalogue.content_revision, tracks, transitions)
        .map_err(|e| format!("{e:?}"))?;
    updated.npc_legacy = npc_legacy;
    updated.predecessors = catalogue.predecessors;
    Ok(updated)
}

// The QB addon routes were first published after the retained Outfit definition.
fn is_qb_outfit_extension(callback: &RewardCallback) -> bool {
    callback
        .key
        .strip_prefix("oteryn:quest-reward/")
        .is_some_and(|key| {
            ["qb-barbarian-", "qb-citizen-", "qb-warrior-"]
                .iter()
                .any(|prefix| key.starts_with(prefix))
        })
}

fn later_outfit_reward(callback: &RewardCallback) -> bool {
    is_qb_outfit_extension(callback)
        || callback
            .key
            .starts_with("oteryn:quest-reward/hunter-hymn-verse-")
        || matches!(
            callback.key.as_str(),
            "oteryn:quest-reward/l8-hunter-elane-gloves"
                | "oteryn:quest-reward/l8-hunter-elane-gloves-sale"
                | "oteryn:quest-reward/l8-hunter-gloves-sale"
                | "oteryn:quest-reward/l8-hunter-elane-gloves-sale-free"
                | "oteryn:quest-reward/l8-hunter-gloves-sale-free"
                // Chondur's held commissions are outside the Citizen predecessor.
                | "oteryn:quest-reward/shaman-mask-accept"
                | "oteryn:quest-reward/shaman-mask-hand-in"
                | "oteryn:quest-reward/shaman-staff-accept"
                | "oteryn:quest-reward/shaman-staff-hand-in"
        )
        // The Dream Warden commission is outside the Citizen predecessor.
        || callback.key.starts_with("oteryn:quest-reward/q115-")
}

/// The Dream Warden commission tracks are installed with the full callback registry.
fn later_outfit_track(key: &str) -> bool {
    key.starts_with("oteryn:quest-progress/roshamuul/dream-warden/")
}

/// Before the commission, Eruaran's two Dream Warden hand-ins were not addon-only.
fn citizen_era_outfit_reward(mut callback: RewardCallback) -> RewardCallback {
    if callback
        .key
        .starts_with("oteryn:quest-reward/l8-dream-warden-")
    {
        callback.addon_only = false;
        callback.requires_outfits.clear();
        callback.failure_reply.clear();
    }
    callback
}

type DefinitionPin = (&'static str, [u8; 32], &'static [(&'static str, i64)]);
// Captured by quest_definition_hashes on main e2750951e, before the Guardian Ring and XP.
const NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION: [u8; 32] = super::published_quest_pins::hash(
    b"22c3bcf4eb4d7485e3e220484a4c2bae736dc40e76bf7e301493e972213b8ba0",
);

#[cfg(feature = "test-support")]
pub fn fixture_newhaven_gustavo_predecessor() -> [u8; 32] {
    NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION
}

fn published_reward_predecessors() -> &'static [DefinitionPin] {
    const PREVIOUS: &[DefinitionPin] = &[
        // Main at 3e0991642318, before these quest content extensions.
        (
            "oteryn:quest.life_ring_quest",
            [
                0x5b, 0x03, 0x44, 0xac, 0x44, 0x85, 0x04, 0x2b, 0x62, 0x9c, 0x57, 0xef, 0x07, 0xeb,
                0xf5, 0x81, 0xea, 0xee, 0x00, 0x12, 0xc2, 0x9c, 0xbc, 0xfb, 0x17, 0xda, 0x26, 0xc2,
                0x25, 0xd5, 0x31, 0x92,
            ],
            &[],
        ),
        (
            "oteryn:quest.liquid_black_quest",
            [
                0xe4, 0x26, 0xff, 0x3b, 0x44, 0x76, 0x13, 0xba, 0x25, 0x4d, 0xdb, 0x64, 0x3b, 0xd0,
                0x90, 0xce, 0x6d, 0x79, 0x5f, 0x4f, 0x78, 0x20, 0x4e, 0xbd, 0x4b, 0xe8, 0xac, 0xd6,
                0x9d, 0x59, 0xb7, 0x90,
            ],
            &[],
        ),
        (
            "oteryn:quest.machinery_of_war_quest",
            [
                0x4c, 0x71, 0x7c, 0x70, 0x18, 0x8e, 0x8b, 0x7f, 0xf5, 0x01, 0x9e, 0x32, 0x17, 0x49,
                0xd6, 0x48, 0x1f, 0x60, 0x8c, 0x90, 0x8f, 0x96, 0xf1, 0x8d, 0x14, 0xb6, 0x3b, 0x64,
                0xec, 0xf9, 0x76, 0xc0,
            ],
            &[],
        ),
        (
            "oteryn:quest.newhaven_quest",
            [
                0xc4, 0x5b, 0x8e, 0xdf, 0x60, 0x67, 0x53, 0x36, 0xed, 0x78, 0x0b, 0x44, 0xaa, 0x1b,
                0xe2, 0x27, 0x69, 0xf2, 0x43, 0xf6, 0x42, 0x95, 0xaa, 0xb0, 0xa8, 0x15, 0x08, 0x3a,
                0x70, 0xa7, 0x9e, 0x0c,
            ],
            &[],
        ),
        (
            "oteryn:quest.newhaven_quest",
            NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION,
            &[],
        ),
        (
            "oteryn:quest.tibia_tales",
            [
                0x8d, 0x75, 0x51, 0x7e, 0x41, 0x35, 0x9a, 0x25, 0xab, 0xea, 0x65, 0x3c, 0x8f, 0xd4,
                0x4f, 0xa5, 0xb4, 0xd2, 0x76, 0x8c, 0x14, 0x70, 0xd9, 0xac, 0xaa, 0x94, 0x42, 0xb7,
                0x3f, 0x54, 0x30, 0x65,
            ],
            &[],
        ),
        (
            "oteryn:quest.authored.top_of_the_city_quest",
            super::published_quest_pins::hash(
                b"99c3aa00ad9d7de8643ef8f8097439e138da52df576afe3b46672ca0256a3daf",
            ),
            &[(super::top_of_the_city::ASSASSINS, 0)],
        ),
        (
            "oteryn:quest.koshei_the_deathless_quest",
            super::published_quest_pins::hash(
                b"7f73c73a296ff0341476e2f970590fb0d2994bd2c86650beafda29309b605887",
            ),
            &[],
        ),
        (
            "oteryn:quest.sinatuki_quest",
            super::published_quest_pins::hash(
                b"d1fabeca86e223f3804fb5809074f7105296aef22d58c79fd8b3b1e87a121423",
            ),
            &[(sinatuki::CONTRIBUTION, 0)],
        ),
        (
            "oteryn:quest.twenty_miles_beneath_the_sea_quest",
            super::published_quest_pins::hash(
                b"5b12a2ef58a71accdc1b61967669d20138bef65e363fa65c337c89e93a262dee",
            ),
            &[],
        ),
        (
            "oteryn:quest.travora_ticket",
            super::published_quest_pins::hash(
                b"4b02c16e3715b73fe2b18feeace0e01f5762de7440795d819f613002a5f8eaec",
            ),
            &[],
        ),
        (
            "oteryn:quest.brotherhood_outfits_quest",
            super::published_quest_pins::BROTHERHOOD_BEFORE_DREAD_LORD,
            &[(
                "oteryn:quest-progress/quest/u7_9/brotherhood_outfits/door",
                0,
            )],
        ),
        (
            "oteryn:quest.sam_s_old_backpack_quest",
            SAMS_BACKPACK_BEFORE_KROOX_ALIAS,
            &[],
        ),
        // Main at 3e09916423, before the Marid source dialogue and purchase.
        (
            "oteryn:quest.factions",
            [
                0x2b, 0xcb, 0x10, 0x95, 0x3a, 0xe9, 0x88, 0x92, 0x73, 0x76, 0x28, 0x89, 0xd2, 0x24,
                0xe7, 0xf8, 0xf6, 0xd2, 0xd9, 0x1f, 0xcb, 0x10, 0x0c, 0x6a, 0x74, 0xa0, 0x33, 0x22,
                0x71, 0x34, 0xc2, 0x10,
            ],
            &[],
        ),
        (
            "oteryn:quest.the_djinn_war_marid_faction",
            [
                0x78, 0xef, 0x32, 0xdc, 0xb4, 0x25, 0xf4, 0x8e, 0x5d, 0x29, 0xa4, 0x57, 0x3d, 0x01,
                0xc5, 0xc1, 0xb5, 0xae, 0x7a, 0x1b, 0x82, 0xec, 0x04, 0xf2, 0x9c, 0x0b, 0x7c, 0xf7,
                0x35, 0x39, 0xdb, 0x3c,
            ],
            &[("oteryn:quest-progress/storage/30022", 0)],
        ),
        // Main at 492ca0e6ba, before Package C.
        (
            "oteryn:quest.treasure_hunt_quest",
            [
                0xf5, 0x96, 0x11, 0x56, 0xeb, 0xf0, 0x43, 0x9a, 0x52, 0x2a, 0x95, 0xe0, 0x77, 0x22,
                0x87, 0x88, 0x67, 0xa3, 0x26, 0x3e, 0x14, 0x0c, 0x11, 0x35, 0x81, 0xdb, 0x8f, 0xa7,
                0x31, 0x10, 0x9f, 0x22,
            ],
            &[
                ("oteryn:quest-progress/m09/treasure/ingots", -1),
                ("oteryn:quest-progress/m09/treasure/telescope", -1),
            ],
        ),
        // Main at 3e0991642318, before the donor content update.
        (
            "oteryn:quest.fire_fighter_outfits_quest",
            [
                0x61, 0x6b, 0x48, 0xd5, 0xb4, 0xc3, 0x99, 0x2f, 0x3a, 0x3d, 0xda, 0x42, 0x71, 0x5b,
                0xc2, 0x21, 0x98, 0x03, 0x74, 0x66, 0x41, 0x65, 0x0a, 0xcb, 0xbc, 0x88, 0x41, 0xa6,
                0x3e, 0x4b, 0xe2, 0x97,
            ],
            &[],
        ),
        (
            "oteryn:quest.giant_smithhammer_quest",
            [
                0x50, 0xbc, 0xf5, 0xc0, 0x2d, 0xbb, 0xbd, 0x3a, 0x4a, 0xc6, 0x32, 0x6d, 0xcd, 0x43,
                0xea, 0x56, 0x3f, 0xa9, 0x6f, 0xc8, 0xb1, 0xca, 0x5d, 0x92, 0x74, 0xd3, 0xaa, 0x98,
                0x9a, 0x04, 0xd2, 0x15,
            ],
            &[],
        ),
        (
            "oteryn:quest.glooth_engineer_outfits_quest",
            [
                0xc2, 0xc9, 0x4f, 0x5e, 0x18, 0xa4, 0xea, 0x58, 0x7c, 0x64, 0xc1, 0xaa, 0x09, 0x8f,
                0xfa, 0x45, 0x47, 0xcf, 0xe4, 0x62, 0x8e, 0x7b, 0xbe, 0x1f, 0xc4, 0x63, 0xb2, 0xc8,
                0xc0, 0xb2, 0x54, 0xe9,
            ],
            &[],
        ),
        (
            "oteryn:quest.goblin_merchant_quest",
            [
                0x6a, 0x7a, 0xbf, 0x58, 0x6d, 0x27, 0x9c, 0xd8, 0x07, 0xc0, 0xeb, 0xd0, 0x39, 0x67,
                0xca, 0xb2, 0x11, 0x6f, 0xc3, 0xbb, 0x03, 0x6e, 0x72, 0x07, 0x2a, 0x9a, 0xc1, 0xfc,
                0xcf, 0x81, 0x12, 0x9b,
            ],
            &[],
        ),
        (
            "oteryn:quest.golden_outfits_quest",
            [
                0x87, 0xb8, 0xf1, 0x83, 0x13, 0x02, 0xeb, 0xe9, 0x8f, 0xf5, 0xa9, 0x92, 0xae, 0x8a,
                0x55, 0x06, 0x53, 0x05, 0x4b, 0x15, 0xcf, 0x80, 0xa9, 0x39, 0x60, 0x46, 0x66, 0xbc,
                0x3b, 0x9d, 0x95, 0x4b,
            ],
            &[],
        ),
        // Staging 9b1743d95, before the Drefia ingredient and amphora callbacks.
        (
            "oteryn:quest.the_gravedigger_of_drefia_quest",
            [
                0x08, 0xc3, 0xc1, 0x3a, 0x50, 0x37, 0x23, 0x9a, 0x0a, 0x9d, 0x19, 0xa9, 0xb4, 0x1f,
                0x8b, 0x4a, 0xc6, 0x84, 0x6d, 0x45, 0x69, 0xfe, 0x74, 0x89, 0x7e, 0xdb, 0xd1, 0x0b,
                0xc3, 0x6a, 0x50, 0xd2,
            ],
            &[],
        ),
        (
            "oteryn:quest.hand_of_the_inquisition_outfits_quest",
            [
                0xee, 0x6c, 0x3e, 0x40, 0x6d, 0xa9, 0xbb, 0x80, 0x0d, 0x0f, 0x73, 0xcd, 0x6f, 0xe7,
                0x1d, 0xa5, 0xfd, 0x80, 0x64, 0xf3, 0xf0, 0xe6, 0x6c, 0x3c, 0x61, 0x33, 0xde, 0x1e,
                0x04, 0x5e, 0xd5, 0x29,
            ],
            &[],
        ),
        (
            "oteryn:quest.friends_and_traders",
            [
                0x0a, 0x66, 0x58, 0x93, 0xaa, 0x6b, 0x60, 0x28, 0x83, 0xc7, 0x1b, 0xfe, 0xe7, 0x86,
                0xa7, 0x1e, 0x86, 0xb2, 0xb9, 0xd3, 0xfd, 0xbf, 0xfe, 0xdf, 0x0c, 0xe6, 0x19, 0xf1,
                0x71, 0x56, 0xd2, 0x23,
            ],
            &[
                (
                    "oteryn:quest-progress/quest/u7_8/friends_and_traders/default_start",
                    0,
                ),
                (
                    "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake",
                    0,
                ),
                (
                    "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake_wait_time",
                    0,
                ),
                (
                    "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_mermaid_marina",
                    0,
                ),
                (
                    "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_sweaty_cyclops",
                    0,
                ),
                ("oteryn:quest-progress/questpc7/friends/program", -1),
                ("oteryn:quest-progress/questpc7/friends/steel-uses", 0),
                ("oteryn:quest-progress/questpc7/friends/yarn-uses", 0),
            ],
        ),
        // Keep the published pre-journey pin with its existing absent-track defaults.
        (
            "oteryn:quest.koshei_the_deathless_quest",
            [
                0x1a, 0x1c, 0x54, 0x3d, 0xbe, 0x51, 0x1c, 0x3a, 0x56, 0x54, 0xd1, 0x38, 0x59, 0x56,
                0x22, 0x4b, 0x73, 0x23, 0x24, 0x3a, 0xce, 0x53, 0xfa, 0x5e, 0xb1, 0x42, 0xe6, 0x76,
                0x36, 0x1f, 0xc4, 0x20,
            ],
            &[],
        ),
        (
            "oteryn:quest.koshei_the_deathless_quest",
            [
                0x51, 0xc4, 0x3b, 0x54, 0xb9, 0x68, 0x03, 0x6f, 0x6d, 0xef, 0x0b, 0xc1, 0xbb, 0xb5,
                0x72, 0x0f, 0x3f, 0xcb, 0x0f, 0x72, 0xd5, 0xab, 0x1a, 0x1c, 0x6d, 0x50, 0x13, 0xd5,
                0xec, 0x05, 0x8d, 0xa3,
            ],
            &[
                (
                    "oteryn:quest-progress/chosen-source/koshei_the_deathless_quest/s1",
                    0,
                ),
                (
                    "oteryn:quest-progress/chosen-source/koshei_the_deathless_quest/s1/visited/koshei_amulet_part1",
                    0,
                ),
                (
                    "oteryn:quest-progress/chosen-source/koshei_the_deathless_quest/s1/visited/koshei_amulet_part2",
                    0,
                ),
                (
                    "oteryn:quest-progress/chosen-source/koshei_the_deathless_quest/s1/visited/koshei_amulet_part3",
                    0,
                ),
                (
                    "oteryn:quest-progress/chosen-source/koshei_the_deathless_quest/s1/visited/koshei_amulet_part4",
                    0,
                ),
                ("oteryn:quest-progress/qnpcfx/koshei/amulet", 0),
                ("oteryn:quest-progress/qnpcfx/koshei/amulet_started_at", 0),
                (
                    "oteryn:quest-progress/quest/u8_1/koshei_the_deathless/koshei_the_deathless_legs/claimed",
                    0,
                ),
                (
                    "oteryn:quest-progress/quest/u8_1/koshei_the_deathless/koshei_the_deathless_platinum/claimed",
                    0,
                ),
            ],
        ),
        (
            "oteryn:quest.twenty_miles_beneath_the_sea_quest",
            [
                0x95, 0x57, 0x24, 0xdf, 0xc1, 0xc9, 0xb0, 0x39, 0x2d, 0x23, 0xea, 0xa2, 0x2a, 0x2b,
                0x77, 0x1f, 0x73, 0x9e, 0x36, 0x7e, 0x9b, 0x7a, 0x07, 0xf2, 0xa7, 0xd7, 0x5e, 0x52,
                0x4b, 0xfe, 0x3f, 0x3c,
            ],
            &[
                ("oteryn:quest-progress/qc/twenty_miles/access_birthing", -1),
                (
                    "oteryn:quest-progress/qc/twenty_miles/access_sunken_city",
                    -1,
                ),
                ("oteryn:quest-progress/qc/twenty_miles/access_west", -1),
                ("oteryn:quest-progress/qc/twenty_miles/pile1", -1),
                ("oteryn:quest-progress/qc/twenty_miles/pile2", -1),
                ("oteryn:quest-progress/qc/twenty_miles/pile3", -1),
                ("oteryn:quest-progress/qc/twenty_miles/pile4", -1),
                ("oteryn:quest-progress/qc/twenty_miles/pile5", -1),
                ("oteryn:quest-progress/qc/twenty_miles/skulls", 0),
                ("oteryn:quest-progress/qc/twenty_miles/slabs", 0),
                ("oteryn:quest-progress/qc/twenty_miles/stage", -1),
            ],
        ),
        (
            "oteryn:quest.friends_and_traders",
            [
                0xce, 0x00, 0xb5, 0xa5, 0xfe, 0x72, 0x64, 0x29, 0xda, 0x79, 0xfa, 0xb7, 0x00, 0x63,
                0x02, 0x9f, 0x88, 0xc7, 0x34, 0x25, 0xee, 0x3c, 0xff, 0xef, 0x00, 0x50, 0x6e, 0xfb,
                0xbc, 0x2c, 0xd5, 0x70,
            ],
            &[],
        ),
        (
            "oteryn:quest.twenty_miles_beneath_the_sea_quest",
            [
                0xe0, 0x2b, 0x51, 0xe2, 0x0a, 0x74, 0xc1, 0x8d, 0x4f, 0x7b, 0xb4, 0x70, 0x53, 0x31,
                0xd1, 0x54, 0x5f, 0x01, 0x80, 0xf0, 0x70, 0x9b, 0x66, 0x9b, 0xcd, 0xc4, 0x74, 0xe2,
                0x65, 0x60, 0xcb, 0x3c,
            ],
            &[],
        ),
    ];
    PREVIOUS
}

/// Preserve published definition hashes and absent-track values for changed quests.
pub(super) fn retain_qc_reward_predecessors(active: &mut QuestStateCatalogue) {
    for &(quest, hash, defaults) in published_reward_predecessors() {
        if active
            .definition_hash(quest)
            .is_some_and(|current| current != hash)
        {
            active.predecessors.entry(quest.into()).or_default().push(
                super::NpcDefinitionPredecessor {
                    hash,
                    defaults: defaults
                        .iter()
                        .map(|&(track, value)| (track.into(), value))
                        .collect(),
                },
            );
        }
    }
}

/// Recover the complete reward definition captured before Citizen NPC activation.
/// The current loader still installs NPC prerequisites before active rewards.
pub(super) fn retain_outfit_reward_predecessor(
    before_npc: QuestStateCatalogue,
    active: &mut QuestStateCatalogue,
) -> Result<(), String> {
    const QUEST: &str = "oteryn:quest.outfit_and_addon_quests";
    if before_npc.content_revision != active.content_revision {
        return Err("outfit reward predecessor content revision".into());
    }
    let before = (
        before_npc
            .definition_hash(QUEST)
            .ok_or("outfit reward predecessor missing definition")?,
        before_npc
            .tracks
            .values()
            .filter(|track| track.quest == QUEST)
            .map(|track| (track.key.clone(), track.initial))
            .collect::<BTreeMap<_, _>>(),
    );
    if active
        .definition_hash(QUEST)
        .is_none_or(|hash| hash == before.0)
    {
        return Err("outfit reward predecessor missing NPC successor".into());
    }
    // Foreign rewards can write Outfit tracks through exact participant effects.
    // Use the published callback sources and the same constructor as the active owner.
    let document = embedded_document(&[], &[])?;
    let callbacks = document
        .callbacks
        .into_iter()
        .filter(|callback| {
            !later_outfit_reward(callback) && !callback.key.ends_with("-full-outfit")
        })
        .map(citizen_era_outfit_reward)
        .filter(|callback| {
            callback.quest == QUEST
                || callback
                    .participants
                    .iter()
                    .any(|participant| participant.quest == QUEST)
        })
        .collect();
    let tracks = document
        .tracks
        .into_iter()
        .filter(|track| !later_outfit_track(&track.key))
        .collect();
    let complete = extend_callbacks(before_npc, callbacks, tracks)?;
    let complete = (
        complete
            .definition_hash(QUEST)
            .ok_or("outfit reward predecessor missing reward definition")?,
        complete
            .tracks
            .values()
            .filter(|track| track.quest == QUEST)
            .map(|track| (track.key.clone(), track.initial))
            .collect::<BTreeMap<_, _>>(),
    );
    if complete.0 == before.0
        || before
            .1
            .iter()
            .any(|(key, value)| complete.1.get(key) != Some(value))
    {
        return Err("outfit reward predecessor changed existing defaults".into());
    }
    let registered = active
        .npc_legacy
        .get(QUEST)
        .ok_or("outfit NPC predecessor missing")?;
    let retained = active
        .predecessors
        .get(QUEST)
        .and_then(|entries| entries.iter().find(|entry| entry.hash == before.0));
    if retained.is_some_and(|entry| entry.defaults != before.1) {
        return Err("outfit reward predecessor conflicting defaults".into());
    }
    if registered == &complete {
        return retained
            .map(|_| ())
            .ok_or_else(|| "outfit reward predecessor missing retained capture".into());
    }
    if registered != &before {
        return Err("outfit NPC predecessor differs from captured catalogue".into());
    }
    // Keep the exact declaration-only pin already accepted by the current loader,
    // including its own absent-track defaults. No stored rows or pins are changed.
    let needs_capture = retained.is_none();
    let predecessors = active.predecessors.entry(QUEST.into()).or_default();
    if complete.0 == OUTFIT_TRAIN_REWARDS_BEFORE_CITIZEN {
        // The earlier reward projections predate the six donor source actions.
        // The pkq3 completion branches use the same full set of absent values.
        let historical_defaults = |defaults: &BTreeMap<String, i64>| {
            defaults
                .iter()
                .filter(|(key, _)| !OUTFIT_SOURCE_ACTION_TRACKS.contains(&key.as_str()))
                .map(|(key, &value)| (key.clone(), value))
                .collect()
        };
        let tracks = historical_defaults(&before.1);
        let rewards: BTreeMap<_, _> = historical_defaults(&complete.1);
        predecessors.extend([
            super::NpcDefinitionPredecessor {
                hash: OUTFIT_TRACKS_BEFORE_CITIZEN,
                defaults: tracks,
            },
            super::NpcDefinitionPredecessor {
                hash: OUTFIT_REWARDS_BEFORE_CITIZEN,
                defaults: rewards.clone(),
            },
            super::NpcDefinitionPredecessor {
                hash: OUTFIT_PKQ4_REWARDS_BEFORE_CITIZEN,
                defaults: rewards,
            },
            super::NpcDefinitionPredecessor {
                hash: OUTFIT_PKQ3_REWARDS_BEFORE_CITIZEN,
                defaults: complete.1.clone(),
            },
        ]);
    }
    if needs_capture {
        predecessors.push(super::NpcDefinitionPredecessor {
            hash: before.0,
            defaults: before.1,
        });
    }
    active.npc_legacy.insert(QUEST.into(), complete);
    Ok(())
}

/// Exact primary state operation shared by lowering and bound admission validation.
pub fn primary_transition(callback: &RewardCallback) -> Result<QuestTransition, String> {
    let binding = gated_binding(callback)?;
    // A guarded exchange may only read progress while still binding admission.
    let bound_effect = callback
        .storage
        .iter()
        .position(|state| !state.preserve)
        .or_else(|| (!callback.storage.is_empty()).then_some(0));
    let stamp_binding = binding.filter(|_| temporal_payment::guarded(callback));
    Ok(QuestTransition {
        world_change: callback
            .weighted_exchange
            .as_ref()
            .and_then(|exchange| exchange.world_change.clone()),
        key: callback.key.clone(),
        quest: callback.quest.clone(),
        effects: callback
            .storage
            .iter()
            .enumerate()
            .map(|(index, state)| QuestEffect {
                track: state.track.clone(),
                from: QuestComparison::Between(state.minimum, state.maximum),
                effect: if state.preserve {
                    match binding.filter(|_| Some(index) == bound_effect) {
                        Some(binding) => QuestEffectKind::AddWithBinding { delta: 0, binding },
                        None => QuestEffectKind::Add(0),
                    }
                } else {
                    match (
                        state.at_least,
                        binding.filter(|_| Some(index) == bound_effect),
                    ) {
                        (true, Some(binding)) => QuestEffectKind::RaiseToWithBinding {
                            value: state.set,
                            binding,
                        },
                        (false, Some(binding)) => QuestEffectKind::SetWithBinding {
                            value: state.set,
                            binding,
                        },
                        (true, None) => QuestEffectKind::RaiseTo(state.set),
                        (false, None) => QuestEffectKind::Set(state.set),
                    }
                },
            })
            .chain(
                callback
                    .state_ops
                    .iter()
                    .map(|operation| temporal_binding::stamp(operation, stamp_binding)),
            )
            .chain(callback.counter.iter().map(|counter| QuestEffect {
                track: counter.track.clone(),
                from: QuestComparison::Between(0, counter.maximum - 1),
                effect: QuestEffectKind::Add(1),
            }))
            .collect(),
        completes: callback.completes,
        experience: callback.experience,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn orc_king_greeting_catalogue_arms_only_the_first_visit() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::resolved_callbacks(loaded.catalogue())?;
        let first = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/orc-fortress/king-greeted")
            .ok_or("first Orc King greeting callback")?;
        assert_eq!(first.keywords, ["hi", "hello", "hail"]);
        assert_eq!(first.greeting_encounter.len(), 8);
        assert_eq!(first.storage.len(), 1);
        assert_eq!(
            (
                first.storage[0].minimum,
                first.storage[0].maximum,
                first.storage[0].set
            ),
            (0, 0, 1)
        );

        assert!(!first.storage[0].preserve);
        Ok(())
    }

    #[test]
    fn rookie_guard_confirmation_limits_only_new_questlines() -> Result<(), String> {
        let callbacks = super::embedded_callbacks()?;
        for (key, topic, maximum) in [
            ("rookie-start", 2, Some(5)),
            ("rookie-resume", 2, None),
            ("rookie-defence", 0, None),
        ] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{key}"))
                .ok_or_else(|| format!("missing {key}"))?;
            assert_eq!(callback.topic, topic);
            assert_eq!(callback.keywords, ["yes"]);
            assert_eq!(callback.maximum_level, maximum);
            assert_eq!(callback.minimum_level, maximum.map(|_| 1));
        }
        Ok(())
    }

    #[test]
    fn live_progress_requirements_validate_and_bind_reward_plan() -> Result<(), String> {
        let mut callback = super::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-reward/l12-dragon-slayer-base")
            .ok_or("Dragon Slayer reward")?;
        let legacy = super::value_plan(&callback)?;
        assert!(super::gated_binding(&callback)?.is_none());

        let mut requirements = super::ProgressRequirements {
            minimum_drome_points: Some(10_000),
            titles: vec![86],
            achievements: vec!["oteryn:achievement/reason_to_celebrate".into()],
        };
        callback.progress_requirements = Some(requirements.clone());
        super::validate_callbacks(std::slice::from_ref(&callback))?;
        assert_ne!(legacy, super::value_plan(&callback)?);
        let binding = super::gated_binding(&callback)?.ok_or("progress binding")?;

        requirements.minimum_drome_points = Some(9_999);
        callback.progress_requirements = Some(requirements.clone());
        assert_ne!(Some(binding), super::gated_binding(&callback)?);

        requirements.titles.push(86);
        callback.progress_requirements = Some(requirements);
        assert!(super::validate_callbacks(std::slice::from_ref(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn reviewed_quest_saves_resume_after_content_corrections() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|err| format!("{err:?}"))?;
        let catalogue = loaded.catalogue();
        for (quest, hash, counter) in [
            (
                "oteryn:quest.authored.top_of_the_city_quest",
                b"99c3aa00ad9d7de8643ef8f8097439e138da52df576afe3b46672ca0256a3daf",
                Some(super::super::top_of_the_city::ASSASSINS),
            ),
            (
                "oteryn:quest.sinatuki_quest",
                b"d1fabeca86e223f3804fb5809074f7105296aef22d58c79fd8b3b1e87a121423",
                Some(sinatuki::CONTRIBUTION),
            ),
            (
                "oteryn:quest.twenty_miles_beneath_the_sea_quest",
                b"5b12a2ef58a71accdc1b61967669d20138bef65e363fa65c337c89e93a262dee",
                None,
            ),
            (
                "oteryn:quest.koshei_the_deathless_quest",
                b"7f73c73a296ff0341476e2f970590fb0d2994bd2c86650beafda29309b605887",
                None,
            ),
            (
                "oteryn:quest.travora_ticket",
                b"4b02c16e3715b73fe2b18feeace0e01f5762de7440795d819f613002a5f8eaec",
                None,
            ),
        ] {
            let pin = super::super::published_quest_pins::hash(hash);
            let defaults = super::super::npc_rules::legacy_defaults(catalogue, quest, &pin)
                .ok_or_else(|| format!("missing predecessor for {quest}"))?;
            if let Some(counter) = counter {
                assert_eq!(defaults.get(counter), Some(&0), "{quest}");
            }
        }
        Ok(())
    }

    #[test]
    fn djinn_lamp_confirmations_match_yes_in_a_phrase() -> Result<(), String> {
        let callbacks = super::load()?;
        for faction in ["efreet", "marid"] {
            for (action, topic) in [("lamp-mission", 1), ("finish", 2)] {
                let key = format!("oteryn:quest-reward/l2-{faction}-{action}");
                let callback = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
                assert_eq!(callback.topic, topic);
                assert!(callback.matches_keyword("yes please"));
                assert!(!callback.matches_keyword("eyes"));
            }
        }
        Ok(())
    }

    #[test]
    fn fiend_programme_requires_the_forgemaster_reward_at_every_stage() -> Result<(), String> {
        let callbacks = super::load()?;
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let claimed = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .world_claim
                    .as_ref()
                    .is_some_and(|claim| claim.key == "oteryn:reward-claim.nrwicked-forgemaster")
            })
            .collect::<Vec<_>>();
        assert_eq!(claimed.len(), 11);
        for (stage, addons) in [
            ("commission", None),
            ("first-token", Some(0)),
            ("second-token", Some(1)),
            ("complete", Some(3)),
        ] {
            let callback = callbacks
                .iter()
                .find(|c| c.key == format!("oteryn:quest-reward/questpc7-fiend-{stage}"))
                .ok_or("Fiend programme stage")?;
            let requirements = callback.requirements.as_ref().ok_or("Fiend requirements")?;
            assert_eq!(
                requirements
                    .owned_cosmetics
                    .first()
                    .map(|outfit| outfit.addons),
                addons,
                "{stage}"
            );
            assert_eq!(
                requirements.owned_cosmetics.len(),
                usize::from(addons.is_some()),
                "{stage}"
            );
            assert!(requirements.premium);
            assert_eq!(requirements.min_level, 250);
            assert!(requirements.completed_quests.is_empty(), "{stage}");
            let [gate] = callback.requires.as_slice() else {
                return Err(format!("{stage} needs one Forgemaster claim predicate"));
            };
            assert!(!gate.holds(catalogue.catalogue(), &std::collections::BTreeMap::new()));
            for reward in &claimed {
                let [write] = reward.storage.as_slice() else {
                    return Err("expected one Forgemaster reward write".into());
                };
                assert_eq!(write.track, gate.track);
                let tracks = std::collections::BTreeMap::from([(write.track.clone(), write.set)]);
                assert!(gate.holds(catalogue.catalogue(), &tracks), "{stage}");
            }
        }
        Ok(())
    }

    #[test]
    fn extended_quests_accept_published_character_progress() -> Result<(), String> {
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = lowered.catalogue();
        for &(quest, hash, defaults) in published_reward_predecessors() {
            assert_ne!(catalogue.definition_hash(quest), Some(hash));
            let legacy = crate::quest::npc_rules::legacy_defaults(catalogue, quest, &hash)
                .ok_or_else(|| format!("missing published predecessor for {quest}"))?;
            assert_eq!(legacy.len(), defaults.len());
            for &(track, value) in defaults {
                assert_eq!(legacy.get(track), Some(&value));
            }
            assert!(crate::quest::npc_rules::legacy_defaults(catalogue, quest, &[0; 32]).is_none());
        }
        Ok(())
    }

    #[test]
    fn machinery_war_plans_mounts_the_board_and_baxters_report() -> Result<(), String> {
        let callbacks = load()?;
        let request = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/chosen/machinery-war-plans-request")
            .ok_or("Baxter's war plans offer")?;
        let report = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/chosen/machinery-war-plans-report")
            .ok_or("Baxter's war plans report")?;
        assert_eq!(request.npc, "oteryn:npc.baxter");
        assert_eq!(request.npc, report.npc);
        assert_eq!(report.keywords, ["war plans"]);
        assert_eq!(report.experience, Some(1000));
        assert!(
            report.take.is_empty(),
            "the source is a briefing, so there is no item to consume"
        );
        let phase = &report.storage[0];
        assert_eq!((phase.minimum, phase.maximum, phase.set), (2, 2, 3));
        let world = crate::quest::world_callbacks::load()?;
        for (side, x, appearance) in [("west", 32974, 8070), ("east", 32975, 8071)] {
            let key = format!("oteryn:quest-callback/authored-machinery-war-plans-{side}");
            let board = world
                .iter()
                .find(|c| c.key == key)
                .ok_or("exact war plans board")?;
            assert_eq!(board.trigger, crate::quest::world_callbacks::Trigger::Use);
            let selector = board.selector.native.as_ref().ok_or("board selector")?;
            assert_eq!(
                selector.position,
                crate::quest::world_callbacks::Position {
                    x,
                    y: 31773,
                    floor: -8
                }
            );
            assert_eq!((selector.appearance, selector.ordinal), (appearance, 2));
            assert_eq!(board.storage[0].track, phase.track);
            assert_eq!(
                (
                    board.storage[0].minimum,
                    board.storage[0].maximum,
                    board.storage[0].set
                ),
                (1, 1, 2)
            );
        }
        assert_eq!(request.minimum_level, Some(50));
        assert_eq!(
            request.storage.len(),
            1,
            "Baxter can issue all tasks before the first trip"
        );
        let briefing = &request.storage[0];
        assert_eq!(briefing.track, phase.track);
        assert_eq!(
            (briefing.minimum, briefing.maximum, briefing.set),
            (0, 0, 1)
        );
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            lowered
                .catalogue()
                .transition(&report.key)
                .ok_or("live report")?
                .experience,
            Some(1000)
        );
        Ok(())
    }

    #[test]
    fn gustavo_dialogue_and_muglex_deaths_share_the_published_owner() -> Result<(), String> {
        use super::super::{death_objectives, loader, npc_rules};
        use super::{BTreeMap, NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION};

        const QUEST: &str = "oteryn:quest.newhaven_quest";
        const NPC: &str = "oteryn:npc.gustavo_the_guard";
        const STAGE: &str = "oteryn:quest-progress/newhaven/protect-the-village";
        const KILLS: &str = "oteryn:quest-progress/newhaven/protect-the-village/kills";
        const ASSIGN: &str = "oteryn:quest-reward/newhaven-gustavo-assign";
        const REPORT: &str = "oteryn:quest-reward/newhaven-gustavo-turn-in";

        let lowered =
            loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let callbacks = super::offered_for(catalogue)?;
        let required = catalogue.track(KILLS).ok_or("Muglex counter")?.max;
        let start = callbacks.iter().find(|c| c.key == ASSIGN).ok_or(ASSIGN)?;
        for (progress, expected) in [
            (BTreeMap::new(), Some(ASSIGN)),
            (
                BTreeMap::from([(STAGE.into(), 1), (KILLS.into(), required - 1)]),
                None,
            ),
            (
                BTreeMap::from([(STAGE.into(), 1), (KILLS.into(), required)]),
                Some(REPORT),
            ),
            (
                BTreeMap::from([(STAGE.into(), 2), (KILLS.into(), required)]),
                None,
            ),
        ] {
            for keyword in &start.keywords {
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == NPC
                            && callback.topic == 0
                            && callback.keywords.contains(keyword)
                            && callback
                                .requires
                                .iter()
                                .all(|gate| gate.holds(catalogue, &progress))
                            && catalogue
                                .transition(&callback.key)
                                .is_some_and(|transition| {
                                    catalogue.evaluate(transition, &progress, 0).is_ok()
                                })
                    })
                    .map(|callback| callback.key.as_str())
                    .collect();
                assert_eq!(
                    eligible,
                    expected.into_iter().collect::<Vec<_>>(),
                    "{keyword}"
                );
            }
        }

        let report = callbacks.iter().find(|c| c.key == REPORT).ok_or(REPORT)?;
        let item = report.give.as_ref().ok_or("defence reward")?;
        assert_eq!(
            (item.item.as_str(), item.count),
            ("oteryn:item.tibia.i52732", 1)
        );
        assert_eq!(
            catalogue.transition(REPORT).ok_or(REPORT)?.experience,
            Some(800)
        );
        assert_ne!(
            catalogue.definition_hash(QUEST),
            Some(NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION)
        );
        assert!(
            npc_rules::legacy_defaults(
                catalogue,
                QUEST,
                &NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION
            )
            .is_some_and(BTreeMap::is_empty)
        );

        let objectives: Vec<_> = death_objectives::load()?
            .iter()
            .filter(|objective| objective.quest == QUEST)
            .collect();
        assert_eq!(objectives.len(), 8);
        for (index, objective) in objectives.iter().enumerate() {
            assert_eq!(
                (objective.stage.as_str(), objective.stage_value),
                (STAGE, 1)
            );
            assert_eq!(
                (objective.counter.as_str(), i64::from(objective.required)),
                (KILLS, required)
            );
            assert!(catalogue.transition(&objective.key).is_some());
            let (minimum, maximum) = objective.area().ok_or("defence objective area")?;
            for other in &objectives[index + 1..] {
                let (other_minimum, other_maximum) =
                    other.area().ok_or("defence objective area")?;
                if objective.creature == other.creature && minimum.floor == other_minimum.floor {
                    assert!(
                        maximum.x < other_minimum.x
                            || other_maximum.x < minimum.x
                            || maximum.y < other_minimum.y
                            || other_maximum.y < minimum.y,
                        "{} overlaps {}",
                        objective.key,
                        other.key
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn spike_tools_require_the_selected_outpost_or_survey_area() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let rows = load_for(loaded.catalogue())?;
        // q115 train 2 authored journeys also bind NPC areas; keep only the Spike sites.
        let parcels = rows
            .iter()
            .filter(|row| row.quest == "oteryn:quest.spike_task")
            .filter_map(|row| row.npc_area.as_ref())
            .collect::<Vec<_>>();
        assert_eq!(parcels.len(), 5);
        for area in &parcels {
            let p = area.minimum;
            assert_eq!(
                parcels
                    .iter()
                    .filter(|site| site.contains(p.x.into(), p.y.into(), -i16::from(p.floor)))
                    .count(),
                1
            );
        }
        for task in ["parcel", "temperature", "tracking"] {
            let key = format!("oteryn:quest-reward/l12-spike-{task}-accept");
            let callback = rows.iter().find(|c| c.key == key).ok_or("commission")?;
            let clock = callback.state_ops.first().ok_or("report clock")?;
            let tracks = std::collections::BTreeMap::from([(clock.track.clone(), 100_000)]);
            let catalogue = loaded.catalogue();
            let transition = catalogue.transition(&key).ok_or("acceptance")?;
            assert!(catalogue.evaluate(transition, &tracks, 172_000).is_err());
            assert!(catalogue.evaluate(transition, &tracks, 172_001).is_ok());
        }
        let readings = rows
            .iter()
            .filter(|row| row.survey.is_some())
            .collect::<Vec<_>>();
        // q115 train 2 adds the three Within the Tides celestial chart readings
        // (within_the_tides_journey.json chart-smaller-rose, chart-turtle and
        // chart-southern-crab); four before.
        assert_eq!(readings.len(), 7);
        let thermometer = readings
            .iter()
            .find(|row| row.carried_item.as_deref() == Some("oteryn:item.tibia.i19206"))
            .and_then(|row| row.survey.as_ref())
            .ok_or("thermometer survey")?;
        for player in [[0; 16], [1; 16]] {
            assert_eq!(thermometer.clue(&player, 0, 0, 32263, 32481, 13), None);
            assert!(thermometer.clue(&player, 0, 1, 32263, 32481, 13).is_some());
            assert_eq!(thermometer.clue(&player, 0, 1, 32163, 32558, 13), None);
        }
        let areas: Vec<SelfTarget> = serde_json::from_value(
            serde_json::to_value(thermometer).map_err(|e| e.to_string())?["areas"].clone(),
        )
        .map_err(|e| e.to_string())?;
        for pool_draw in [0, 1] {
            let mut hot = 0;
            for area in &areas {
                let point = area.minimum;
                let read = |id| {
                    thermometer.clue(
                        &id,
                        0,
                        pool_draw,
                        point.x.into(),
                        point.y.into(),
                        -i16::from(point.floor),
                    )
                };
                assert_eq!(read([0; 16]), read([1; 16]));
                hot += usize::from(read([0; 16]).is_none());
            }
            assert_eq!(hot, 1);
        }
        let ghost = readings
            .iter()
            .filter(|row| row.carried_item.as_deref() == Some("oteryn:item.tibia.i19205"))
            .collect::<Vec<_>>();
        assert_eq!(
            ghost
                .iter()
                .filter(|row| row.take.is_empty() && row.present.len() == 1)
                .count(),
            2
        );
        assert_eq!(ghost.iter().filter(|row| row.take.len() == 1).count(), 1);
        let detector = ghost
            .iter()
            .find(|row| row.key.ends_with("-survey-1"))
            .and_then(|row| row.survey.as_ref())
            .ok_or("first tracking survey")?;
        let player = [0; 16];
        let (x, y) = [(32197, 32527), (32327, 32572), (32217, 32661)]
            .into_iter()
            .find(|&(x, y)| detector.clue(&player, 0, 0, x, y, 8).is_none())
            .ok_or("selected tracking site")?;
        for (dx, dy, clue) in [
            (-5, 0, "The detector points to the east."),
            (5, 0, "The detector points to the west."),
            (0, -5, "The detector points to the south."),
            (0, 5, "The detector points to the north."),
        ] {
            assert_eq!(
                detector.clue(&player, 0, 0, x + dx, y + dy, 8).as_deref(),
                Some(clue)
            );
        }
        assert_eq!(detector.clue(&player, 0, 1, x, y, 8), None);
        assert!((1..=16).any(|n| detector.clue(&player, n * 72_001, 0, x, y, 8).is_some()));
        const PROGRESS: &str = "oteryn:quest-progress/spike/tracking/progress";
        const REPORTED_AT: &str = "oteryn:quest-progress/spike/tracking/reported_at";
        const REPORT_TIME: i64 = 72_001;
        const RENEWAL_TIME: i64 = REPORT_TIME + 72_001;
        let catalogue = loaded.catalogue();
        let mut tracks = BTreeMap::from([(PROGRESS.to_owned(), 4)]);
        let apply = |key: &str, tracks: &mut BTreeMap<String, i64>, now| -> Result<(), String> {
            let transition = catalogue.transition(key).ok_or(key)?;
            for change in catalogue
                .evaluate(transition, tracks, now)
                .map_err(|e| format!("{key}: {e:?}"))?
            {
                tracks.insert(change.track, change.after);
            }
            Ok(())
        };
        apply(
            "oteryn:quest-reward/l12-spike-tracking-report",
            &mut tracks,
            REPORT_TIME,
        )?;
        // Targets are derived from the report clock and only active at their survey stage.
        assert_eq!(tracks.get(PROGRESS), Some(&0));
        assert_eq!(tracks.get(REPORTED_AT), Some(&REPORT_TIME));
        for row in &ghost {
            let transition = catalogue.transition(&row.key).ok_or("survey transition")?;
            assert_eq!(
                catalogue.evaluate(transition, &tracks, REPORT_TIME),
                Err(super::super::QuestRefusal::StageMismatch)
            );
        }
        apply(
            "oteryn:quest-reward/l12-spike-tracking-accept",
            &mut tracks,
            RENEWAL_TIME,
        )?;
        let player = [7; 16];
        for (phase, sites) in [
            (
                1,
                &[(32197, 32527, 8), (32327, 32572, 8), (32217, 32661, 8)][..],
            ),
            (2, &[(32277, 32586, 9), (32171, 32669, 9)][..]),
            (3, &[(32280, 32582, 10), (32305, 32527, 10)][..]),
        ] {
            let key = format!("oteryn:quest-reward/l12-spike-tracking-survey-{phase}");
            let detector = ghost
                .iter()
                .find(|row| row.key == key)
                .and_then(|row| row.survey.as_ref())
                .ok_or("detector")?;
            let reported_at = *tracks.get(REPORTED_AT).ok_or("report clock")?;
            let renewed = detector
                .presence(&player, reported_at)
                .ok_or("renewed presence")?;
            assert!(sites.contains(&renewed), "{key}: {renewed:?}");
            assert_eq!(
                detector.clue(&player, reported_at, 0, renewed.0, renewed.1, renewed.2),
                None
            );
            apply(&key, &mut tracks, RENEWAL_TIME)?;
            let (x, y, z) = detector.presence(&player, 0).ok_or("presence")?;
            assert!(detector.clue(&player, 0, 0, x + 4, y + 4, z).is_none());
            for (distance, expected) in [
                (10, "to the east"),
                (100, "far to the east"),
                (275, "very far to the east"),
            ] {
                assert_eq!(
                    detector.clue(&player, 0, 0, x - distance, y, z),
                    Some(format!("The detector points {expected}."))
                );
            }
        }
        Ok(())
    }

    #[test]
    fn makeshift_outfit_has_no_npc_custody_or_achievement_shortcut() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = load_for(catalogue)?;
        assert!(callbacks.iter().all(|callback| {
            (callback.quest != MAKESHIFT_QUEST
                || (callback.key == "oteryn:quest-reward/l11-makeshift-reconcile"
                    && callback.take.is_empty()
                    && callback.outfit.is_none()
                    && callback.achievement.is_none()
                    && callback.requires_addons
                        == vec![OutfitReward {
                            outfit: "oteryn:outfit.makeshift_warrior".into(),
                            addons: 3,
                            sex: None,
                        }]))
                && !matches!(
                    callback.carried_item.as_deref(),
                    Some(
                        "oteryn:item.tibia.i27655"
                            | "oteryn:item.tibia.i27656"
                            | "oteryn:item.tibia.i27657"
                    )
                )
        }));
        assert!(callbacks.iter().any(|callback| {
            callback.key == "oteryn:quest-reward/l11-makeshift-reconcile" && callback.completes
        }));
        for key in [MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE] {
            assert_eq!(
                catalogue.transition(key),
                makeshift_item_transition(key).as_ref()
            );
        }
        let qualification = catalogue
            .track(MAKESHIFT_QUALIFICATION)
            .ok_or("historical Makeshift qualification")?;
        assert_eq!(qualification.quest, MAKESHIFT_QUEST);
        assert_eq!(
            (qualification.initial, qualification.min, qualification.max),
            (0, 0, 3)
        );
        assert_eq!(
            super::super::npc_rules::legacy_defaults(
                catalogue,
                MAKESHIFT_QUEST,
                &MAKESHIFT_NPC_PREDECESSOR,
            ),
            Some(&BTreeMap::from([(MAKESHIFT_QUALIFICATION.into(), 0)])),
        );
        assert!(
            super::super::npc_rules::legacy_defaults(catalogue, MAKESHIFT_QUEST, &[0; 32])
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn warmaster_crest_callbacks_refuse_an_owned_target_addon() -> Result<(), String> {
        let rows = super::load()?;
        for (name, addon) in [("crest", 1), ("tribal", 2)] {
            for suffix in ["", "-complete"] {
                let key = format!("oteryn:quest-reward/l1-warmaster-{name}{suffix}");
                let callback = rows.iter().find(|row| row.key == key).ok_or(&key)?;
                assert_eq!(
                    callback.forbids_addons.as_slice(),
                    &[super::OutfitReward {
                        outfit: "oteryn:outfit.warmaster".into(),
                        addons: addon,
                        sex: None,
                    }],
                    "{key}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn elane_glove_sale_has_repeatable_native_payment() -> Result<(), String> {
        let rows = super::load()?;
        let sale = rows
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale")
            .ok_or("missing Elane glove sale")?;
        assert!(sale.repeatable && sale.is_paid_exchange());
        assert!(sale.cosmetic_targets().next().is_none());
        assert_eq!(sale.take.len(), 1);
        assert_eq!(
            (sale.take[0].item.as_str(), sale.take[0].count),
            ("oteryn:item.tibia.i5875", 1)
        );
        let payment = sale.give.as_ref().ok_or("missing sale payment")?;
        assert_eq!(
            (payment.item.as_str(), payment.count),
            ("oteryn:item.tibia.i3035", 20)
        );
        Ok(())
    }

    #[test]
    fn reward_storage_supports_one_atomic_sixteen_track_plan() -> Result<(), String> {
        let mut callback = super::parse(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))?
        .into_iter()
        .next()
        .ok_or("callback")?;
        callback.storage = (0..16)
            .map(|i| super::Storage {
                track: format!("oteryn:quest-progress/atomic/{i}"),
                minimum: 0,
                maximum: 0,
                set: 1,
                set_if: None,
                add: None,
                preserve: false,
                at_least: false,
                increment: false,
                read_only: false,
            })
            .collect();
        let document = |callback: &super::RewardCallback| {
            serde_json::json!({"schema": 1, "callbacks": [callback]}).to_string()
        };
        assert!(super::parse(&document(&callback)).is_ok());
        callback.storage.push(super::Storage {
            track: "oteryn:quest-progress/atomic/16".into(),
            minimum: 0,
            maximum: 0,
            set: 1,
            set_if: None,
            add: None,
            preserve: false,
            at_least: false,
            increment: false,
            read_only: false,
        });
        assert!(super::parse(&document(&callback)).is_err());
        Ok(())
    }

    #[test]
    fn paid_repeatable_key_sales_require_price_preserved_guards_and_one_key() -> Result<(), String>
    {
        let source = include_str!("../../../../../content/quests/npc-callbacks/fibula.json");
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let index = value["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .position(|c| c["key"] == "oteryn:quest-reward/fibula-key-repeat")
            .ok_or("key sale")?;
        assert!(parse(&value.to_string()).is_ok());
        for edit in 0..7 {
            let mut invalid = value.clone();
            let c = &mut invalid["callbacks"][index];
            match edit {
                0 => c["fee"] = serde_json::Value::Null,
                1 => c["fee"]["gold"] = 0.into(),
                2 => c["give"]["key_number"] = 0.into(),
                3 => c["give"]["count"] = 2.into(),
                4 => {
                    c["give"]["contents"] =
                        serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1}])
                }
                5 => c["storage"][0]["preserve"] = false.into(),
                _ => c["achievement"] = "oteryn:achievement/backpack_tourist".into(),
            }
            assert!(
                parse(&invalid.to_string()).is_err(),
                "invalid paid sale {edit}"
            );
        }
        value["callbacks"][index]["repeatable"] = false.into();
        assert!(
            parse(&value.to_string()).is_err(),
            "ordinary rewards still need a once-only guard"
        );
        Ok(())
    }

    #[test]
    fn completed_parent_requirements_are_bounded_unique_and_read_only() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l13-rift-base")
            .ok_or("Rift base")?;
        assert_eq!(
            original.requires_completed_quests,
            ["oteryn:quest.ferumbras_ascension_quest"]
        );
        let original_plan = super::value_plan(&original)?;
        let mut changed = original.clone();
        changed.requires_completed_quests.clear();
        assert_ne!(original_plan, super::value_plan(&changed)?);
        changed.requires_completed_quests = vec!["oteryn:quest.another_parent".into()];
        assert_ne!(original_plan, super::value_plan(&changed)?);
        for parents in [
            vec![original.quest.clone()],
            vec!["oteryn:quest.INVALID".into()],
            vec!["oteryn:quest.parent".into(); 2],
            (0..9).map(|i| format!("oteryn:quest.parent_{i}")).collect(),
        ] {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            row["requires_completed_quests"] = serde_json::json!(parents);
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn level_and_positive_addon_guards_preserve_one_shot_bases() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l11-dream-warrior-base")
            .ok_or("level base")?;
        assert!(original.storage.is_empty());
        for edit in 0..5 {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => row["minimum_level"] = 0.into(),
                1 => row["forbids_outfits"] = serde_json::json!([]),
                2 => row["forbids_outfits"] = serde_json::json!(["oteryn:outfit.knight"]),
                3 => {
                    row["requires_addons"] =
                        serde_json::json!([{"outfit":"oteryn:outfit.knight","addons":0}])
                }
                _ => row["outfit"]["sex"] = "male".into(),
            }
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err(),
                "invalid level/base guard {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn carried_quest_tools_bind_exactly_one_input_and_negative_ownership() -> Result<(), String> {
        let original = super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l10-brotherhood-use-follower")
            .ok_or("carried source")?;
        for edit in 0..5 {
            let mut row = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => row["carried_item"] = "oteryn:item.tibia.i769".into(),
                1 => row["take"] = serde_json::json!([]),
                2 => row["take"][0]["count"] = 2.into(),
                3 => {
                    row["give"] =
                        serde_json::json!({"item":"oteryn:item.tibia.i768","count":1,"contents":[]})
                }
                _ => {
                    row["forbids_outfits"] = serde_json::json!([
                        "oteryn:outfit.brotherhood",
                        "oteryn:outfit.brotherhood"
                    ])
                }
            }
            assert!(
                super::parse(&serde_json::json!({"schema":1,"callbacks":[row]}).to_string())
                    .is_err(),
                "invalid carried tool {edit}"
            );
        }
        Ok(())
    }
    #[test]
    fn paid_value_only_sources_require_cost_mint_and_bounded_progress() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-reward/l9-afflicted-pouch")
            .ok_or("paid source")?;
        assert!(original.storage.is_empty());
        assert!(original.is_paid_exchange());
        for edit in 0..4 {
            let mut callback = serde_json::to_value(&original).map_err(|e| e.to_string())?;
            match edit {
                0 => callback["take"] = serde_json::json!([]),
                1 => callback["give"] = serde_json::Value::Null,
                2 => callback["achievement_progress"][0]["target"] = 0.into(),
                _ => {
                    let progress = callback["achievement_progress"][0].clone();
                    callback["achievement_progress"]
                        .as_array_mut()
                        .ok_or("progress")?
                        .push(progress);
                }
            }
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()).is_err(),
                "invalid paid source case {edit}"
            );
        }
        Ok(())
    }
    use super::*;
    #[test]
    fn participant_authoring_rejects_owner_confusion_duplicates_and_invalid_sex()
    -> Result<(), String> {
        let callbacks = load()?;
        let original = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/l5-oriental-female-first-start")
            .ok_or("Oriental participant source")?;
        for edit in 0..5 {
            let mut callback = serde_json::to_value(original).map_err(|e| e.to_string())?;
            match edit {
                0 => callback["participants"][0]["quest"] = callback["quest"].clone(),
                1 => {
                    callback["participants"][0]["storage"][0]["track"] =
                        callback["storage"][0]["track"].clone()
                }
                2 => callback["creation_sex"] = "selected_appearance".into(),
                3 => {
                    let p = callback["participants"][0].clone();
                    callback["participants"]
                        .as_array_mut()
                        .ok_or("array")?
                        .push(p);
                }
                _ => {
                    let maximum = callback["participants"][0]["storage"][0]["maximum"]
                        .as_i64()
                        .ok_or("maximum")?;
                    callback["participants"][0]["storage"][0]["minimum"] =
                        maximum.checked_add(1).ok_or("maximum overflow")?.into();
                }
            }
            let doc = serde_json::json!({"schema":1,"callbacks":[callback]});
            assert!(
                parse(&doc.to_string()).is_err(),
                "invalid participant case{edit}"
            );
        }
        // Optional fields preserve legacy source/receipt serialization.
        let legacy = callbacks
            .iter()
            .find(|c| c.participants.is_empty() && c.creation_sex.is_none())
            .ok_or("legacy")?;
        let encoded = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(encoded.get("participants").is_none());
        assert!(encoded.get("creation_sex").is_none());
        Ok(())
    }

    #[test]
    fn actor_and_unowned_addon_guards_fail_closed() -> Result<(), String> {
        let original: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        for guard in [
            serde_json::json!({"requires_actor_conditions":["fire","fire"]}),
            serde_json::json!({"requires_actor_conditions":["invented"]}),
            serde_json::json!({"forbids_addons":[{"outfit":"oteryn:outfit.knight","addons":0}]}),
            serde_json::json!({"forbids_addons":[{"outfit":"oteryn:outfit.knight","addons":1},{"outfit":"oteryn:outfit.knight","addons":1}]}),
        ] {
            let mut doc = original.clone();
            for (key, value) in guard.as_object().ok_or("guard")? {
                doc["callbacks"][0][key] = value.clone();
            }
            assert!(parse(&doc.to_string()).is_err());
        }
        let legacy = load()?
            .into_iter()
            .find(|c| c.requires_actor_conditions.is_empty() && c.forbids_addons.is_empty())
            .ok_or("legacy")?;
        let value = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(value.get("requires_actor_conditions").is_none());
        assert!(value.get("forbids_addons").is_none());
        Ok(())
    }

    #[test]
    fn native_eligibility_guards_are_bounded_and_preserve_legacy_plans() -> Result<(), String> {
        let original: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|e| e.to_string())?;
        for guard in [
            serde_json::json!({"requires_premium":"yes"}),
            serde_json::json!({"requires_outfits":["oteryn:outfit.beggar","oteryn:outfit.beggar"]}),
            serde_json::json!({"requires_outfits":["untrusted"]}),
        ] {
            let mut doc = original.clone();
            let edits = guard.as_object().ok_or("guards")?;
            for (key, value) in edits {
                doc["callbacks"][0][key] = value.clone();
            }
            assert!(
                parse(&doc.to_string()).is_err(),
                "invalid native eligibility guard"
            );
        }
        let legacy = load()?
            .into_iter()
            .find(|c| !c.requires_premium && c.requires_outfits.is_empty())
            .ok_or("legacy")?;
        let value = serde_json::to_value(legacy).map_err(|e| e.to_string())?;
        assert!(value.get("requires_premium").is_none());
        assert!(value.get("requires_outfits").is_none());
        Ok(())
    }

    #[test]
    fn state_operations_and_writable_declarations_fail_closed() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let original: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let index = original["callbacks"]
            .as_array()
            .ok_or("callbacks")?
            .iter()
            .position(|c| c.get("state_ops").is_some())
            .ok_or("operations")?;
        for case in 0..4 {
            let mut document = original.clone();
            let callback = &mut document["callbacks"][index];
            match case {
                0 => callback["state_ops"][0]["track"] = callback["storage"][0]["track"].clone(),
                1 => {
                    callback["state_ops"][0]["from"] =
                        serde_json::json!({"kind":"between","minimum":2,"maximum":1})
                }
                2 => callback["state_ops"][0]["effect"] = serde_json::json!({"kind":"execute_sql"}),
                _ => {
                    let declaration = document["tracks"]
                        .as_array_mut()
                        .ok_or("tracks")?
                        .iter_mut()
                        .find(|t| t["writable"] == true)
                        .ok_or("writable")?;
                    declaration["writable"] = false.into();
                }
            }
            assert!(
                parse(&document.to_string()).is_err(),
                "invalid operation/declaration case{case}"
            );
        }
        let legacy = load()?
            .into_iter()
            .find(|c| c.state_ops.is_empty() && c.participants.is_empty())
            .ok_or("legacy")?;
        assert!(
            serde_json::to_value(legacy)
                .map_err(|e| e.to_string())?
                .get("state_ops")
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn readonly_prerequisite_uses_declared_initial_and_fresh_stored_value() -> Result<(), String> {
        let catalogue = QuestStateCatalogue::new(
            "test",
            vec![QuestTrack {
                key: "oteryn:parent".into(),
                quest: "oteryn:quest.parent".into(),
                initial: 7,
                min: 0,
                max: 8,
            }],
            vec![],
        )
        .map_err(|e| format!("{e:?}"))?;
        let requirement = TrackRequirement {
            track: "oteryn:parent".into(),
            minimum: 7,
            maximum: 7,
        };
        let mut stored = BTreeMap::new();
        assert!(requirement.holds(&catalogue, &stored));
        stored.insert(requirement.track.clone(), 6);
        assert!(!requirement.holds(&catalogue, &stored));
        stored.insert(requirement.track.clone(), 7);
        assert!(requirement.holds(&catalogue, &stored));
        assert!(
            !TrackRequirement {
                track: "oteryn:missing".into(),
                ..requirement
            }
            .holds(&catalogue, &stored)
        );
        Ok(())
    }

    #[test]
    fn slice_two_outfit_hand_ins_load_the_donor_achievement_rewards() -> Result<(), String> {
        let callbacks = load()?;
        for (name, key, outfit, addon) in [
            ("qb-barbarian-ajax-axe", "brutal_politeness", "barbarian", 1),
            ("l6-beggar-staff", "life_on_the_streets", "beggar", 2),
            (
                "l5-norseman-second-reward",
                "out_in_the_snowstorm",
                "norseman",
                2,
            ),
            ("l1-yalaharian-sage", "yalahari_of_wisdom", "yalaharian", 1),
            (
                "l1-yalaharian-villain",
                "yalahari_of_power",
                "yalaharian",
                2,
            ),
        ] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{name}"))
                .ok_or(name)?;
            assert_eq!(
                callback.achievement.as_deref(),
                Some(format!("oteryn:achievement/{key}").as_str()),
                "{name}"
            );
            assert!(
                callback
                    .cosmetic_targets()
                    .any(|reward| reward.outfit == format!("oteryn:outfit.{outfit}")
                        && reward.addons == addon)
            );
        }
        for (name, addon) in [("qb-warrior-shoulder", 1), ("qb-warrior-sword", 2)] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == format!("oteryn:quest-reward/{name}"))
                .ok_or(name)?;
            assert!(
                callback.cosmetic_targets().any(
                    |reward| reward.outfit == "oteryn:outfit.warrior" && reward.addons == addon
                )
            );
        }
        Ok(())
    }

    #[test]
    fn battle_mage_loader_retains_the_published_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("battle-mage-upgrade")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.battle_mage_outfits_quest";
        for suffix in ["book", "epaulettes"] {
            let key = format!("oteryn:quest-reward/l2-battle-mage-{suffix}-complete");
            assert!(catalogue.transition(&key).is_some(), "{key}");
            assert!(
                catalogue
                    .transition(&key)
                    .is_some_and(|transition| transition.completes),
                "either second addon completes the quest"
            );
        }
        // The production catalogue at e2750951e, before the source hand-ins.
        let published = super::super::published_quest_pins::hash(
            b"292c00bd7c415835a998f3f249239c9b0b78d2f712bd8a347cb0759bfbdc81e8",
        );
        assert_ne!(catalogue.definition_hash(quest), Some(published));
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, quest, &published),
            Some(&BTreeMap::new())
        );
        let mut foreign = published;
        foreign[0] ^= 1;
        assert!(super::super::npc_rules::legacy_defaults(catalogue, quest, &foreign).is_none());
        Ok(())
    }

    #[test]
    fn slice_two_outfit_rewards_select_achievement_only_after_the_other_addon() -> Result<(), String>
    {
        let loaded = super::super::loader::load_embedded_quest_state("slice-two")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = offered_for(catalogue)?;
        for (quest, hash) in BEFORE_FULL_OUTFIT_REWARDS {
            assert_ne!(catalogue.definition_hash(quest), Some(hash));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, quest, &hash),
                Some(&BTreeMap::new())
            );
        }
        for (achievement, pairs) in [
            (
                "wild_warrior",
                [
                    ("qb-warrior-shoulder", "qb-warrior-sword"),
                    ("qb-warrior-sword", "qb-warrior-shoulder"),
                ],
            ),
            (
                "swift_death",
                [
                    ("l7-assassin-yarn", "l7-assassin-second"),
                    ("l7-assassin-second", "l7-assassin-yarn"),
                ],
            ),
            (
                "hunting_with_style",
                [
                    ("l8-hunter-hat", "l8-hunter-gloves"),
                    ("l8-hunter-gloves", "l8-hunter-hat"),
                ],
            ),
            (
                "in_shining_armor",
                [
                    ("knight-sword", "l7-knight-helmet-reward"),
                    ("l7-knight-helmet-reward", "knight-sword"),
                ],
            ),
            (
                "one_thousand_and_one",
                [
                    ("l5-oriental-female-comb", "l5-oriental-female-blue-cloth"),
                    ("l5-oriental-female-blue-cloth", "l5-oriental-female-comb"),
                ],
            ),
            (
                "one_thousand_and_one",
                [
                    ("l5-oriental-male-comb", "l5-oriental-male-blue-cloth"),
                    ("l5-oriental-male-blue-cloth", "l5-oriental-male-comb"),
                ],
            ),
            (
                "swashbuckler",
                [
                    ("pirate-sabre", "l4-pirate-hat"),
                    ("l4-pirate-hat", "pirate-sabre"),
                ],
            ),
            (
                "master_of_war",
                [
                    ("l1-warmaster-crest", "l1-warmaster-tribal"),
                    ("l1-warmaster-tribal", "l1-warmaster-crest"),
                ],
            ),
            (
                "peazzekeeper",
                [
                    ("l1-wayfarer-cape", "l1-wayfarer-hat"),
                    ("l1-wayfarer-hat", "l1-wayfarer-cape"),
                ],
            ),
            (
                "mystic_fabric_magic",
                [
                    ("l2-elementalist-cap", "l2-elementalist-staff"),
                    ("l2-elementalist-staff", "l2-elementalist-cap"),
                ],
            ),
        ] {
            for (name, other) in pairs {
                let callback = |name: &str| {
                    callbacks
                        .iter()
                        .find(|c| c.key == format!("oteryn:quest-reward/{name}"))
                };
                let first = callback(name).ok_or(name)?;
                let suffix =
                    if name.starts_with("l1-warmaster-") || name.starts_with("l1-wayfarer-") {
                        "complete"
                    } else {
                        "full-outfit"
                    };
                let second_key = format!("{name}-{suffix}");
                let second = callback(&second_key).ok_or(second_key.as_str())?;
                let other = callback(other).ok_or(other)?;
                let achievement = format!("oteryn:achievement/{achievement}");
                assert_eq!(
                    first.achievement.as_deref(),
                    (suffix == "complete").then_some(achievement.as_str())
                );
                assert_eq!(first.achievement_requires_full_outfit, suffix == "complete");
                assert_eq!(second.achievement.as_deref(), Some(achievement.as_str()));
                assert_eq!(
                    (
                        &first.npc,
                        &first.keywords,
                        first.topic,
                        &first.take,
                        &first.outfit,
                        &first.outfits
                    ),
                    (
                        &second.npc,
                        &second.keywords,
                        second.topic,
                        &second.take,
                        &second.outfit,
                        &second.outfits
                    )
                );
                let gate = second.requires.last().ok_or("missing completion gate")?;
                let other_completion = other
                    .storage
                    .iter()
                    .find(|step| !step.preserve && step.track == gate.track)
                    .ok_or("missing other addon transition")?;
                let first_only = first.requires.last().ok_or("missing first-addon gate")?;
                assert!(first_only.holds(catalogue, &BTreeMap::new()));
                assert!(!gate.holds(catalogue, &BTreeMap::new()));
                let completed = BTreeMap::from([(gate.track.clone(), other_completion.set)]);
                assert!(gate.holds(catalogue, &completed));
                assert!(!first_only.holds(catalogue, &completed));
            }
        }
        Ok(())
    }

    #[test]
    fn qengine_reward_callbacks_are_bounded_and_never_repeatable_value_grants() -> Result<(), String>
    {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let callbacks = load()?;
        assert!(callbacks.len() >= 6);
        for edit in 0..6 {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => {
                    value["callbacks"][0]["take"] =
                        serde_json::json!([{"item":"oteryn:item.tibia.i139","count":0}])
                }
                1 => {
                    value["callbacks"][0]["outfit"] =
                        serde_json::json!({"outfit":"oteryn:outfit.pirate","addons":4})
                }
                2 => value["callbacks"][0]["storage"] = serde_json::json!([]),
                3 => {
                    value["callbacks"][0]["storage"][0]["set"] =
                        value["callbacks"][0]["storage"][0]["minimum"].clone()
                }
                4 => value["callbacks"][0]["unknown"] = true.into(),
                _ => {
                    value["callbacks"][0]["take"] = serde_json::json!([{"item":"oteryn:item.tibia.i139","count":1},{"item":"oteryn:item.tibia.i139","count":1}])
                }
            }
            assert!(parse(&value.to_string()).is_err(), "case {edit}");
        }
        for (field, invalid) in [
            ("npc", "oteryn:npc."),
            ("npc", "oteryn:npc.morgan?"),
            ("quest", "oteryn:quest.BAD"),
            ("key", "oteryn:quest-reward/bad.key"),
        ] {
            let mut value: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            value["callbacks"][0][field] = invalid.into();
            assert!(parse(&value.to_string()).is_err(), "{field}={invalid}");
        }
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        value["callbacks"][0]["take"] =
            serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1000}]);
        assert!(
            parse(&value.to_string()).is_ok(),
            "inputs may span many stacks"
        );
        for present in [
            serde_json::json!([{"item":"oteryn:item.tibia.i9041","count":0}]),
            serde_json::json!([{"item":"oteryn:item.tibia.i9041","count":1},{"item":"oteryn:item.tibia.i9041","count":1}]),
        ] {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            invalid["callbacks"][0]["present"] = present;
            assert!(parse(&invalid.to_string()).is_err());
        }
        let track = value["callbacks"][0]["storage"][0]["track"].clone();
        for required in [
            serde_json::json!([{"track":track,"minimum":0,"maximum":1}]),
            serde_json::json!([{"track":"oteryn:parent","minimum":2,"maximum":1}]),
            serde_json::json!([{"track":"oteryn:parent","minimum":0,"maximum":1},{"track":"oteryn:parent","minimum":0,"maximum":1}]),
        ] {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            invalid["callbacks"][0]["requires"] = required;
            assert!(parse(&invalid.to_string()).is_err());
        }
        for edit in 0..3 {
            let mut invalid: serde_json::Value =
                serde_json::from_str(source).map_err(|e| e.to_string())?;
            match edit {
                0 => {
                    let duplicate = invalid["tracks"][0].clone();
                    invalid["tracks"]
                        .as_array_mut()
                        .ok_or("tracks")?
                        .push(duplicate);
                }
                1 => invalid["tracks"][0]["initial"] = serde_json::json!(i64::MAX),
                _ => invalid["tracks"][0]["key"] = serde_json::json!("oteryn:unused"),
            }
            assert!(
                parse(&invalid.to_string()).is_err(),
                "invalid declaration {edit}"
            );
        }
        super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    #[test]
    fn gated_terms_bind_level_and_value_but_not_display_text() -> Result<(), String> {
        let original = load()?
            .into_iter()
            .find(|c| c.minimum_level == Some(30))
            .ok_or("gated callback")?;
        let binding = gated_binding(&original)?.ok_or("binding")?;
        let mut changed = original.clone();
        changed.minimum_level = Some(31);
        assert_ne!(gated_binding(&changed)?, Some(binding));
        let mut changed = original.clone();
        changed.requires_premium = !changed.requires_premium;
        assert_ne!(gated_binding(&changed)?, Some(binding));
        let mut changed = original.clone();
        changed.reply = vec!["Different wording".into()];
        changed.sources = vec!["Different citation".into()];
        assert_eq!(gated_binding(&changed)?, Some(binding));
        let mut changed = original;
        changed.minimum_level = None;
        assert_eq!(gated_binding(&changed)?, None);
        let mut invalid = serde_json::to_value(changed).map_err(|e| e.to_string())?;
        invalid["minimum_level"] = 0.into();
        assert!(parse(&serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string()).is_err());
        Ok(())
    }

    /// Regenerate with tools/content-schema/quest-authoring/refresh_reward_hash_baselines.py.
    #[test]
    fn sinatuki_first_hand_in_debits_the_source_quantity_and_grants_crystals() -> Result<(), String>
    {
        let callbacks: Vec<_> = load()?.into_iter().filter(sinatuki::historical).collect();
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            for quantity in [99, 100, 101] {
                let carried = BTreeMap::from([(item.to_owned(), quantity)]);
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == "oteryn:npc.sinatuki"
                            && callback
                                .storage
                                .iter()
                                .all(|r| (r.minimum..=r.maximum).contains(&-1))
                            && callback.inventory.iter().all(|r| r.holds(&carried))
                    })
                    .collect();
                assert_eq!(eligible.len(), 1, "{item} × {quantity}");
                let callback = eligible[0];
                assert!(callback.completes);
                assert_eq!(callback.take[0].item, item);
                assert_eq!(u64::from(callback.take[0].count), quantity.min(100));
                let reward = callback.give.as_ref().ok_or("Sinatuki crystals")?;
                assert_eq!(
                    (reward.item.as_str(), reward.count),
                    ("oteryn:item.tibia.i7290", 5)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn sinatuki_mixed_feeding_and_one_final_fish() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::offered_for(loaded.catalogue())?;
        let callbacks: Vec<_> = callbacks
            .iter()
            .filter(|row| row.npc == "oteryn:npc.sinatuki")
            .collect();
        for trout in 0..=99 {
            let mut held = BTreeMap::from([
                ("oteryn:item.tibia.i7158".to_owned(), trout),
                ("oteryn:item.tibia.i7159".to_owned(), 99 - trout),
            ]);
            let mut progress = BTreeMap::new();
            let mut stage = -1;
            while held.values().sum::<u64>() > 0 {
                let stack = held.iter().find(|(_, count)| **count > 0).ok_or("stack")?;
                let selected = BTreeMap::from([(stack.0.clone(), *stack.1)]);
                let rows: Vec<_> = callbacks
                    .iter()
                    .filter(|row| {
                        row.storage.iter().all(|gate| {
                            let value = progress.get(&gate.track).copied().or_else(|| {
                                loaded
                                    .catalogue()
                                    .track(&gate.track)
                                    .map(|track| track.initial)
                            });
                            value.is_some_and(|v| (gate.minimum..=gate.maximum).contains(&v))
                        }) && row.inventory.iter().all(|rule| rule.holds(&selected))
                            && row
                                .state_ops
                                .iter()
                                .all(|op| op.advisory_holds(loaded.catalogue(), &progress))
                    })
                    .collect();
                let [first] = rows.as_slice() else {
                    return Err(format!(
                        "ambiguous feeding for {trout} trout: {}",
                        rows.len()
                    ));
                };
                assert!(!first.completes && first.achievement.is_none() && first.give.is_none());
                let cost = &first.take[0];
                assert_eq!(
                    u64::from(cost.count),
                    *stack.1,
                    "each nupi feeds the selected stack"
                );
                *held.get_mut(&cost.item).ok_or("fish")? -= u64::from(cost.count);
                let changes = loaded
                    .catalogue()
                    .evaluate(
                        loaded.catalogue().transition(&first.key).ok_or("payment")?,
                        &progress,
                        1,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                for change in changes {
                    progress.insert(change.track, change.after);
                }
                stage = first.storage[0].set;
            }
            assert_eq!(stage, 1);
            assert_eq!(progress.get(sinatuki::CONTRIBUTION), Some(&99));
        }
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            let held = BTreeMap::from([(item.to_owned(), 1)]);
            let rows: Vec<_> = callbacks
                .iter()
                .filter(|row| {
                    row.npc == "oteryn:npc.sinatuki"
                        && row.storage[0].minimum == 1
                        && row.inventory.iter().all(|rule| rule.holds(&held))
                })
                .collect();
            let [last] = rows.as_slice() else {
                return Err(format!("missing final feeding for {item}"));
            };
            assert_eq!(last.take[0].count, 1);
            assert_eq!(last.give.as_ref().ok_or("missing shards")?.count, 5);
            assert!(last.completes && last.achievement.is_some());
        }
        Ok(())
    }

    #[test]
    fn sinatuki_repeat_hand_ins_load_at_the_completed_stage() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::offered_for(lowered.catalogue())?;
        let historical = load_for(lowered.catalogue())?;
        for row in historical
            .iter()
            .filter(|row| row.npc == "oteryn:npc.sinatuki" && row.key.ends_with("-repeat"))
        {
            assert!(row.is_paid_exchange());
            assert!(matches!(row.take.as_slice(), [cost] if matches!(cost.count, 99 | 100)));
            assert!(row.give.as_ref().is_some_and(|reward| {
                reward.item == "oteryn:item.tibia.i7290" && reward.count == 5
            }));
        }
        for item in ["oteryn:item.tibia.i7158", "oteryn:item.tibia.i7159"] {
            for quantity in [99, 100, 101] {
                let carried = BTreeMap::from([(item.to_owned(), quantity)]);
                let eligible: Vec<_> = callbacks
                    .iter()
                    .filter(|callback| {
                        callback.npc == "oteryn:npc.sinatuki"
                            && callback
                                .storage
                                .iter()
                                .all(|state| (state.minimum..=state.maximum).contains(&2))
                            && callback.inventory.iter().all(|rule| rule.holds(&carried))
                    })
                    .collect();
                assert!(eligible.is_empty(), "{item} × {quantity} at stage 2");
            }
        }
        Ok(())
    }

    #[test]
    fn published_ungated_quest_hash_baseline() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = lowered.catalogue();
        let outfit = "oteryn:quest.outfit_and_addon_quests";
        let (pre_citizen_pin, pre_citizen_defaults) = catalogue
            .npc_legacy
            .get(outfit)
            .ok_or("published Citizen predecessor")?;
        assert_eq!(*pre_citizen_pin, OUTFIT_TRAIN_REWARDS_BEFORE_CITIZEN);
        for (pin, tracks) in [
            (OUTFIT_TRACKS_BEFORE_CITIZEN, 51),
            (OUTFIT_REWARDS_BEFORE_CITIZEN, 52),
            (OUTFIT_PKQ4_REWARDS_BEFORE_CITIZEN, 52),
            (OUTFIT_PKQ3_REWARDS_BEFORE_CITIZEN, 58),
        ] {
            assert_ne!(catalogue.definition_hash(outfit), Some(pin));
            let defaults = super::super::npc_rules::legacy_defaults(catalogue, outfit, &pin)
                .ok_or("published Outfit defaults")?;
            assert_eq!(defaults.len(), tracks);
            assert!(
                defaults
                    .iter()
                    .all(|(key, value)| pre_citizen_defaults.get(key) == Some(value))
            );
        }
        for (key, expected) in [
            // Includes the source seal callbacks, packed counter and Siflind vial grant.
            (
                "oteryn:quest.the_ice_islands_quest",
                // The source Sven route binds the Barbarian Test and native mammoth;
                // q115 train 2 adds the Waterskin of Mead memory-crystal route and
                // keeps the mead success streak across Sven's refill
                // (8795c038 stays an accepted predecessor pin).
                "ecc550cc6a104ed087567a44323713533b933a7bddfe68369f50650736078fc9",
            ),
            (
                "oteryn:quest.the_spirit_will_get_you_quest",
                "0df1f07a25989a00e27d16a890e8598556f37bcb08deb2a3b2feab8958747414",
            ),
        ] {
            let hash = catalogue.definition_hash(key).ok_or("published quest")?;
            assert_eq!(
                hash.iter().map(|b| format!("{b:02x}")).collect::<String>(),
                expected,
                "published ungated quest {key}"
            );
        }
        Ok(())
    }

    #[test]
    fn registered_shards_preserve_each_original_record_bound() -> Result<(), String> {
        let shards = DOCUMENTS
            .iter()
            .map(|source| {
                serde_json::from_str::<Document>(source).map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut expected = BTreeSet::new();
        for shard in &shards {
            assert!(shard.callbacks.len() <= questpc7_registry_bounds::PER_DOCUMENT);
            assert!(shard.tracks.len() <= questpc7_registry_bounds::PER_DOCUMENT);
            for callback in &shard.callbacks {
                assert!(expected.insert(callback.key.clone()), "{}", callback.key);
            }
        }
        assert!(expected.insert(colours_peer::KEY.to_owned()));
        for species in ["perch", "trout"] {
            for fish in 1..=100 {
                for phase in ["feed", "ready"] {
                    if fish < 99 || phase == "ready" {
                        assert!(expected.insert(format!(
                            "oteryn:quest-reward/sinatuki/stack-{species}-{fish}-{phase}"
                        )));
                    }
                }
            }
            assert!(expected.insert(format!("oteryn:quest-reward/sinatuki/final-{species}")));
        }
        if let Some(full) = shards
            .iter()
            .flat_map(|shard| &shard.callbacks)
            .find(|row| row.key == "oteryn:quest-reward/inquisition-vampire-hunt-dust/collect")
        {
            let hand_in = full
                .key
                .strip_suffix("/collect")
                .ok_or("Storkus collect key")?;
            let payment = full.take.first().ok_or("Storkus payment")?;
            let dust = full.storage.last().ok_or("Storkus counter")?;
            for stored in dust.minimum..dust.set {
                for count in 1..=dust.set - stored {
                    if (stored, count) != (dust.minimum, i64::from(payment.count)) {
                        assert!(expected.insert(format!("{hand_in}/deposit-{stored}-{count}")));
                    }
                }
            }
        }
        for callback in super::super::world_change_journals::npc_callbacks()? {
            assert!(expected.insert(callback.key));
        }
        for directory in ["native-reward-callbacks", "npc-callbacks"] {
            for row in crate::r4_entries::rows(directory, "callbacks")? {
                let key = row["key"].as_str().ok_or("entry callback key")?;
                assert!(expected.insert(key.to_owned()), "{key}");
            }
        }
        let registered = load()?;
        let storkus_dust = registered
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/inquisition-vampire-hunt-dust")
            })
            .collect::<Vec<_>>();
        assert_eq!(storkus_dust.len(), 212);
        for callback in storkus_dust {
            let [questline, mission, dust] = callback.storage.as_slice() else {
                return Err(format!("missing Storkus stages for {}", callback.key));
            };
            let suffix = callback
                .key
                .strip_prefix("oteryn:quest-reward/inquisition-vampire-hunt-dust/")
                .ok_or("Storkus callback prefix")?;
            let (topic, keyword, saved, next, count, advances) = match suffix {
                "accept" => (9, "yes", 0, 1, 0, false),
                "collect" => (1, "yes", 1, 21, 20, false),
                "already-paid" => (0, "mission", 21, 21, 0, true),
                _ => {
                    let (saved, count) = suffix
                        .strip_prefix("deposit-")
                        .and_then(|variant| variant.split_once('-'))
                        .ok_or("Storkus deposit key")?;
                    let saved = saved.parse::<i64>().map_err(|error| error.to_string())?;
                    let count = count.parse::<u16>().map_err(|error| error.to_string())?;
                    (1, "yes", saved, saved + i64::from(count), count, false)
                }
            };
            assert_eq!(
                (callback.topic, callback.keywords.as_slice()),
                (topic, &[keyword.to_owned()][..])
            );
            assert_eq!((questline.minimum, questline.maximum), (6, 6));
            assert_eq!(
                (dust.minimum, dust.maximum, dust.set, dust.preserve),
                (saved, saved, next, advances)
            );
            assert_eq!(
                (questline.set, questline.preserve),
                (if advances { 7 } else { 6 }, !advances)
            );
            if count == 0 {
                assert!(callback.take.is_empty());
            } else {
                assert_eq!(callback.take.len(), 1);
                assert_eq!(callback.take[0].item, "oteryn:item.tibia.i5905");
                assert_eq!(callback.take[0].count, count);
            }
            assert_eq!(
                (mission.minimum, mission.maximum),
                (0, 1),
                "{}",
                callback.key
            );
            assert_eq!(
                (mission.set, mission.preserve),
                (if advances { 2 } else { 1 }, !advances)
            );
        }
        assert_eq!(registered.len(), expected.len());
        assert_eq!(
            registered
                .into_iter()
                .map(|callback| callback.key)
                .collect::<BTreeSet<_>>(),
            expected
        );
        let mut document: serde_json::Value =
            serde_json::from_str(DOCUMENTS[0]).map_err(|error| error.to_string())?;
        let callbacks = document["callbacks"].as_array_mut().ok_or("callbacks")?;
        let first = callbacks.first().ok_or("first callback")?.clone();
        while callbacks.len() <= questpc7_registry_bounds::PER_DOCUMENT {
            callbacks.push(first.clone());
        }
        assert_eq!(
            parse(&document.to_string()).err().as_deref(),
            Some("reward callback bounds")
        );
        assert_eq!(
            parse_documents(&[DOCUMENTS[0]; DOCUMENTS.len() + 1])
                .err()
                .as_deref(),
            Some("reward callback document bounds")
        );
        Ok(())
    }

    #[test]
    fn authored_shards_complete_only_the_selected_quest_and_preserve_old_plans()
    -> Result<(), String> {
        let (full_outfit, shared): (Vec<_>, Vec<_>) = parse(DOCUMENTS[0])?
            .into_iter()
            .chain(parse(OUTFIT_COMPLETIONS)?)
            .partition(|callback| callback.key.ends_with("-full-outfit"));
        assert_eq!(full_outfit.len(), 14);
        assert_eq!(parse(OUTFIT_COMPLETIONS)?.len(), 18);
        let (qb, legacy): (Vec<_>, Vec<_>) = shared.into_iter().partition(is_qb_outfit_extension);
        assert_eq!(qb.len(), 31);
        let callbacks = load()?;
        let gnomally: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/gnomally-exchange-")
            })
            .collect();
        assert_eq!(gnomally.len(), 15);
        assert!(
            gnomally
                .iter()
                .all(|callback| callback.npc == "oteryn:npc.gnomally")
        );
        let cave_legacy_keys = [
            "oteryn:quest-reward/l12-cave-explorer-legacy-addon-1",
            "oteryn:quest-reward/l12-cave-explorer-legacy-addon-2",
            "oteryn:quest-reward/l12-cave-explorer-legacy-report",
        ];
        let classic = parse(include_str!(
            "../../../../../content/quests/npc-callbacks/classic-quest-rewards.json"
        ))?;
        let cave_legacy: BTreeSet<_> = classic
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| cave_legacy_keys.contains(key))
            .collect();
        assert_eq!(cave_legacy, BTreeSet::from(cave_legacy_keys));
        assert!(
            legacy
                .iter()
                .all(|callback| !cave_legacy_keys.contains(&callback.key.as_str()))
        );
        let post_report_pledge = "oteryn:quest-reward/l10-nightmare-join-after-report";
        assert_eq!(
            classic
                .iter()
                .filter(|callback| callback.key == post_report_pledge)
                .count(),
            1
        );
        assert!(
            legacy
                .iter()
                .all(|callback| callback.key != post_report_pledge)
        );
        let added_keys = [
            "oteryn:quest-reward/between-the-lines-phillip-accept",
            "oteryn:quest-reward/dark-trails-barazbaz-notebook",
            "oteryn:quest-reward/dark-trails-barnabas-pollen",
            "oteryn:quest-reward/dark-trails-barnabas-seance",
            "oteryn:quest-reward/dark-trails-beggar-king-sewers",
            "oteryn:quest-reward/dark-trails-elliott-sewers-permission",
            "oteryn:quest-reward/dark-trails-jacob-sewers-permission",
            "oteryn:quest-reward/dark-trails-jondrin-necrometer",
            "oteryn:quest-reward/dark-trails-marvin-archives-vote",
            "oteryn:quest-reward/dark-trails-sholley-friend",
            "oteryn:quest-reward/l10-brotherhood-dread-lord",
            "oteryn:quest-reward/l10-nightmare-lord-protector",
            "oteryn:quest-reward/l11-dream-warrior-task-base",
            "oteryn:quest-reward/l11-dream-warrior-undal-base",
            "oteryn:quest-reward/l11-dream-warrior-undal-first",
            "oteryn:quest-reward/l11-dream-warrior-undal-second",
            "oteryn:quest-reward/l2-festive-base-earned",
            "oteryn:quest-reward/l1-warmaster-crest-complete",
            "oteryn:quest-reward/l1-warmaster-tribal-complete",
            "oteryn:quest-reward/l1-wayfarer-cape-complete",
            "oteryn:quest-reward/l1-wayfarer-hat-complete",
            "oteryn:quest-reward/l10-golden-base-owned",
            "oteryn:quest-reward/l10-golden-boots-owned",
            "oteryn:quest-reward/l10-golden-helmet-owned",
            "oteryn:quest-reward/l2-wizard-flowers",
            "oteryn:quest-reward/l2-wizard-flowers-start",
            "oteryn:quest-reward/l2-wizard-legs",
            "oteryn:quest-reward/l2-wizard-mail",
            "oteryn:quest-reward/l2-wizard-shield",
            "oteryn:quest-reward/l2-wizard-skull",
            "oteryn:quest-reward/l2-wizard-start",
            "oteryn:quest-reward/l3-demon-helmet-complete",
            "oteryn:quest-reward/l3-demon-shield-complete",
            "oteryn:quest-reward/l8-hunter-elane-gloves",
            "oteryn:quest-reward/l8-hunter-elane-gloves-sale",
            "oteryn:quest-reward/l8-hunter-gloves-sale",
            "oteryn:quest-reward/m36-rock-steady-confirm",
            "oteryn:quest-reward/m36-rock-steady-first",
            "oteryn:quest-reward/m36-rock-steady-second",
            "oteryn:quest-reward/m36-rock-steady-start",
            "oteryn:quest-reward/m36-rock-steady-weapon",
        ];
        let added: BTreeSet<_> = legacy
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| added_keys.contains(key))
            .collect();
        assert_eq!(added, BTreeSet::from(added_keys));
        // Q03 adds the Swamp Fever medicine donation to origin/staging 06e9e18eed's 226.
        // Dark Trails adds the Doubleday probe report.
        assert_eq!(legacy.len(), 229);
        let original: Vec<_> = legacy
            .iter()
            .filter(|callback| !added_keys.contains(&callback.key.as_str()))
            .collect();
        // Dark Trails' Doubleday probe report is not one of the added keys.
        assert_eq!(original.len(), 188);
        let programmes = parse(include_str!(
            "../../../../../content/quests/npc-callbacks/questpc7-programmes.json"
        ))?;
        let wayland_exchanges = BTreeSet::from([
            "oteryn:quest-reward/questpc7-illuminated-basic",
            "oteryn:quest-reward/questpc7-illuminated-halo",
            "oteryn:quest-reward/questpc7-illuminated-insignia",
        ]);
        let actual_wayland_exchanges = programmes
            .iter()
            .filter(|callback| wayland_exchanges.contains(callback.key.as_str()))
            .map(|callback| callback.key.as_str())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual_wayland_exchanges, wayland_exchanges);
        let friends_exchanges = BTreeSet::from([
            "oteryn:quest-reward/questpc7-friends-draconian-steel",
            "oteryn:quest-reward/questpc7-friends-hand-in-skirts",
            "oteryn:quest-reward/questpc7-friends-request-friendship",
        ]);
        let actual_friends_exchanges = programmes
            .iter()
            .map(|callback| callback.key.as_str())
            .filter(|key| friends_exchanges.contains(key))
            .collect::<BTreeSet<_>>();
        let owners = load()?;
        let steel: Vec<_> = owners
            .iter()
            .filter(|callback| {
                callback.npc == "oteryn:npc.a_sweaty_cyclops"
                    && callback.topic == 6
                    && callback.keywords.iter().any(|word| word == "yes")
            })
            .collect();
        assert_eq!(steel.len(), 1);
        if steel[0].key == "oteryn:quest-reward/qc-obsidian-draconian-steel" {
            assert!(actual_friends_exchanges.is_empty());
        } else {
            assert_eq!(actual_friends_exchanges, friends_exchanges);
        }
        let alternate_goldens = programmes
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-reward/questpc7-commission-golden-")
            })
            .count();
        assert_eq!(alternate_goldens, 14);
        assert_eq!(
            programmes.len()
                - actual_wayland_exchanges.len()
                - actual_friends_exchanges.len()
                - alternate_goldens,
            184
        );
        let published = published_markers::keys()?;
        for callback in &programmes {
            assert!(callback.key.starts_with("oteryn:quest-reward/questpc7-"));
            assert!(
                published.contains(&callback.key)
                    || friends_exchanges.contains(callback.key.as_str())
                    || callback
                        .key
                        .starts_with("oteryn:quest-reward/questpc7-commission-golden-")
            );
            assert!(
                !(published.contains(&callback.key)
                    && callback
                        .key
                        .starts_with("oteryn:quest-reward/questpc7-commission-golden-"))
            );
            assert!(legacy.iter().all(|old| old.key != callback.key));
        }
        for callback in original {
            let crown = callback.key == "oteryn:quest-reward/l4-royal-costume-crown";
            let completes = crown
                || matches!(
                    callback.key.as_str(),
                    "oteryn:quest-reward/l3-glooth-engineer-first-high"
                        | "oteryn:quest-reward/l3-glooth-engineer-second-after-first"
                        | "oteryn:quest-reward/l3-glooth-engineer-complete-owned"
                        | "oteryn:quest-reward/l2-battle-mage-book-complete"
                        | "oteryn:quest-reward/l2-battle-mage-epaulettes-complete"
                        | "oteryn:quest-reward/sven-mammoth-report"
                        | "oteryn:quest-reward/l10-nightmare-lord-protector"
                        | "oteryn:quest-reward/l11-issavi-second"
                        | "oteryn:quest-reward/l11-makeshift-reconcile"
                        | "oteryn:quest-reward/l10-golden-helmet"
                        | "oteryn:quest-reward/l10-golden-complete-owned"
                );
            assert_eq!(callback.completes, completes);
            assert_eq!(
                serde_json::to_value(callback)
                    .map_err(|e| e.to_string())?
                    .get("completes")
                    .is_some(),
                completes
            );
            if callback.key == "oteryn:quest-reward/l4-royal-costume-crown" {
                assert_eq!(callback.quest, "oteryn:quest.royal_costume_outfits_quest");
                assert_eq!(
                    (callback.storage[0].minimum, callback.storage[0].set),
                    (2, 3)
                );
            }
        }
        let completion = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/l6-spirit-confession")
            .ok_or("authored completion")?;
        assert!(completion.completes);
        assert_eq!(
            completion.quest,
            "oteryn:quest.the_spirit_will_get_you_quest"
        );
        assert!(completion.take.is_empty());
        assert_eq!(completion.present[0].count, 3);
        let catalogue = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            catalogue
                .catalogue()
                .transition(&completion.key)
                .ok_or("completion transition")?
                .completes
        );
        for callback in qb {
            assert!(
                catalogue.catalogue().transition(&callback.key).is_some(),
                "active QB outfit transition {}",
                callback.key
            );
        }
        assert!(parse_documents(&[DOCUMENTS[0], DOCUMENTS[0]]).is_err());
        let mut malformed: serde_json::Value =
            serde_json::from_str(DOCUMENTS[1]).map_err(|e| e.to_string())?;
        malformed["callbacks"][0]["completes"] = "yes".into();
        assert!(parse(&malformed.to_string()).is_err());
        Ok(())
    }
}

impl ItemReward {
    pub(super) fn valid(&self) -> bool {
        valid_item_reward(self)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardCounter {
    pub track: String,
    pub maximum: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CarriedItemRequirement {
    pub item: String,
    pub count: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_source: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardRequirements {
    pub min_level: u32,
    pub premium: bool,
    #[serde(default)]
    pub completed_quests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owned_cosmetics: Vec<OutfitReward>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owned_items: Vec<CarriedItemRequirement>,
}

#[cfg(test)]
mod receipt_test_base;

impl RewardRequirements {
    pub(super) fn valid(&self) -> bool {
        let slug = |value: &str, prefix: &str, maximum| {
            value.len() <= maximum
                && value.strip_prefix(prefix).is_some_and(|tail| {
                    !tail.is_empty()
                        && tail.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b"._/:-".contains(&b)
                        })
                })
        };
        self.min_level <= 1_000_000
            && self.completed_quests.len() <= 8
            && self.completed_quests.iter().collect::<BTreeSet<_>>().len()
                == self.completed_quests.len()
            && self
                .completed_quests
                .iter()
                .all(|key| slug(key, "oteryn:quest.", 128))
            && self.owned_items.len() <= 8
            && self
                .owned_items
                .iter()
                .map(|i| &i.item)
                .collect::<BTreeSet<_>>()
                .len()
                == self.owned_items.len()
            && self.owned_items.iter().all(|i| {
                slug(&i.item, "oteryn:item.", 256)
                    && (1..=100).contains(&i.count)
                    && i.map_source
                        .is_none_or(|key| key <= 0xffffffffffff && ((key >> 8) & 255) <= 15)
            })
            && self.owned_cosmetics.len() <= 8
            && self
                .owned_cosmetics
                .iter()
                .map(|o| &o.outfit)
                .collect::<BTreeSet<_>>()
                .len()
                == self.owned_cosmetics.len()
            && self.owned_cosmetics.iter().all(|o| {
                o.addons <= 3
                    && o.outfit.len() <= 160
                    && o.outfit.strip_prefix("oteryn:outfit.").is_some_and(|tail| {
                        !tail.is_empty()
                            && tail
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    })
            })
    }
}
#[cfg(test)]
mod lane_tests {
    use super::*;
    #[test]
    fn reward_extension_preserves_native_npc_legacy_bindings() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            !loaded.catalogue().npc_legacy.is_empty(),
            "adding rewards must preserve the native NPC source binding owner"
        );
        Ok(())
    }

    #[test]
    fn source_reward_predecessors_keep_saved_character_progress() -> Result<(), String> {
        let state = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = state.catalogue();
        for (quest, predecessor) in SOURCE_REWARD_PREDECESSORS {
            assert_ne!(catalogue.definition_hash(quest), Some(predecessor));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, quest, &predecessor),
                Some(&BTreeMap::new()),
                "{quest} needs to accept progress persisted on the exact main base"
            );
        }
        let friends = "oteryn:quest.friends_and_traders";
        let hash = super::super::published_quest_pins::hash(
            b"0a665893aa6b602883c71bfee786a71e86b2b9d3fdbffedf0ce619f17156d223",
        );
        assert_ne!(catalogue.definition_hash(friends), Some(hash));
        let defaults = BTreeMap::from([
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/default_start".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_blessed_stake_wait_time"
                    .into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_mermaid_marina".into(),
                0,
            ),
            (
                "oteryn:quest-progress/quest/u7_8/friends_and_traders/the_sweaty_cyclops".into(),
                0,
            ),
            ("oteryn:quest-progress/questpc7/friends/program".into(), -1),
            (
                "oteryn:quest-progress/questpc7/friends/steel-uses".into(),
                0,
            ),
            ("oteryn:quest-progress/questpc7/friends/yarn-uses".into(), 0),
        ]);
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, friends, &hash),
            Some(&defaults)
        );
        Ok(())
    }

    #[test]
    fn reward_extension_keeps_registered_predecessor_lookup_exact() -> Result<(), String> {
        let loaded = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/missions/quest-state.json"),
            "reward-predecessors",
        )
        .map_err(|error| format!("{error:?}"))?;
        let mut base = loaded.catalogue().clone();
        let fixture: BTreeMap<String, String> = serde_json::from_str(include_str!(
            "npc_rules/fixtures/m04_pre_completion_hashes.json"
        ))
        .map_err(|error| error.to_string())?;
        for (quest, text) in fixture {
            let mut hash = [0u8; 32];
            for (index, byte) in hash.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
                    .map_err(|error| error.to_string())?;
            }
            base.predecessors.insert(
                quest,
                vec![super::super::NpcDefinitionPredecessor {
                    hash,
                    defaults: BTreeMap::new(),
                }],
            );
        }
        let expected = base.predecessors.clone();
        assert_eq!(expected.len(), 2);
        let extended = extend_document(
            base,
            parse_document(include_str!(
                "../../../../../content/quests/npc-callbacks/fibula.json"
            ))?,
        )?;
        assert!(
            extended
                .transition("oteryn:quest-reward/fibula-key-repeat")
                .is_some(),
            "the real reward extension must add its callback"
        );
        assert_eq!(extended.predecessors, expected);
        for (quest, entries) in &expected {
            for entry in entries {
                assert_eq!(
                    super::super::npc_rules::legacy_defaults(&extended, quest, &entry.hash),
                    Some(&entry.defaults)
                );
                let mut invalid = entry.hash;
                invalid[0] ^= 1;
                assert!(
                    super::super::npc_rules::legacy_defaults(&extended, quest, &invalid).is_none()
                );
                assert!(
                    super::super::npc_rules::legacy_defaults(
                        &extended,
                        "oteryn:quest.unknown_predecessor",
                        &entry.hash,
                    )
                    .is_none()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn qpkg3_zalamon_binds_the_phantom_army_report() -> Result<(), String> {
        let callback = load()?
            .into_iter()
            .find(|callback| {
                callback.key == "oteryn:quest-reward/chosen/children/phantom-army-report"
            })
            .ok_or("missing live Phantom Army report")?;
        assert_eq!(callback.npc, "oteryn:npc.zalamon");
        assert_eq!(callback.keywords, ["mission"]);
        assert_eq!(callback.experience, Some(10_000));
        let item = callback.give.as_ref().ok_or("missing serpent crest")?;
        assert_eq!(
            (item.item.as_str(), item.count),
            ("oteryn:item.tibia.i10199", 1)
        );
        let effects: Vec<_> = callback
            .storage
            .iter()
            .map(|rule| (rule.track.as_str(), rule.minimum, rule.maximum, rule.set))
            .collect();
        assert_eq!(
            effects,
            [
                (
                    "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/questline",
                    20,
                    20,
                    21
                ),
                (
                    "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/mission05",
                    -1,
                    3,
                    3
                ),
            ]
        );
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        assert!(loaded.catalogue().transition(&callback.key).is_some());
        Ok(())
    }

    #[test]
    fn reward_document_tracks_equal_the_registered_ones() -> Result<(), String> {
        let source =
            include_str!("../../../../../content/quests/npc-callbacks/r4_quarry_survey.json");
        let mut value: serde_json::Value =
            serde_json::from_str(source).map_err(|error| error.to_string())?;
        let mut document = parse_document(source)?;
        // Declared, then created by the conversation storage alone.
        for declared in [true, false] {
            if !declared {
                value["tracks"] = serde_json::json!([]);
                document.tracks.clear();
            }
            let catalogue = extend_callbacks(
                QuestStateCatalogue::empty("content-1").ok_or("catalogue")?,
                document.callbacks.clone(),
                document.tracks.clone(),
            )?;
            assert!(!catalogue.tracks.is_empty());
            let expected: BTreeSet<_> = crate::r4_entries::document_tracks(&value)
                .into_iter()
                .collect();
            assert!(catalogue.tracks.keys().eq(&expected), "declared {declared}");
        }
        Ok(())
    }

    #[test]
    fn reward_amount_is_part_of_the_quest_definition_hash() -> Result<(), String> {
        let quest = super::super::grizzly_adams::QUEST;
        let document = parse_document(include_str!(
            "../../../../../content/quests/chosen-reward-callbacks.json"
        ))?;
        let reward = document
            .callbacks
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-reward/chosen/hunting-campaign")
            .ok_or("hunting campaign reward")?;
        let tracks: Vec<_> = document
            .tracks
            .into_iter()
            .filter(|track| track.quest == quest)
            .collect();
        let mut changed = reward.clone();
        changed.give.as_mut().ok_or("reward payout")?.count = 51;
        let empty = receipt_test_base::catalogue;
        let before = extend_callbacks(empty()?, vec![reward], tracks.clone())?;
        let changed = extend_callbacks(empty()?, vec![changed], tracks)?;
        assert_ne!(
            before.definition_hash(quest).ok_or("original quest hash")?,
            changed.definition_hash(quest).ok_or("mutated quest hash")?,
            "a changed payout must not reuse a running quest's pinned value plan"
        );
        Ok(())
    }

    #[test]
    fn reward_receipt_predicates_require_the_same_quest_and_declared_value() -> Result<(), String> {
        let base = receipt_test_base::catalogue()?;
        // Include every receipt-gated callback and its production receipt owner;
        // unrelated participant prerequisites are covered separately.
        let callbacks: Vec<_> = load()?
            .into_iter()
            .filter(|callback| !callback.required_receipts.is_empty())
            .collect();
        assert!(!callbacks.is_empty());
        let extend_receipts = |base| extend_callbacks(base, callbacks.clone(), vec![]);
        extend_receipts(base.clone())?;
        let transition = "oteryn:quest-transition/grizzly/report-boss-1";
        let track = super::super::grizzly_adams::storage_track(34100);
        let mut foreign_transition = base.clone();
        foreign_transition
            .transitions
            .get_mut(transition)
            .ok_or("report")?
            .quest = "oteryn:quest.foreign".into();
        assert!(extend_receipts(foreign_transition).is_err());
        let mut foreign_track = base.clone();
        foreign_track
            .tracks
            .get_mut(&track)
            .ok_or("boss track")?
            .quest = "oteryn:quest.foreign".into();
        assert!(extend_receipts(foreign_track).is_err());
        let mut bounded = base;
        bounded.tracks.get_mut(&track).ok_or("boss track")?.max = 2;
        assert!(extend_receipts(bounded).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod lane_counter_tests {
    use super::*;
    #[test]
    fn service_counter_uses_real_add_owner_and_refuses_at_its_bound() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("questpc7-friends-royal-steel"))
            .ok_or("service")?;
        callback.counter.as_mut().ok_or("counter")?.maximum = 2;
        let counter = callback.counter.as_ref().ok_or("counter")?.track.clone();
        let parent = callback.storage[0].track.clone();
        let catalogue = extend_fixture_callbacks(
            QuestStateCatalogue::new("counter-test", vec![], vec![])
                .map_err(|e| format!("{e:?}"))?,
            std::slice::from_ref(&callback),
        )?;
        let transition = catalogue.transition(&callback.key).ok_or("transition")?;
        assert_eq!(
            *transition,
            primary_transition(&callback)?,
            "bound admission must validate the same counter operation as lowering"
        );
        let mut stored = BTreeMap::from([(parent.clone(), 1)]);
        for value in 1..=2 {
            let changes = catalogue
                .evaluate(transition, &stored, 0)
                .map_err(|e| format!("{e:?}"))?;
            let change = changes
                .iter()
                .find(|c| c.track == counter)
                .ok_or("missing counted receipt")?;
            assert_eq!((change.before, change.after), (value - 1, value));
            assert!(
                changes
                    .iter()
                    .any(|c| c.track == parent && c.before == 1 && c.after == 1)
            );
            stored.insert(counter.clone(), value);
        }
        assert!(
            catalogue.evaluate(transition, &stored, 0).is_err(),
            "exhausted counter cannot overflow or consume another input"
        );
        for maximum in [0, 1_000_000_000_001] {
            let mut invalid = callback.clone();
            invalid.counter.as_mut().ok_or("counter")?.maximum = maximum;
            assert!(
                parse(&serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string()).is_err()
            );
        }
        callback.counter.as_mut().ok_or("counter")?.track = parent;
        assert!(
            parse(&serde_json::json!({"schema":1,"callbacks":[callback]}).to_string()).is_err(),
            "counter cannot take over its prerequisite track"
        );
        Ok(())
    }
    #[test]
    fn npc_rewards_reject_mixed_or_unbounded_backpack_outputs() -> Result<(), String> {
        let mut document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/quests/shared-reward-callbacks.json"
        ))
        .map_err(|error| error.to_string())?;
        document["callbacks"][0]["outfit"] = serde_json::Value::Null;
        let valid = serde_json::json!({"item":"oteryn:item.tibia.i2853","count":1,
            "contents":[],"backpack_outputs":[{"item":"oteryn:item.tibia.i3034","count":1}]});
        document["callbacks"][0]["give"] = valid.clone();
        let parsed = parse(&document.to_string());
        assert!(parsed.is_ok(), "bounded backpack delivery: {parsed:?}");
        let mut mixed = valid.clone();
        mixed["contents"] = serde_json::json!([{"item":"oteryn:item.tibia.i3031","count":1}]);
        let mut excessive = valid.clone();
        excessive["backpack_outputs"] = serde_json::json!(vec![
            serde_json::json!({"item":"oteryn:item.tibia.i3034","count":1});
            20
        ]);
        let mut empty_quantity = valid;
        empty_quantity["backpack_outputs"][0]["count"] = serde_json::json!(0);
        for invalid in [mixed, excessive, empty_quantity] {
            document["callbacks"][0]["give"] = invalid;
            assert!(parse(&document.to_string()).is_err());
        }
        Ok(())
    }
    #[test]
    fn quest_fees_preserve_free_callback_identity_and_reject_coin_double_charge()
    -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/shared-reward-callbacks.json");
        let mut document: serde_json::Value =
            serde_json::from_str(source).map_err(|error| error.to_string())?;
        let free = parse(source)?.remove(0);
        assert!(free.fee.is_none());
        assert!(
            serde_json::to_value(&free)
                .map_err(|error| error.to_string())?
                .get("fee")
                .is_none()
        );
        document["callbacks"][0]["fee"] = serde_json::json!({"gold":100,"include_bank":true});
        assert!(parse(&document.to_string()).is_ok());
        for gold in [0_u64, 1_000_000_000_001] {
            let mut invalid = document.clone();
            invalid["callbacks"][0]["fee"]["gold"] = gold.into();
            assert!(parse(&invalid.to_string()).is_err());
        }
        for coin in [3031, 3035, 3043] {
            let mut invalid = document.clone();
            invalid["callbacks"][0]["take"] = serde_json::json!([
                {"item":format!("oteryn:item.tibia.i{coin}"),"count":1}
            ]);
            assert!(parse(&invalid.to_string()).is_err());
        }
        Ok(())
    }

    fn state_ops_callback() -> Result<RewardCallback, String> {
        serde_json::from_value(serde_json::json!({
            "key":"oteryn:quest-reward/state_ops_test/start","quest":"oteryn:quest.state_ops_test",
            "npc":"oteryn:npc.test","keywords":["start"],"topic":0,"next_topic":0,
            "storage":[{"track":"oteryn:quest-progress/state_ops_test/stage","minimum":-1,"maximum":-1,"set":1}],
            "take":[],"give":null,"outfit":null,"achievement":null,"reply":["Start."],"sources":["test:state-ops"]
        })).map_err(|error|error.to_string())
    }

    fn clock_declaration() -> TrackDeclaration {
        TrackDeclaration {
            writable: true,
            key: "oteryn:quest-progress/state_ops_test/clock".into(),
            quest: "oteryn:quest.state_ops_test".into(),
            initial: 0,
            min: 0,
            max: i64::MAX,
            sources: vec!["test:clock".into()],
        }
    }

    fn callback_hash(
        callback: RewardCallback,
        declarations: Vec<TrackDeclaration>,
    ) -> Result<String, String> {
        let quest = callback.quest.clone();
        let catalogue = extend_callbacks(
            QuestStateCatalogue::empty("content-1").ok_or("empty catalogue")?,
            vec![callback],
            declarations,
        )?;
        Ok(catalogue
            .definition_hash(&quest)
            .ok_or("definition hash")?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    #[test]
    fn free_legacy_hash_is_stable_and_fees_premium_operations_and_guards_are_bound()
    -> Result<(), String> {
        let legacy = state_ops_callback()?;
        // Snapshot computed from the pre-port reward tuple and version2 quest encoding.
        let baseline = callback_hash(legacy.clone(), Vec::new())?;
        assert_eq!(
            baseline,
            "4a17ff7834109f75619e0aac06f022d0485ef3a7f9ca89973479c244c4d7ffea"
        );
        let encoded = serde_json::to_value(&legacy).map_err(|error| error.to_string())?;
        for omitted in ["state_ops", "fee", "requires_premium"] {
            assert!(encoded.get(omitted).is_none());
        }
        let mut paid = legacy.clone();
        paid.fee = Some(MonetaryFee {
            gold: 50,
            include_bank: false,
        });
        let first = callback_hash(paid.clone(), Vec::new())?;
        assert_ne!(first, baseline);
        paid.fee.as_mut().ok_or("fee")?.gold = 51;
        assert_ne!(callback_hash(paid.clone(), Vec::new())?, first);
        paid.fee = Some(MonetaryFee {
            gold: 50,
            include_bank: true,
        });
        assert_ne!(callback_hash(paid, Vec::new())?, first);
        let mut premium = legacy.clone();
        premium.requires_premium = true;
        assert_ne!(callback_hash(premium, Vec::new())?, baseline);
        let clock = clock_declaration();
        let mut operation = legacy;
        operation.state_ops.push(StateOperation {
            track: clock.key.clone(),
            from: StateCondition::ElapsedLessThan { seconds: 1800 },
            effect: StateMutation::Add { value: 0 },
        });
        let with_guard = callback_hash(operation.clone(), vec![clock.clone()])?;
        operation.state_ops[0].from = StateCondition::ElapsedLessThan { seconds: 1801 };
        assert_ne!(
            callback_hash(operation.clone(), vec![clock.clone()])?,
            with_guard
        );
        operation.state_ops[0].from = StateCondition::ElapsedLessThan { seconds: 1800 };
        operation.state_ops[0].effect = StateMutation::SetNow;
        assert_ne!(callback_hash(operation, vec![clock])?, with_guard);
        Ok(())
    }

    #[test]
    fn state_operations_require_exact_writable_owned_declarations() -> Result<(), String> {
        let mut callback = state_ops_callback()?;
        let clock = clock_declaration();
        callback.state_ops.push(StateOperation {
            track: clock.key.clone(),
            from: StateCondition::Any,
            effect: StateMutation::SetNow,
        });
        assert!(callback_hash(callback.clone(), Vec::new()).is_err());
        callback_hash(callback.clone(), vec![clock.clone()])?;
        let mut foreign = clock.clone();
        foreign.quest = "oteryn:quest.other".into();
        assert!(callback_hash(callback.clone(), vec![foreign]).is_err());
        let mut untyped = clock.clone();
        untyped.initial = -1;
        untyped.min = -1;
        assert!(callback_hash(callback.clone(), vec![untyped]).is_err());
        let serialized = serde_json::to_value(&callback).map_err(|error| error.to_string())?;
        let mut document = serde_json::json!({"schema":1,"tracks":[{"writable":true,"key":clock.key,"quest":clock.quest,"initial":0,"min":0,"max":i64::MAX,"sources":["test:clock"]}],"callbacks":[serialized]});
        parse_document(&document.to_string())?;
        for edit in 0..4 {
            let mut invalid = document.clone();
            match edit {
                0 => invalid["tracks"][0]["writable"] = false.into(),
                1 => invalid["tracks"][0]["quest"] = "oteryn:quest.other".into(),
                2 => invalid["tracks"][0]["initial"] = (-1).into(),
                _ => {
                    invalid["callbacks"][0]["state_ops"][0]["track"] =
                        invalid["callbacks"][0]["storage"][0]["track"].clone()
                }
            }
            assert!(
                parse_document(&invalid.to_string()).is_err(),
                "invalid declaration/operator case {edit}"
            );
        }
        document["tracks"] = serde_json::json!([]);
        let undeclared = parse_document(&document.to_string())?;
        assert!(
            extend_callbacks(
                QuestStateCatalogue::empty("content-1").ok_or("empty")?,
                undeclared.callbacks,
                undeclared.tracks
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn rottin_lucky_loop_weighted_bundles_bind_the_value_plan() -> Result<(), String> {
        let mut callback = parse(DOCUMENTS[0])?
            .into_iter()
            .find(|callback| !callback.storage.is_empty() && callback.give.is_some())
            .ok_or("published item callback")?;
        let bundle = |item: &str, count, additional| ItemReward {
            premium: false,
            item: item.into(),
            count,
            contents: Vec::new(),
            key_number: None,
            backpack_outputs: Vec::new(),
            text: None,
            additional,
        };
        let platinum = "oteryn:item.tibia.i3035";
        callback.give = Some(bundle(platinum, 5, vec![]));
        let baseline = value_plan(&callback)?;
        let fixed_transition = primary_transition(&callback)?;
        callback.weighted_rewards = vec![
            WeightedReward {
                chance: 9,
                reward: bundle(
                    platinum,
                    3,
                    vec![ItemAmount {
                        item: "oteryn:item.tibia.i3053".into(),
                        count: 1,
                        fluid_subtype: None,
                    }],
                ),
            },
            WeightedReward {
                chance: 1,
                reward: bundle("oteryn:item.tibia.i12260", 1, vec![]),
            },
        ];
        assert!(callback.valid_weighted_rewards());
        assert_ne!(value_plan(&callback)?, baseline);
        assert_ne!(primary_transition(&callback)?, fixed_transition);
        assert!(published_markers::needs_marker(
            &callback,
            &published_markers::keys()?
        ));
        for percentile in 0..100 {
            let reward = callback.reward_for_percentile(percentile).ok_or("bundle")?;
            match percentile {
                90..=98 => {
                    assert_eq!((&*reward.item, reward.count), (platinum, 3));
                    assert_eq!(&reward.additional[0].item, "oteryn:item.tibia.i3053");
                }
                99 => assert_eq!(&reward.item, "oteryn:item.tibia.i12260"),
                _ => assert_eq!((&*reward.item, reward.count), (platinum, 5)),
            }
        }
        assert!(callback.reward_for_percentile(100).is_none());
        let weighted_transition = primary_transition(&callback)?;
        callback.weighted_rewards[0].chance = 8;
        assert_ne!(primary_transition(&callback)?, weighted_transition);
        callback.weighted_rewards[0].chance = 99;
        assert!(!callback.valid_weighted_rewards());
        Ok(())
    }

    #[test]
    fn published_marker_compatibility_keeps_new_value_terms_bound() -> Result<(), String> {
        let published = published_markers::keys()?;
        let callback = parse(DOCUMENTS[0])?
            .into_iter()
            // An empty catalogue declares no foreign prerequisite tracks.
            .find(|callback| {
                !callback.storage.is_empty()
                    && callback.give.is_some()
                    && callback.requires.is_empty()
            })
            .ok_or("published item callback")?;
        assert!(!published_markers::needs_marker(&callback, &published));
        let before = callback_hash(callback.clone(), Vec::new())?;
        let mut occurrence = callback.clone();
        occurrence.per_occurrence_mint = true;
        assert!(published_markers::needs_marker(&occurrence, &published));
        assert_ne!(callback_hash(occurrence, Vec::new())?, before);
        let mut carried = callback.clone();
        carried.carried_exchange = true;
        assert!(published_markers::needs_marker(&carried, &published));
        let mut outputs = callback.clone();
        outputs
            .give
            .as_mut()
            .ok_or("give")?
            .backpack_outputs
            .push(ItemAmount {
                item: "oteryn:item.tibia.i3031".into(),
                count: 1,
                fluid_subtype: None,
            });
        assert!(published_markers::needs_marker(&outputs, &published));
        let mut receipt = callback;
        receipt.required_receipts.push(ReceiptPredicate {
            transition: "oteryn:quest-reward/fixture".into(),
            track: "oteryn:quest-progress/fixture/stage".into(),
            value: 1,
        });
        assert!(published_markers::needs_marker(&receipt, &published));
        let chosen = parse(include_str!(
            "../../../../../content/quests/chosen-reward-callbacks.json"
        ))?
        .into_iter()
        .next()
        .ok_or("chosen")?;
        assert!(published_markers::needs_marker(&chosen, &published));
        assert!(published_markers::needs_marker(
            &state_ops_callback()?,
            &published
        ));
        Ok(())
    }

    #[test]
    fn occurrence_mint_is_explicit_portable_and_part_of_the_value_hash() -> Result<(), String> {
        let mut callback = load()?
            .into_iter()
            .find(|c| c.key.ends_with("/venore-daily/maintenance/accept"))
            .ok_or("accept")?;
        let legacy = value_plan(&callback)?;
        let encoded = serde_json::to_value(&callback).map_err(|e| e.to_string())?;
        assert!(encoded.get("per_occurrence_mint").is_none());
        callback.per_occurrence_mint = true;
        assert_ne!(legacy, value_plan(&callback)?);
        let document = serde_json::json!({"schema":1,"callbacks":[callback]});
        assert!(parse(&document.to_string()).is_ok());
        for case in 0..3 {
            let mut bad = document.clone();
            match case {
                0 => bad["callbacks"][0]["give"] = serde_json::Value::Null,
                1 => {
                    bad["callbacks"][0]["outfit"] =
                        serde_json::json!({"outfit":"oteryn:outfit.revenant","addons":0})
                }
                _ => bad["callbacks"][0]["per_occurrence_mint"] = "true".into(),
            }
            assert!(
                parse(&bad.to_string()).is_err(),
                "occurrence option case {case}"
            );
        }
        callback.per_occurrence_mint = false;
        assert_eq!(legacy, value_plan(&callback)?);
        Ok(())
    }
}

#[cfg(test)]
mod world_track_owner_tests {
    use super::*;

    #[test]
    fn world_only_track_declarations_preserve_exact_quest_ownership() -> Result<(), String> {
        let source = include_str!("../../../../../content/quests/chosen-reward-callbacks.json");
        let document = parse_document(source)?;
        assert!(
            document
                .tracks
                .iter()
                .any(|track| track.key == "oteryn:quest-progress/chosen/winterlight/stage")
        );
        let mut wrong: serde_json::Value =
            serde_json::from_str(source).map_err(|e| e.to_string())?;
        let track = wrong["tracks"]
            .as_array_mut()
            .ok_or("tracks")?
            .iter_mut()
            .find(|track| track["key"] == "oteryn:quest-progress/chosen/winterlight/stage")
            .ok_or("stage")?;
        track["quest"] = "oteryn:quest.authored.venore_daily_tasks_quest".into();
        let wrong = serde_json::to_string(&wrong).map_err(|e| e.to_string())?;
        assert!(
            parse_document(&wrong).is_err(),
            "world/death ownership cannot be reassigned by a declaration"
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "reward_callbacks/venore_tests.rs"]
mod venore_tests;

#[cfg(test)]
mod qnpcfx_tests;

#[cfg(test)]
mod m10_magic_tests;

#[cfg(test)]
#[path = "reward_callbacks/readable_text_tests.rs"]
mod readable_text_tests;

#[cfg(test)]
#[path = "reward_callbacks/map_mark_tests.rs"]
mod map_mark_tests;

#[cfg(test)]
mod multiple_rewards_tests;

#[cfg(test)]
mod outfit_reward_predecessor_tests {
    use super::*;

    const QUEST: &str = "oteryn:quest.outfit_and_addon_quests";

    fn fixture() -> Result<(QuestStateCatalogue, QuestStateCatalogue), String> {
        let lowered = super::super::loader::parse_quest_state(
            include_str!("../../../../../content/quests/missions/quest-state.json"),
            "outfit-predecessor",
        )
        .map_err(|error| format!("{error:?}"))?;
        let bindings = lowered
            .catalogue()
            .tracks
            .keys()
            .filter_map(|key| {
                lowered
                    .source_track(key)
                    .map(|source| (key.clone(), source.to_owned()))
            })
            .collect();
        let before = declare_tracks(lowered.catalogue().clone())?;
        let active = super::super::npc_rules::extend(before.clone(), &bindings)?;
        Ok((before, active))
    }

    #[test]
    fn outfit_accepts_exact_main_active_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for hash in [MAIN_OUTFIT_DEFINITION, OUTFIT_BEFORE_SOURCE_ACTIONS] {
            assert_ne!(catalogue.definition_hash(QUEST), Some(hash));
            assert_eq!(
                super::super::npc_rules::legacy_defaults(catalogue, QUEST, &hash),
                Some(&BTreeMap::new())
            );
        }
        Ok(())
    }

    #[test]
    fn sams_backpack_keeps_the_exact_published_definition() -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.sam_s_old_backpack_quest";
        let hash = SAMS_BACKPACK_BEFORE_KROOX_ALIAS;
        assert_ne!(catalogue.definition_hash(quest), Some(hash));
        assert_eq!(
            super::super::npc_rules::legacy_defaults(catalogue, quest, &hash),
            Some(&BTreeMap::new())
        );
        Ok(())
    }

    fn complete_rewards(before: &QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
        let mut document = embedded_document(&[], &[])?;
        assert_eq!(
            document
                .callbacks
                .iter()
                .filter(|callback| callback.quest == QUEST)
                .count(),
            // 114 retained rows, 31 QB rows, nine Hunter callbacks, 14
            // later full-outfit branches. Chondur's four commission callbacks and the
            // Dream Warden commission callback are held.
            169
        );
        document.callbacks.retain(|callback| {
            !later_outfit_reward(callback) && !callback.key.ends_with("-full-outfit")
        });
        document.callbacks = document
            .callbacks
            .into_iter()
            .map(citizen_era_outfit_reward)
            .collect();
        let owned = document
            .callbacks
            .iter()
            .filter(|callback| callback.quest == QUEST)
            .count();
        assert_eq!(owned, 114);
        let participants = document
            .callbacks
            .iter()
            .flat_map(|callback| {
                callback
                    .participants
                    .iter()
                    .enumerate()
                    .filter(|(_, participant)| participant.quest == QUEST)
                    .map(move |(index, _)| participant_key(&callback.key, index))
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(
            participants,
            BTreeSet::from([
                "oteryn:quest-reward/l5-norseman-base/participant/0".into(),
                "oteryn:quest-reward/l5-norseman-first-reward/participant/0".into(),
                "oteryn:quest-reward/l5-norseman-second-reward/participant/0".into(),
                "oteryn:quest-reward/l6-citizen-rook-backpack/participant/0".into(),
                "oteryn:quest-reward/l6-citizen-rook-backpack-start/participant/0".into(),
            ])
        );
        extend_callbacks(
            before.clone(),
            document
                .callbacks
                .into_iter()
                .filter(|callback| {
                    callback.quest == QUEST
                        || callback
                            .participants
                            .iter()
                            .any(|participant| participant.quest == QUEST)
                })
                .collect(),
            document
                .tracks
                .into_iter()
                .filter(|track| !later_outfit_track(&track.key))
                .collect(),
        )
    }

    #[test]
    fn outfit_reward_predecessors_keep_full_pins_defaults_and_active_definitions()
    -> Result<(), String> {
        let (before, mut active) = fixture()?;
        let old_active = active.clone();
        let declared = active
            .npc_legacy
            .get(QUEST)
            .ok_or("captured Outfit")?
            .clone();
        let rewards = complete_rewards(&before)?;
        let full_hash = rewards.definition_hash(QUEST).ok_or("full Outfit")?;
        let full_defaults = rewards
            .tracks
            .values()
            .filter(|track| track.quest == QUEST)
            .map(|track| (track.key.clone(), track.initial))
            .collect::<BTreeMap<_, _>>();
        let hex = |hash: &[u8; 32]| {
            hash.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            hex(&declared.0),
            "8ae9fff068d9af51c1be88777aad3ac82e5c6551314a5ac185b17ce766a6ef1f"
        );
        assert_eq!(
            hex(&full_hash),
            "97baa2233c218843fe0f6064ba4c8d4d79e079ffe1e229a7ffc59afe23042d2f"
        );
        assert_eq!((declared.1.len(), full_defaults.len()), (51, 52));
        assert!(
            declared
                .1
                .iter()
                .all(|(key, value)| full_defaults.get(key) == Some(value))
        );
        let navigator = "oteryn:quest-progress/navigator";
        assert!(!declared.1.contains_key(navigator));
        assert_eq!(full_defaults.get(navigator), Some(&-1));

        retain_outfit_reward_predecessor(before.clone(), &mut active)?;
        assert_eq!(
            active.npc_legacy.get(QUEST),
            Some(&(full_hash, full_defaults.clone()))
        );
        for (hash, defaults) in [(&declared.0, &declared.1), (&full_hash, &full_defaults)] {
            assert_eq!(
                super::super::npc_rules::legacy_defaults(&active, QUEST, hash),
                Some(defaults)
            );
            let mut altered = *hash;
            altered[0] ^= 1;
            assert!(super::super::npc_rules::legacy_defaults(&active, QUEST, &altered).is_none());
            for foreign in [
                "oteryn:quest.the_ice_islands_quest",
                "oteryn:quest.foreign",
                "oteryn:quest.dawnport_quest",
            ] {
                assert!(super::super::npc_rules::legacy_defaults(&active, foreign, hash).is_none());
            }
            // The durable consumers fill only missing rows with these defaults.
            let track = rewards
                .tracks
                .values()
                .find(|track| {
                    track.quest == QUEST
                        && defaults.contains_key(&track.key)
                        && track.initial != track.max
                })
                .ok_or("existing progress track")?;
            let key = &track.key;
            let mut stored = BTreeMap::from([(key.clone(), track.max)]);
            for (key, value) in defaults {
                stored.entry(key.clone()).or_insert(*value);
            }
            assert_eq!(stored.get(key), Some(&track.max));
            assert!(
                defaults
                    .iter()
                    .filter(|(other, _)| *other != key)
                    .all(|(key, value)| stored.get(key) == Some(value))
            );
        }

        let mut without_compatibility = active.clone();
        without_compatibility.npc_legacy = old_active.npc_legacy.clone();
        without_compatibility.predecessors = old_active.predecessors.clone();
        assert_eq!(without_compatibility, old_active);
        assert_eq!(
            active.npc_legacy.keys().collect::<Vec<_>>(),
            old_active.npc_legacy.keys().collect::<Vec<_>>()
        );
        let mut old_other = old_active.npc_legacy.clone();
        let mut new_other = active.npc_legacy.clone();
        old_other.remove(QUEST);
        new_other.remove(QUEST);
        assert_eq!(new_other, old_other);
        let mut old_other = old_active.predecessors.clone();
        let mut new_other = active.predecessors.clone();
        old_other.remove(QUEST);
        new_other.remove(QUEST);
        assert_eq!(new_other, old_other);
        let once = active.clone();
        retain_outfit_reward_predecessor(before, &mut active)?;
        assert_eq!(active, once);
        Ok(())
    }

    #[test]
    fn outfit_reward_predecessor_refuses_foreign_or_incomplete_capture_atomically()
    -> Result<(), String> {
        let (before, active) = fixture()?;
        let declared = active
            .npc_legacy
            .get(QUEST)
            .ok_or("captured Outfit")?
            .clone();
        let mut accepted = active.clone();
        retain_outfit_reward_predecessor(before.clone(), &mut accepted)?;
        for case in 0..7 {
            let mut invalid = active.clone();
            match case {
                0 => {
                    invalid.npc_legacy.remove(QUEST);
                }
                1 => {
                    invalid.npc_legacy.get_mut(QUEST).ok_or("capture")?.0[0] ^= 1;
                }
                2 => {
                    *invalid
                        .npc_legacy
                        .get_mut(QUEST)
                        .ok_or("capture")?
                        .1
                        .values_mut()
                        .next()
                        .ok_or("default")? += 1;
                }
                3 => {
                    let mut defaults = declared.1.clone();
                    defaults.insert("oteryn:quest-progress/navigator".into(), 0);
                    invalid.predecessors.entry(QUEST.into()).or_default().push(
                        super::super::NpcDefinitionPredecessor {
                            hash: declared.0,
                            defaults,
                        },
                    );
                }
                4 => {
                    invalid
                        .npc_legacy
                        .insert(QUEST.into(), accepted.npc_legacy[QUEST].clone());
                }
                5 => {
                    invalid.content_revision = "foreign-content".into();
                }
                _ => {
                    invalid.hashes.insert(QUEST.into(), declared.0);
                }
            }
            let unchanged = invalid.clone();
            assert!(
                retain_outfit_reward_predecessor(before.clone(), &mut invalid).is_err(),
                "case {case}"
            );
            assert_eq!(invalid, unchanged, "case {case}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod daily_tests {
    use super::*;

    #[test]
    fn matchmaker_package_exchanges_the_exact_carried_package() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("ctdaily")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = load_for(loaded.catalogue())?;
        let package = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-reward/bigfoot-daily/unpack-crystal")
            .ok_or("Matchmaker package use")?;
        assert!(package.carried_exchange);
        assert!(package.per_occurrence_mint);
        assert_eq!(
            package.carried_item.as_deref(),
            Some("oteryn:item.tibia.i15802")
        );
        assert_eq!(
            package.take.as_slice(),
            &[ItemAmount {
                item: "oteryn:item.tibia.i15802".into(),
                count: 1,
                fluid_subtype: None
            }]
        );
        assert_eq!(
            package.give.as_ref().map(|reward| reward.item.as_str()),
            Some("oteryn:item.tibia.i15801")
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn jorge_selects_the_first_matching_souvenir_from_the_live_catalogue() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("jorge-source-order")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = offered_for(loaded.catalogue())?;
    for (text, expected) in [
        ("music box or abacus", "oteryn:item.tibia.i19151"),
        ("music box or assassin doll", "oteryn:item.tibia.i28897"),
    ] {
        let mut matches = callbacks.iter().filter(|callback| {
            callback.npc == "oteryn:npc.jorge"
                && callback.topic == 101
                && callback.matches_keyword(text)
        });
        let first = matches.next().ok_or("missing first souvenir match")?;
        assert_eq!(
            first.give.as_ref().map(|reward| reward.item.as_str()),
            Some(expected),
            "{text}"
        );
        let another_match = matches.next().is_some();
        assert!(
            another_match,
            "both souvenir names match the same utterance"
        );
        assert!(
            first.accepts_npc_match(another_match),
            "the first match must win"
        );
    }
    Ok(())
}

#[cfg(test)]
mod battle_mage_source_tests {
    use super::*;

    #[test]
    fn dedoras_reports_increment_permission_and_both_addon_orders_award_exalted()
    -> Result<(), String> {
        let loaded = super::super::loader::load_embedded_quest_state("battle-mage")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = offered_for(loaded.catalogue())?;
        for (keyword, from, to) in [
            ("isle", 3, 4),
            ("fishmen", 7, 8),
            ("asuri", 6, 7),
            ("order", 2, 3),
            ("desert", 8, 9),
            ("museum", 7, 8),
        ] {
            let callback = callbacks
                .iter()
                .find(|c| {
                    c.npc == "oteryn:npc.dedoras" && c.key.ends_with(&format!("report-{keyword}"))
                })
                .ok_or_else(|| format!("missing Dedoras report for {keyword}"))?;
            assert_eq!(callback.keywords, [keyword]);
            assert!(
                callback
                    .storage
                    .iter()
                    .any(|s| s.track.ends_with("/questline")
                        && (s.minimum, s.maximum, s.set) == (from, from, to))
            );
            assert!(
                callback
                    .state_ops
                    .iter()
                    .any(|s| s.track.ends_with("/library_permission")
                        && s.effect
                            == StateMutation::AddAtLeast {
                                value: 1,
                                minimum: 1
                            })
            );
        }
        for (keyword, taken, other) in [("book", 5, "addon2"), ("epaulettes", 20, "addon1")] {
            let exalted = callbacks
                .iter()
                .find(|c| {
                    c.npc == "oteryn:npc.dedoras"
                        && c.keywords.iter().any(|key| key == keyword)
                        && c.achievement.as_deref()
                            == Some("oteryn:achievement/exalted_battle_mage")
                })
                .ok_or_else(|| format!("missing exalted grant for {keyword}"))?;
            assert!(
                exalted
                    .requires
                    .iter()
                    .any(|r| r.track.ends_with(other) && (r.minimum, r.maximum) == (1, 1))
            );
            assert_eq!(exalted.take[0].count, taken);
            assert_eq!(exalted.inventory[0].minimum, u32::from(taken));
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn too_hot_intake_and_white_gem_require_earned_crypt_progress() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let find = |suffix| {
        callbacks
            .iter()
            .find(|row| row.key.strip_prefix("oteryn:quest-reward/too-hot-") == Some(suffix))
            .ok_or_else(|| format!("missing Too Hot callback {suffix}"))
    };
    let request = find("investigation")?;
    let mut tracks = BTreeMap::new();
    assert_eq!(request.npc, "oteryn:npc.gnomystery");
    assert_eq!(request.keywords, ["yes"]);
    assert!(
        request
            .requires
            .iter()
            .any(|guard| !guard.holds(catalogue, &tracks))
    );
    tracks.insert(
        "oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line_complete".into(),
        2,
    );
    assert!(
        request
            .requires
            .iter()
            .all(|guard| guard.holds(catalogue, &tracks))
    );

    let commission = find("repair-commission")?;
    assert_eq!(commission.npc, "oteryn:npc.brodraem_orcbeard");
    assert_eq!(commission.storage[0].minimum, 1);
    let report = find("repair-report")?;
    assert_eq!(report.npc, commission.npc);
    assert_eq!(report.storage[0].minimum, 2);
    for (track, count) in [
        ("oteryn:quest-progress/too-hot/sarcophagus-total", 5),
        ("oteryn:quest-progress/m07/too_hot/columns_repaired", 3),
        ("oteryn:quest-progress/too-hot/marble-total", 4),
    ] {
        let guard = report
            .requires
            .iter()
            .find(|guard| guard.track == track)
            .ok_or(track)?;
        tracks.insert(track.into(), count - 1);
        assert!(!guard.holds(catalogue, &tracks));
        tracks.insert(track.into(), count);
        assert!(guard.holds(catalogue, &tracks));
    }
    assert_eq!(
        report
            .give
            .as_ref()
            .map(|reward| (reward.item.as_str(), reward.count)),
        Some(("oteryn:item.tibia.i32769", 1))
    );
    assert!(!report.completes);
    Ok(())
}

#[cfg(test)]
#[test]
fn unnatural_selection_materials_and_crystal_lead_to_firewater() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let prefix = "oteryn:quest-progress/quest/u8_54/unnatural_selection/";
    let questline = format!("{prefix}questline");
    let mut tracks = BTreeMap::from([(questline.clone(), 7)]);
    let report = catalogue
        .transition("oteryn:quest-reward/unnatural-selection/crystal-report")
        .ok_or("Fasuon report")?;

    for (step, stage, mission, progress) in [
        ("sacrifice-start", 8, "mission04", 1),
        ("sacrifice-return", 9, "mission04", 2),
        ("crystal-start", 10, "mission05", 1),
        ("ray-of-light", 11, "mission05", 2),
        ("crystal-report", 12, "mission05", 3),
        ("firewater-handoff", 13, "mission06", 1),
    ] {
        let key = if step == "ray-of-light" {
            assert_eq!(
                catalogue.evaluate(report, &tracks, 0),
                Err(super::QuestRefusal::StageMismatch)
            );
            "oteryn:quest-callback/unnatural-selection-ray-of-light".to_owned()
        } else {
            let key = format!("oteryn:quest-reward/unnatural-selection/{step}");
            let row = callbacks.iter().find(|row| row.key == key).ok_or(&key)?;
            assert_eq!(row.npc, "oteryn:npc.ulala");
            if step == "sacrifice-return" {
                assert_eq!(
                    row.take
                        .iter()
                        .map(|item| (item.item.as_str(), item.count))
                        .collect::<Vec<_>>(),
                    [
                        ("oteryn:item.tibia.i10196", 5),
                        ("oteryn:item.tibia.i5878", 5),
                        ("oteryn:item.tibia.i5876", 5),
                    ]
                );
                assert!(!row.failure_reply.is_empty());
            }
            key
        };
        let transition = catalogue.transition(&key).ok_or(&key)?;
        for change in catalogue
            .evaluate(transition, &tracks, 0)
            .map_err(|error| format!("{error:?}"))?
        {
            tracks.insert(change.track, change.after);
        }
        assert_eq!(tracks.get(&questline), Some(&stage));
        assert_eq!(tracks.get(&format!("{prefix}{mission}")), Some(&progress));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn firewater_typed_hand_in_is_admitted() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let callback = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/unnatural-selection/firewater-return")
        .ok_or("Firewater Burn hand-in")?;
    assert_eq!(callback.take.len(), 1);
    assert_eq!(callback.take[0].fluid_subtype, Some(3));
    assert!(callback.completes);
    let crest = callback.give.as_ref().ok_or("Firewater Tribal Crest")?;
    assert_eq!(
        (crest.item.as_str(), crest.count),
        ("oteryn:item.tibia.i10198", 1)
    );
    let exchange = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/l1-warmaster-tribal")
        .ok_or("Cael Tribal Crest exchange")?;
    assert_eq!(exchange.npc, "oteryn:npc.cael");
    let [debit] = exchange.take.as_slice() else {
        return Err("expected one Tribal Crest debit".into());
    };
    assert_eq!((&debit.item, debit.count), (&crest.item, crest.count));
    let addon = exchange.outfit.as_ref().ok_or("Warmaster addon")?;
    assert_eq!(
        (addon.outfit.as_str(), addon.addons),
        ("oteryn:outfit.warmaster", 2)
    );
    let mut invalid = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../content/quests/npc-callbacks/unnatural-selection-journey.json"
    ))
    .map_err(|error| error.to_string())?;
    let rows = invalid["callbacks"].as_array_mut().ok_or("callback rows")?;
    let row = rows
        .iter_mut()
        .find(|row| row["key"] == callback.key)
        .ok_or("Firewater row")?;
    row["take"][0]["count"] = 2.into();
    assert!(parse(&invalid.to_string()).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn foolish_wine_hand_in_takes_exactly_the_donor_vials() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = load_for(loaded.catalogue())?;
    let callback = callbacks
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/foolish-stage-07")
        .ok_or("Foolish wine hand-in")?;
    assert_eq!(callback.take.len(), 1);
    assert_eq!(
        (callback.take[0].count, callback.take[0].fluid_subtype),
        (18, Some(2))
    );
    let document = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../content/quests/npc-callbacks/what-a-foolish-quest.json"
    ))
    .map_err(|error| error.to_string())?;
    for (field, value) in [
        ("count", serde_json::json!(17)),
        ("fluid_subtype", serde_json::json!(3)),
        ("item", serde_json::json!("oteryn:item.tibia.i2875")),
    ] {
        let mut invalid = document.clone();
        let rows = invalid["callbacks"].as_array_mut().ok_or("callback rows")?;
        let row = rows
            .iter_mut()
            .find(|row| row["key"] == callback.key)
            .ok_or("Foolish row")?;
        row["take"][0][field] = value;
        assert!(parse(&invalid.to_string()).is_err(), "{field}");
    }
    Ok(())
}

#[cfg(test)]
mod raid_reset_tests {
    use super::*;

    #[test]
    fn q115_base_outfit_requires_defeat_and_a_later_reset() -> Result<(), String> {
        for (defeat, reset, eligible) in [
            (None, 7, false),
            (Some(7), 6, false),
            (Some(7), 7, false),
            (Some(7), 8, true),
            (Some(7), 9, true),
        ] {
            assert_eq!(RaidResetRequirement::holds(defeat, reset), eligible);
        }
        let lowered = super::super::loader::load_embedded_quest_state("q115-test")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = offered_for(lowered.catalogue())?;
        let base = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/q115-dream-warden-base")
            .ok_or("base outfit callback")?;
        assert_eq!(base.requires.len(), 4);
        assert_eq!(
            base.requires_raid_reset
                .as_ref()
                .map(|gate| gate.raid_key.as_str()),
            Some("raid:roshamuul.gaz_haragoth_opening")
        );
        assert_eq!(base.outfit.as_ref().map(|outfit| outfit.addons), Some(0));
        for part in ["mask", "claw"] {
            let key = format!("oteryn:quest-reward/l8-dream-warden-{part}");
            let addon = callbacks.iter().find(|row| row.key == key).ok_or(key)?;
            assert!(addon.addon_only);
            assert_eq!(addon.requires_outfits, ["oteryn:outfit.dream_warden"]);
        }
        Ok(())
    }
}

#[cfg(test)]
mod swamp_fever_tests {
    use super::*;

    #[test]
    fn swamp_fever_native_donation_and_personal_exchange_load_independently() -> Result<(), String>
    {
        let callbacks = load()?;
        let donation = callbacks
            .iter()
            .find(|row| row.world_contribution.as_deref() == Some("swamp_fever"))
            .ok_or("missing Swamp Fever donation")?;
        let exchange = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/l9-afflicted-pouch")
            .ok_or("missing Ottokar's exchange")?;
        assert!(donation.repeatable);
        assert_eq!(donation.npc, exchange.npc);
        assert_ne!(donation.topic, exchange.topic);
        assert_eq!(donation.take, exchange.take);
        assert!(donation.give.is_none());
        assert!(exchange.world_contribution.is_none());
        let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        assert!(lowered.catalogue().transition(&donation.key).is_some());
        Ok(())
    }
}
