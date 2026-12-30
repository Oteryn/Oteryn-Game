//! Bounded NPC exchanges composed by the fenced quest writer, never by dialogue text.
use super::world_callbacks::Storage;
use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::borrow::Borrow;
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
mod clock_refresh;
#[cfg(test)]
mod clock_refresh_tests;
mod colours_peer;
mod corpse;
mod experience;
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

use super::native_facts::{Reader, facts, record, rows, same_key};
use super::rule_bindings::REWARDS;

#[derive(Clone, Copy)]
struct FluidHandIn {
    key: &'static str,
    item: &'static str,
    count: u16,
    fluid: u8,
}

const fn read_fluids(reader: &mut Reader) -> FluidHandIn {
    record!(
        reader,
        FluidHandIn {
            key: text,
            item: text,
            count: u16,
            fluid: u8
        }
    )
}

// Crystal 201189f8 data-global/npc/bozo.lua:159 and data-global/npc/lazaran.lua:153.
const FLUID_HAND_INS: [FluidHandIn; 3] = rows!(
    "../../../../../content/quests/native-facts/reward-fluids.json",
    3,
    read_fluids,
    |a, b| same_key(a.key, b.key)
);

#[derive(Clone, Copy)]
struct SpikeCommission {
    accept: &'static str,
    reported_at: &'static str,
}

const fn read_spike(reader: &mut Reader) -> SpikeCommission {
    record!(
        reader,
        SpikeCommission {
            accept: text,
            reported_at: text
        }
    )
}

const SPIKE_COMMISSIONS: [SpikeCommission; 3] = rows!(
    "../../../../../content/quests/native-facts/reward-spike.json",
    3,
    read_spike,
    |a, b| same_key(a.accept, b.accept) || same_key(a.reported_at, b.reported_at)
);

#[derive(Clone, Copy)]
struct Recovery {
    suffix: &'static str,
    item: &'static str,
}

const fn read_recoveries(reader: &mut Reader) -> Recovery {
    record!(
        reader,
        Recovery {
            suffix: text,
            item: text
        }
    )
}

const RECOVERIES: [Recovery; 11] = rows!(
    "../../../../../content/quests/native-facts/reward-recoveries.json",
    11,
    read_recoveries,
    |a, b| same_key(a.suffix, b.suffix)
);

super::native_facts::objects::facts!("reward-callbacks.json",
    gnomadness_ripptor: &'static str => text,
    commission_seconds: i64 => i64,
    jorge: &'static str => text,
    exchange_topic: u16 => u16,
    token_topic: u16 => u16,
    exchange_prefix: &'static str => text,
    token_prefix: &'static str => text,
    recovery_prefix: &'static str => text,
    twenty_miles: &'static str => text,
    guardian: &'static str => text,
    recovery_count: u16 => u16,
    recovery_stage: &'static str => text,
    replacement_increment: i64 => i64,
    replacements: &'static str => text,
    shadows: &'static str => text,
    shadows_prefix: &'static str => text,
    dispenser: &'static str => text,
    shadows_door: &'static str => text,
    firewater_prefix: &'static str => text,
    unnatural_selection: &'static str => text,
    golden_outfits: &'static str => text,
    golden_npcs: [&'static str; 2] => texts,
    roots_report: &'static str => text,
    outfit_quest: &'static str => text,
    tibia_tales: &'static str => text,
    arito: &'static str => text,
    friends_and_traders: &'static str => text,
    cyclops_rewards: [&'static str; 3] => texts,
    dream_track_prefix: &'static str => text,
    commission_prefix: &'static str => text,
    warden_prefix: &'static str => text,
    roshamuul: &'static str => text,
    superseded_arito: [&'static str; 2] => texts,
    phantom_army: [&'static str; 2] => texts,
    authored_slug: &'static str => text,
    old_slug: &'static str => text,
    odours: &'static str => text,
    chosen_verses: &'static str => text,
    source_verses: &'static str => text,
    chosen_tracks: [&'static str; 4] => texts,
    source_tracks: [&'static str; 4] => texts,
    verse_complete: i64 => i64,
    elane_sale: &'static str => text,
    elane_addon: &'static str => text,
    legacy_elane_sale: &'static str => text,
    legacy_elane_addon: &'static str => text,
    parcel_prefix: &'static str => text,
    parcel_greeting: &'static str => text,
    gnome_trooper: &'static str => text,
    parcel_progress: &'static str => text,
    parcel_start: i64 => i64,
    parcel_end: i64 => i64,
    dust_hand_in: &'static str => text,
    dust_collect: &'static str => text,
    dust_start: i64 => i64,
    dust_required: u16 => u16,
    gnomadness: &'static str => text,
    ripptor_mount: &'static str => text,
    rashid: &'static str => text,
    coins: [&'static str; 3] => texts,
    world_change_prefix: &'static str => text,
    makeshift_quest: &'static str => text,
    qualification: &'static str => text,
    base_use: &'static str => text,
    final_use: &'static str => text,
    makeshift_initial: i64 => i64,
    makeshift_base_max: i64 => i64,
    makeshift_base_stage: i64 => i64,
    makeshift_final_stage: i64 => i64,
    qb_prefixes: [&'static str; 3] => texts,
    later_outfit_rewards: [&'static str; 11] => texts,
    quest_prefix: &'static str => text,
    progress_prefix: &'static str => text,
    reward_prefix: &'static str => text,
    npc_prefix: &'static str => text,
    full_outfit_suffix: &'static str => text,
);

pub const PROVENANCE: &str = "crystal-9f5a72c-quest-rewards-v1";
pub const GNOMADNESS_RIPPTOR: &str = FACTS.gnomadness_ripptor;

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
        self.key.starts_with(REWARDS.stack_prefix)
    }
}

pub fn is_sinatuki_fish(key: &str) -> bool {
    key == REWARDS.trout || key == REWARDS.perch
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
    #[serde(default, skip_serializing_if = "is_false")]
    pub completes: bool,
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
    LookType(u32),
    Fire,
    Outfit(u32),
    Drunk,
    Poison,
}

pub use super::map_marks::{MapMarkKind as QuestMapMarkIcon, QuestMapMark};

/// Longest side of a self-target area: one dungeon floor, never the whole map.
const MAX_SELF_TARGET_SPAN: u16 = 255;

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
            && self.maximum.x - self.minimum.x <= MAX_SELF_TARGET_SPAN
            && self.maximum.y - self.minimum.y <= MAX_SELF_TARGET_SPAN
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_map_marks: Vec<QuestMapMark>,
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
    /// Leave a shared dialogue keyword to the NPC outside this reward stage.
    #[serde(default, skip_serializing_if = "is_false")]
    pub eligible_only: bool,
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
    /// How the captured creature goes. It earns no reply: its own line is the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driven_out: Option<DrivenOut>,
    /// Sample the exact original fresh Ground corpse instead of a live creature.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fresh_corpse: bool,
    /// Additional original species for the same fresh-corpse action and receipt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fresh_corpse_alternates: Vec<String>,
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
    #[serde(default, skip_serializing_if = "is_false")]
    pub random_assignment: bool,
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
    /// The ordinary bundle and every alternative are equally likely; each chance is one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub uniform_rewards: bool,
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
    /// Exchange all carried units at the authored rate, splitting output into bounded stacks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange_all_stack_size: Option<std::num::NonZeroU16>,
    pub achievement: Option<String>,
    /// Award the achievement when this hand-in completes the account-owned pair.
    #[serde(default, skip_serializing_if = "is_false")]
    pub achievement_requires_full_outfit: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub achievement_progress: Vec<AchievementProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experience: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub experience_per_level: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub magic_effects: Vec<super::npc_magic::Cue>,
    /// An explicit silent topic transition where only the player's words are known.
    #[serde(default, skip_serializing_if = "is_false")]
    pub silent: bool,
    pub reply: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failure_reply: Vec<String>,
    /// Source-authored dialogue topic after a definitive refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_topic: Option<u16>,
    pub sources: Vec<String>,
}

/// The longest line that a creature says as it goes.
const CREATURE_LINE_BYTES: usize = 255;

/// Crystal `target:say(...)` and `target:remove()` of an item used on a monster.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DrivenOut {
    /// Deliver the removal line only to the user of the tool.
    #[serde(default, skip_serializing_if = "is_false")]
    pub private: bool,
    /// Said aloud by the creature unless the tool sends a private message.
    pub says: String,
    /// The creature may serve a monster.
    #[serde(default, skip_serializing_if = "is_false")]
    pub summoned: bool,
}

impl DrivenOut {
    fn valid(&self) -> bool {
        !self.says.is_empty()
            && self.says.len() <= CREATURE_LINE_BYTES
            && !self.says.chars().any(char::is_control)
    }
}

/// Crystal stores a deadline and refuses while deadline >= now. Native
/// commissions store the last report time instead.
pub fn spike_commission_wait(
    accept: &str,
    tracks: &std::collections::BTreeMap<String, i64>,
    now: i64,
) -> Option<i64> {
    let commission = SPIKE_COMMISSIONS.iter().find(|row| row.accept == accept)?;
    let reported = *tracks.get(commission.reported_at)?;
    let remaining = reported
        .saturating_add(FACTS.commission_seconds)
        .saturating_sub(now);
    (reported > 0 && remaining >= 0).then_some(remaining)
}

/// Markwin's bodyguards stand on every cell around him (Crystal markwin.lua:55-63).
const MAX_GREETING_ENCOUNTER: usize = 9;

impl RewardCallback {
    pub fn prerequisite_tracks(&self) -> impl Iterator<Item = &str> {
        self.requires.iter().map(|gate| gate.track.as_str())
    }

    pub fn meets_track_requirements(
        &self,
        catalogue: &QuestStateCatalogue,
        stored: &BTreeMap<String, i64>,
    ) -> bool {
        self.requires
            .iter()
            .all(|gate| gate.holds(catalogue, stored))
    }

    /// How many draws select a bundle: one for each bundle, or a percentile.
    pub fn reward_draws(&self) -> usize {
        if self.uniform_rewards {
            self.weighted_rewards.len() + 1
        } else {
            100
        }
    }

    /// Select the entire bundle using a zero-based percentile. The ordinary
    /// bundle comes first, followed by the alternatives in authored order.
    pub fn reward_for_percentile(&self, percentile: u8) -> Option<&ItemReward> {
        if self.uniform_rewards {
            return match usize::from(percentile).checked_sub(1) {
                None => self.give.as_ref(),
                Some(index) => self.weighted_rewards.get(index).map(|entry| &entry.reward),
            };
        }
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

    /// A kept tool takes something from an authored corpse and leaves the corpse as it is.
    fn harvests_corpse(&self) -> bool {
        self.corpse_target
            .as_ref()
            .is_some_and(|target| target.transform.is_none() && !target.advance_decay)
            && self.take.is_empty()
    }

    fn valid_weighted_rewards(&self) -> bool {
        (self.weighted_rewards.is_empty() && !self.uniform_rewards)
            || (self.give.is_some()
                && self.world_claim.is_none()
                && (self.carried_item.is_none() || self.carried_exchange || self.harvests_corpse())
                && self.counter.is_none()
                && if self.uniform_rewards {
                    (1..=15).contains(&self.weighted_rewards.len())
                        && self.weighted_rewards.iter().all(|entry| entry.chance == 1)
                } else {
                    self.weighted_rewards.len() <= 8
                }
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
            || (self.npc == FACTS.jorge
                && ((self.topic == FACTS.exchange_topic
                    && self.key.starts_with(FACTS.exchange_prefix))
                    || (self.topic == FACTS.token_topic
                        && self.give.is_some()
                        && self.key.starts_with(FACTS.token_prefix))))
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
            .filter(|key| key.starts_with(FACTS.npc_prefix))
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
                    // Two items that break each other give only progress.
                    && (self.give.is_some() || self.storage.iter().any(|state| !state.preserve))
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
                    && (self.give.is_none()
                        || self.creature_target.is_some()
                        || self.self_target.is_some()))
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
        let suffix = self.key.strip_prefix(FACTS.recovery_prefix)?;
        let item = RECOVERIES.iter().find(|row| row.suffix == suffix)?.item;
        (self.quest == FACTS.twenty_miles
            && self.npc == FACTS.guardian
            && self.per_occurrence_mint
            && self.take.is_empty()
            && self.give.as_ref().is_some_and(|reward| {
                reward.item == item
                    && reward.count == FACTS.recovery_count
                    && reward.contents.is_empty()
                    && reward.additional.is_empty()
            })
            && matches!(self.storage.as_slice(), [stage] if
                stage.track == FACTS.recovery_stage && stage.preserve)
            && matches!(self.state_ops.as_slice(), [StateOperation {
                track, from: StateCondition::Any, effect: StateMutation::Add { value },
            }] if *value == FACTS.replacement_increment && track == FACTS.replacements))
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
            "msg_contains": self.msg_contains, "topic": self.topic, "next_topic": self.next_topic, "storage": self.storage,
            "silent": self.silent,
            "requires": self.requires, "requires_premium": self.requires_premium,
            "inventory": self.inventory,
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
    const QUEST: &str = FACTS.shadows;
    let document: Document = serde_json::from_str(SHADOWS_OF_YALAHAR).map_err(|e| e.to_string())?;
    let mut additions = BTreeSet::new();
    for callback in &document.callbacks {
        additions.insert(reward_rule_key(callback)?);
        additions.insert(callback.key.clone());
    }
    let map_callbacks = super::world_callbacks::load()?;
    for callback in map_callbacks
        .iter()
        .filter(|c| c.key.starts_with(FACTS.shadows_prefix))
    {
        additions.insert(callback.key.clone());
        if callback.item_reward().is_some() {
            additions.insert(super::world_callbacks::value_marker_key(callback)?);
        }
    }
    let mut tracks = catalogue.tracks.clone();
    tracks.remove(FACTS.dispenser);
    tracks.remove(FACTS.shadows_door);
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
    include_str!("../../../../../content/quests/npc-callbacks/alliance-tasks.json"),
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
    include_str!("../../../../../content/quests/npc-callbacks/oramond-survey.json"),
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
    include_str!("../../../../../content/quests/npc-callbacks/repenters.json"),
    include_str!("../../../../../content/quests/npc-callbacks/rift-runner.json"),
    include_str!("../../../../../content/quests/npc-callbacks/ripptor.json"),
    include_str!("../../../../../content/quests/npc-callbacks/rookgaard-exchanges.json"),
    include_str!("../../../../../content/quests/npc-callbacks/rotten-blood.json"),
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
    const FIREWATER: &str = FACTS.firewater_prefix;
    let quest = FACTS.unnatural_selection;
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
    let quest = FACTS.golden_outfits;
    let mut previous = catalogue.transitions.clone();
    for callback in parse(QUESTPC7_PROGRAMMES)?.into_iter().filter(|callback| {
        callback.quest == quest && FACTS.golden_npcs.contains(&callback.npc.as_str())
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
        .find(|callback| callback.key == FACTS.roots_report)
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
    retain_additive_reward_predecessor(catalogue, FACTS.outfit_quest, parse(WARRIOR_COMPLETIONS)?)
}

/// Arito adds two transitions to the existing shared Tibia Tales state.
pub(super) fn retain_arito_reward_predecessor(
    catalogue: &mut QuestStateCatalogue,
) -> Result<(), String> {
    retain_additive_reward_predecessor(
        catalogue,
        FACTS.tibia_tales,
        parse(NOMADS_LAND)?
            .into_iter()
            .filter(|row| row.npc == FACTS.arito),
    )
}

pub(super) fn retain_additive_reward_predecessor(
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
    const QUEST: &str = FACTS.friends_and_traders;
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
    for key in FACTS.cyclops_rewards {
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
    const TRACK: &str = FACTS.dream_track_prefix;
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
            callback.key.starts_with(FACTS.commission_prefix)
                || callback.key.starts_with(FACTS.warden_prefix)
        })
    {
        let Some(mut marker) = previous.remove(&reward_rule_key(callback)?) else {
            continue;
        };
        if callback.key.starts_with(FACTS.warden_prefix) {
            let mut prior = callback.clone();
            prior.addon_only = false;
            marker.key = reward_rule_key(&prior)?;
            previous.insert(marker.key.clone(), marker);
        }
    }
    let mut tracks = catalogue.tracks.clone();
    tracks.retain(|key, _| !key.starts_with(TRACK));
    for quest in [FACTS.outfit_quest, FACTS.roshamuul] {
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
    Ok(offered_rows(catalogue)?.into_iter().cloned().collect())
}

/// The borrowed rows of [`offered_for`], in the same order, for the play paths.
pub fn offered_rows(catalogue: &QuestStateCatalogue) -> Result<Vec<&RewardCallback>, String> {
    // A replacement can retire a source offer only in a catalogue that admits it.
    let mut callbacks: Vec<_> = resolved_callbacks(catalogue)?
        .iter()
        .filter(|callback| {
            callback.blessing_purchase.is_none()
                && catalogue.transition(&callback.key).is_some()
                // The placed Guardian dialogue selects its own hand-in after all three orbs.
                && callback.key != super::fire_feathered_native::CLAIM
                && !phantom_army_source_only(&callback.key)
                && !superseded_arito_offer(&callback.key)
                && super::authored_bindings::personal_event_offered(callback)
        })
        .collect();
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
    FACTS.superseded_arito.contains(&key)
}

// Battlefield settlement is still held. The chosen saved-state report is the
// sole executable reward owner, including for characters already at stage 20.
pub(super) fn phantom_army_source_only(key: &str) -> bool {
    FACTS.phantom_army.contains(&key)
}

/// Select one carried-use programme before evaluating its writable guards.
/// The complete callback catalogue still owns replay for either programme.
pub fn fresh_carried_source(
    callback: &RewardCallback,
    catalogue: &QuestStateCatalogue,
    tracks: &BTreeMap<String, i64>,
) -> bool {
    const AUTHORED_SLUG: &str = FACTS.authored_slug;
    const OLD_SLUG: &str = FACTS.old_slug;
    const ODOURS: &str = FACTS.odours;
    if callback.key == OLD_SLUG {
        return catalogue.transition(AUTHORED_SLUG).is_none()
            || tracks.get(ODOURS).is_none_or(|value| *value < 0);
    }
    const CHOSEN_VERSES: &str = FACTS.chosen_verses;
    const SOURCE_VERSES: &str = FACTS.source_verses;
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
    let has_progress = |track: &&str| tracks.get(*track) == Some(&FACTS.verse_complete);
    let chosen_progress = FACTS.chosen_tracks.iter().any(has_progress);
    let source_progress = FACTS.source_tracks.iter().any(has_progress);
    chosen.is_some() == (chosen_progress || !source_progress)
}

fn retain_offered_callbacks<T: Borrow<RewardCallback>>(callbacks: &mut Vec<T>) {
    // Elane's common sale handles free accounts and completed outfits. Keep the
    // earlier free-only transition available to replay its durable receipts.
    let elane_sale = callbacks.iter().any(|callback| {
        let callback: &RewardCallback = callback.borrow();
        callback.key == FACTS.elane_sale
    });
    let elane_addon = callbacks.iter().any(|callback| {
        let callback: &RewardCallback = callback.borrow();
        callback.key == FACTS.elane_addon
    });
    callbacks.retain(|callback| {
        let callback: &RewardCallback = callback.borrow();
        // Historical Sinatuki exchanges still resolve for receipt recovery.
        !sinatuki::historical(callback)
            && super::authored_bindings::personal_event_offered(callback)
            && (!elane_sale || callback.key != FACTS.legacy_elane_sale)
            && (!elane_addon || callback.key != FACTS.legacy_elane_addon)
    });
}

pub const PARCEL_TRACK_PREFIX: &str = FACTS.parcel_prefix;
pub const PARCEL_GREETING: &str = FACTS.parcel_greeting;

static CALLBACK_DOCUMENT: OnceLock<Result<Document, String>> = OnceLock::new();

pub fn parcel_outpost(x: i32, y: i32, floor: i16) -> Option<&'static str> {
    let rows = embedded_callbacks().ok()?;
    let row = rows.iter().find(|row| {
        row.npc == FACTS.gnome_trooper
            && row
                .npc_area
                .as_ref()
                .is_some_and(|area| area.contains(x, y, floor))
    })?;
    Some(&row.storage.first()?.track)
}

pub fn accepts_parcel(site: &str, tracks: &BTreeMap<String, i64>) -> bool {
    (FACTS.parcel_start..=FACTS.parcel_end)
        .contains(tracks.get(FACTS.parcel_progress).unwrap_or(&0))
        && tracks.get(site).copied().unwrap_or(0) == 0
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

/// Whether a quest reads the remains of this Creature by its species. The corpse of
/// a Creature outside the Bestiary records its species only when a quest asks for it.
pub fn reads_corpse_of(creature: &str) -> bool {
    embedded_callbacks().is_ok_and(|callbacks| {
        callbacks.iter().any(|callback| {
            (callback.fresh_corpse || callback.corpse_target.is_some())
                && (callback.creature_target.as_deref() == Some(creature)
                    || callback
                        .fresh_corpse_alternates
                        .iter()
                        .any(|race| race == creature))
        })
    })
}

/// The authored reward callbacks, borrowed: play paths do not copy the list.
pub fn embedded_callbacks() -> Result<&'static [RewardCallback], String> {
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
        max: i64::from(REWARDS.first),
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
    const HAND_IN: &str = FACTS.dust_hand_in;
    const COLLECT: &str = FACTS.dust_collect;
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
        || dust.minimum != FACTS.dust_start
        || dust.maximum != FACTS.dust_start
        || dust.set != i64::from(payment.count) + FACTS.dust_start
        || !(1..=FACTS.dust_required).contains(&payment.count)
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
                equipped_head: false,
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
    let remaining = FACTS.dust_start + i64::from(FACTS.dust_required) - saved;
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
            && (c.npc != FACTS.gnomadness
                || c.mount.as_deref() != Some(FACTS.ripptor_mount)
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
            || (c.exchange_all_stack_size.is_some()
                && (!c.exact_take
                    || !matches!(&c.take[..], [input] if input.count == 1 && input.fluid_subtype.is_none())
                    || !c.give.as_ref().is_some_and(|g| {
                        g.count > 0
                            && g.contents.is_empty()
                            && g.additional.is_empty()
                            && g.backpack_outputs.is_empty()
                            && g.key_number.is_none()
                            && g.text.is_none()
                    })))
            || (c.experience_per_level && c.experience.is_none())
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
                || (c.map_mark.is_some() && c.key.len() + "/mark-1".len() > 128)
                || (!purchase.additional_map_marks.is_empty() && c.map_mark.is_none())
                || purchase.additional_map_marks.len() >= super::map_marks::MAX_NPC_RULE_MAP_MARKS
                || purchase.additional_map_marks.iter().any(|mark| !mark.valid())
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
        if (c.weekday.is_some() && c.npc != FACTS.rashid)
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
            || !(slug(&c.key, FACTS.reward_prefix, b"_/-", 128)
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
                    || c.give.as_ref().is_some_and(|give| {
                        give.count != 1 || !give.contents.is_empty() || !give.additional.is_empty()
                    })
            })
            || (!c.greeting_encounter.is_empty()
                && (c.greeting_encounter.len() > MAX_GREETING_ENCOUNTER
                    || c.greeting_encounter
                        .iter()
                        .any(|key| !slug(key, "oteryn:creature.", b"_", 160))
                    || c.world_claim.is_some()
                    || c.carried_item.is_some()
                    || c.dice_outcome.is_some()
                    || c.next_topic != 0
                    || !(c.topic == 0 && c.keywords.iter().all(|word| matches!(word.as_str(), "hi" | "hello" | "hail"))
                        || c.topic != 0 && c.keywords == ["yes"] && !c.take.is_empty() && !c.repeatable)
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
            || (!c.fresh_corpse_alternates.is_empty()
                && (!c.fresh_corpse
                    || c.npc_tool_target().is_some()
                    || c.fresh_corpse_alternates.len() > 4
                    || c.fresh_corpse_alternates.iter().enumerate().any(|(i, race)| {
                        !slug(race, "oteryn:creature.", b"_", 160)
                            || Some(race) == c.creature_target.as_ref()
                            || c.fresh_corpse_alternates[..i].contains(race)
                    })))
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
            || c.driven_out
                .as_ref()
                .is_some_and(|out| !c.capture_creature || !out.valid())
            || (c.driven_out.is_none()
                && c.magic_effects
                    .iter()
                    .any(|cue| cue.target == super::npc_magic::Target::Creature))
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
                            || super::world_contributions::ship_coal(c).is_some()))
                    || clock_refresh::refreshes(c))
                    || c.outfit.is_some()
                    || !c.outfits.is_empty()
                    || c.achievement.is_some()
                    || c.completes
                    || !(c.state_ops.is_empty()
                        || clock_refresh::refreshes(c)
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
                None => !slug(&c.npc, FACTS.npc_prefix, b"_", 128),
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
            || c.magic_effects.iter().any(|cue| !cue.valid())
            || c.magic_effects.iter().filter(|cue| cue.damage.is_some()).count() > 1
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
                .any(|key| {
                    if key == &c.quest {
                        // A repeatable exchange may require a prior victory, never grant it.
                        !c.repeatable || c.completes || !c.is_paid_exchange()
                    } else {
                        !slug(key, FACTS.quest_prefix, b"._", 128)
                    }
                })
            || (c.achievement_requires_full_outfit
                && (c.achievement.is_none()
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
                !slug(&counter.track, FACTS.progress_prefix, b"._/:-", 256)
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
                    || c.take.iter().any(|item| FACTS.coins.contains(&item.item.as_str()))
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
                            || !FLUID_HAND_INS.iter().any(|row| {
                                row.key == c.key && row.item == s.item && row.count == s.count && row.fluid == subtype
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
                        && !clock_refresh::refreshes(c)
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
            || (c.silent && (!c.reply.is_empty() || c.topic == 0 || c.storage.is_empty()))
            || (!c.silent && c.reply.is_empty() && c.weighted_exchange.is_none() && c.driven_out.is_none())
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
        && !callback.key.starts_with(FACTS.world_change_prefix)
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
        .filter(|_| callback.per_occurrence_mint || !callback.state_ops.is_empty())
    {
        // Each receipt with state operations validates its changed tracks against the exact source plan.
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
    let legacy = if let Some(size) = callback.exchange_all_stack_size {
        serde_json::to_vec(&("oteryn:quest-exchange-all-v1", legacy, size))
            .map_err(|e| e.to_string())?
    } else {
        legacy
    };
    let legacy = if callback.experience_per_level {
        serde_json::to_vec(&("oteryn:quest-experience-per-level-v1", legacy))
            .map_err(|e| e.to_string())?
    } else {
        legacy
    };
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
    let current = if callback.uniform_rewards {
        serde_json::to_vec(&("oteryn:quest-reward-uniform-v1", current))
            .map_err(|error| error.to_string())?
    } else {
        current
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
#[cfg(test)]
const MAIN_OUTFIT_DEFINITION: [u8; 32] = [
    0xf0, 0x3f, 0xaa, 0x35, 0xab, 0xd9, 0xaf, 0x89, 0xc2, 0x81, 0xd3, 0xb4, 0xf7, 0xdb, 0x2d, 0xd5,
    0x69, 0xae, 0x32, 0xea, 0xdd, 0x91, 0x87, 0x72, 0x7e, 0x78, 0x82, 0xe4, 0xc9, 0x0e, 0x3c, 0xcf,
];

// Active Outfit definition captured by quest_definition_hashes at 3e0991642.
#[cfg(test)]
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
// Active Sam's Old Backpack definition captured by quest_definition_hashes at 3e0991642.
#[cfg(test)]
const SAMS_BACKPACK_BEFORE_KROOX_ALIAS: [u8; 32] = super::published_quest_pins::hash(
    b"e618fcebed1f65d871a0228c3f508c8fa74abae80f6c162585dda4dcff2e0364",
);

pub const MAKESHIFT_QUEST: &str = FACTS.makeshift_quest;
pub const MAKESHIFT_QUALIFICATION: &str = FACTS.qualification;
pub const MAKESHIFT_BASE_USE: &str = FACTS.base_use;
pub const MAKESHIFT_FINAL_USE: &str = FACTS.final_use;

/// The base use admits qualification 0 on purpose: using the tradeable plan for a makeshift
/// armour (i27655) grants the outfit by itself, with no NPC step before it, so the first use
/// both starts the quest and sets the outfit stage.
pub fn makeshift_item_transition(key: &str) -> Option<QuestTransition> {
    let (maximum, stage, completes) = match key {
        MAKESHIFT_BASE_USE => (FACTS.makeshift_base_max, FACTS.makeshift_base_stage, false),
        MAKESHIFT_FINAL_USE => (
            FACTS.makeshift_base_stage,
            FACTS.makeshift_final_stage,
            true,
        ),
        _ => return None,
    };
    Some(QuestTransition {
        key: key.into(),
        quest: MAKESHIFT_QUEST.into(),
        world_change: None,
        effects: vec![QuestEffect {
            track: MAKESHIFT_QUALIFICATION.into(),
            from: QuestComparison::Between(FACTS.makeshift_initial, maximum),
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

pub fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    // Item actions own the grants. Quest transitions record the apprenticeship.
    let mut catalogue = catalogue
        .with_quest(
            vec![QuestTrack {
                key: MAKESHIFT_QUALIFICATION.into(),
                quest: MAKESHIFT_QUEST.into(),
                initial: FACTS.makeshift_initial,
                min: FACTS.makeshift_initial,
                max: FACTS.makeshift_final_stage,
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
            defaults: BTreeMap::from([(MAKESHIFT_QUALIFICATION.into(), FACTS.makeshift_initial)]),
        });
    let document = load_document()?;
    // Keep published quest snapshots readable after the dialogue and selector changes.
    let pins = super::definition_pins::pins()?;
    for (quest, hash) in [(colours_peer::QUEST, colours_peer::OPENING_PIN)]
        .into_iter()
        .chain(super::definition_pins::borrowed(&pins.reward_extensions))
        .chain([
            (FACTS.outfit_quest, OUTFIT_REWARDS_BEFORE_CITIZEN),
            (FACTS.outfit_quest, OUTFIT_TRACKS_BEFORE_CITIZEN),
        ])
        .chain(super::definition_pins::borrowed(&pins.full_outfit_rewards))
        .chain(super::definition_pins::borrowed(&pins.source_rewards))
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
                completes: participant.completes,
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
        .strip_prefix(FACTS.reward_prefix)
        .is_some_and(|key| {
            FACTS
                .qb_prefixes
                .iter()
                .any(|prefix| key.starts_with(prefix))
        })
}

fn later_outfit_reward(callback: &RewardCallback) -> bool {
    is_qb_outfit_extension(callback)
        || callback.key.starts_with(FACTS.source_verses)
        // Includes Chondur's held commissions outside the Citizen predecessor.
        || FACTS.later_outfit_rewards.contains(&callback.key.as_str())
        // The Dream Warden commission is outside the Citizen predecessor.
        || callback.key.starts_with(FACTS.commission_prefix)
}

/// The Dream Warden commission tracks are installed with the full callback registry.
fn later_outfit_track(key: &str) -> bool {
    key.starts_with(FACTS.dream_track_prefix)
}

/// Before the commission, Eruaran's two Dream Warden hand-ins were not addon-only.
fn citizen_era_outfit_reward(mut callback: RewardCallback) -> RewardCallback {
    if callback.key.starts_with(FACTS.warden_prefix) {
        callback.addon_only = false;
        callback.requires_outfits.clear();
        callback.failure_reply.clear();
    }
    callback
}

// Captured by quest_definition_hashes on main e2750951e, before the Guardian Ring and XP.
#[cfg(any(test, feature = "test-support"))]
const NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION: [u8; 32] = super::published_quest_pins::hash(
    b"22c3bcf4eb4d7485e3e220484a4c2bae736dc40e76bf7e301493e972213b8ba0",
);

#[cfg(feature = "test-support")]
pub fn fixture_newhaven_gustavo_predecessor() -> [u8; 32] {
    NEWHAVEN_GUSTAVO_BEFORE_REWARD_CORRECTION
}

/// Preserve published definition hashes and absent-track values for changed quests.
pub(super) fn retain_qc_reward_predecessors(
    active: &mut QuestStateCatalogue,
) -> Result<(), String> {
    for pin in &super::definition_pins::pins()?.published_rewards {
        if active
            .definition_hash(&pin.quest)
            .is_some_and(|current| current != pin.hash)
        {
            active
                .predecessors
                .entry(pin.quest.clone())
                .or_default()
                .push(super::NpcDefinitionPredecessor {
                    hash: pin.hash,
                    defaults: pin.defaults.clone(),
                });
        }
    }
    Ok(())
}

/// Recover the complete reward definition captured before Citizen NPC activation.
/// The current loader still installs NPC prerequisites before active rewards.
pub(super) fn retain_outfit_reward_predecessor(
    before_npc: QuestStateCatalogue,
    active: &mut QuestStateCatalogue,
) -> Result<(), String> {
    const QUEST: &str = FACTS.outfit_quest;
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
            !later_outfit_reward(callback) && !callback.key.ends_with(FACTS.full_outfit_suffix)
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
        let source_actions = &super::definition_pins::pins()?.outfit_source_action_tracks;
        let historical_defaults = |defaults: &BTreeMap<String, i64>| {
            defaults
                .iter()
                .filter(|(key, _)| !source_actions.contains(key))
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
                .all(|key| slug(key, FACTS.quest_prefix, 128))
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

// Keep standalone test names and relative fixture paths unchanged.
#[cfg(test)]
include!("reward_callbacks_tests.rs");
