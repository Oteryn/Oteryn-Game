//! Explicit local candidate native gameplay artifact. No embedded/global catalogue is loaded.
//! The existing activation guard authorizes the outer artifact digest, including every profile.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
#[path = "native_gameplay/boss_corpse_terminal.rs"]
mod boss_corpse_terminal;
#[path = "native_gameplay/boss_movement_bindings.rs"]
mod boss_movement_bindings;
#[path = "native_gameplay/boss_reward_bindings.rs"]
mod boss_reward_bindings;
#[path = "native_gameplay/galthen_furniture.rs"]
mod galthen_furniture;
#[path = "native_gameplay/galthen_loot.rs"]
mod galthen_loot;
#[path = "native_gameplay/m25_corpse_items.rs"]
mod m25_corpse_items;

use super::character_progression_content::{
    CharacterProgressionContent, MAX_PROGRESSION_SECTION_BYTES,
};
use super::digest::sha256;
use super::model::ContentError;
use super::production::CompiledFirstProductionContent;
use super::project::{
    ProjectV2AppearanceSelection, ProjectV2AuthoringProfile, ProjectV2AuthoringProfileData,
    ProjectV2DefinitionRef, ProjectV2Family, ProjectV2SourceIdentityBinding,
    ProjectV2SourceIdentityDisposition,
};
use super::spell_data::{SpellBook, executable_catalog};
use crate::content::creature_policy::{CompiledCreaturePolicies, CompiledCreaturePolicy};
use oteryn_gameplay_domain::domain::condition::{ConditionType, DotElement, StatusKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

// D1093 mounts the existing source-bound compiler once, without a shared mod.rs edit.
mod authored_items;

pub mod cosmetics_loader;

mod cosmetics_view;
mod qready1_cradle;
pub use cosmetics_view::{MARRIAGE_GRANT_KEY, MARRIAGE_PROVENANCE, NativeCosmeticsView};

mod market_catalogue;

pub mod mount_taming;
mod primal_callbacks;

mod item_profile_updates;
mod native_cosmetics;
mod starting_loadout_input;

pub const MAGIC: &[u8; 8] = b"OTNGP01\0";
pub const MAGIC_V2: &[u8; 8] = b"OTNGP02\0";
pub const MAGIC_V3: &[u8; 8] = b"OTNGP03\0";
pub const MAGIC_V4: &[u8; 8] = b"OTNGP04\0";
pub const MAGIC_V5: &[u8; 8] = b"OTNGP05\0";
/// V5 plus the tenth `progression` section (PROGRESSION-CONTENT-1).
pub const MAGIC_V6: &[u8; 8] = b"OTNGP06\0";
/// V6 plus the eleventh Item key set section (MAP-ITEM-REF-1, D879).
pub const MAGIC_V7: &[u8; 8] = b"OTNGP07\0";
/// V7 plus the twelfth `loot_tables` section (ARCH-KILL-REWARD-LOGOUT-1 §1.1).
pub const MAGIC_V8: &[u8; 8] = b"OTNGP08\0";
/// V8 plus the thirteenth permanent-cosmetics section (D1093). This is a binary layout
/// prerequisite, not a gameplay dependency between cosmetics and loot.
pub const MAGIC_V9: &[u8; 8] = b"OTNGP09\0";
pub(super) const FOURTH_QUARTER_CORPSE_SOURCE: &str = include_str!(
    "../../../../../tools/content-schema/native-gameplay/fourth-quarter-corpse-source.json"
);

pub const MAX_ARTIFACT_BYTES: usize = 88 * 1024 * 1024;
pub fn is_envelope(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
        || bytes.starts_with(MAGIC_V2)
        || bytes.starts_with(MAGIC_V3)
        || bytes.starts_with(MAGIC_V4)
        || bytes.starts_with(MAGIC_V5)
        || bytes.starts_with(MAGIC_V6)
        || bytes.starts_with(MAGIC_V7)
        || bytes.starts_with(MAGIC_V8)
        || bytes.starts_with(MAGIC_V9)
}
const MAX_CATALOG: usize = 32 * 1024 * 1024;
const MAX_SELECTION: usize = 256 * 1024;
const MAX_PROFILES: usize = 8 * 1024 * 1024;
/// The Item profile section and composed Item supplements share this byte bound.
const MAX_ITEM_PROFILES: usize = 24 * 1024 * 1024;
// Preserve the encoding choice of previously issued Item compositions.
const LEGACY_ITEM_PROFILE_ENCODING_LIMIT: usize = 16 * 1024 * 1024;
// W01c: the measured 1,863 canonical attack closures add ~19 MiB to the ~7 MiB
// serving Creature provider. Keep this bound separate from all other profiles.
const MAX_CREATURE_PROFILES: usize = 32 * 1024 * 1024;
const MAX_RECORDS: usize = 4096;
/// Native Item provider resource contract v3: the 12,639 identities of v2
/// plus room for the Market wares the client added later.
const MAX_ITEM_RECORDS: usize = 12_700;
const LIMITS: [usize; 5] = [
    super::production::FIRST_PRODUCTION_MAX_SERVER_ARTIFACT_BYTES,
    MAX_CATALOG,
    MAX_SELECTION,
    MAX_CREATURE_PROFILES,
    MAX_PROFILES,
];

#[derive(Debug, Clone)]
pub struct PinnedGameplayBytes {
    pub bytes: Vec<u8>,
    pub sha256: String,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeGameplayMapProfile {
    #[default]
    #[serde(rename = "accepted-entry-r1")]
    AcceptedEntryR1,
    #[serde(rename = "source-qualified-spell-entry-r2")]
    SourceQualifiedSpellEntryR2,
}
#[derive(Debug, Clone)]
pub struct NativeGameplayInput {
    /// Mandatory explicit pin: authored V9 content or the validated unavailable legacy packet.
    pub cosmetics: PinnedGameplayBytes,
    pub native_map_profile: NativeGameplayMapProfile,
    pub catalog: PinnedGameplayBytes,
    pub source_selection: PinnedGameplayBytes,
    pub creature_profiles: PinnedGameplayBytes,
    pub presentation_profiles: PinnedGameplayBytes,
    pub item_profiles: Option<PinnedGameplayBytes>,
    pub spell_appearances: Option<PinnedGameplayBytes>,
    pub build_training: Option<NativeTrainingInput>,
    pub familiar_config: Option<PinnedGameplayBytes>,
    pub familiar_defenses: Option<PinnedGameplayBytes>,
    pub wheel_profile: Option<PinnedGameplayBytes>,
    /// Separate outer server/client source-world compositor consumes this exact pinned input.
    pub source_world: Option<PinnedGameplayBytes>,
    /// Canonical Character progression section; selects the V6 envelope.
    pub progression: Option<PinnedGameplayBytes>,
    /// The Item key set (`OTERYN_NATIVE_ITEM_KEYS/v1`); requires progression and selects the V7
    /// envelope.
    pub item_keys: Option<PinnedGameplayBytes>,
    /// The loot section (`OTERYN_NATIVE_LOOT_TABLES/v1`); requires the Item key set and selects
    /// the V8 envelope.
    pub loot_tables: Option<PinnedGameplayBytes>,
}
#[derive(Debug, Clone)]
pub struct NativeTrainingInput {
    pub profile: PinnedGameplayBytes,
    pub content_revision: String,
    pub magnitude_policy: oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainingFilePin {
    path: String,
    sha256: String,
    content_revision: String,
    #[serde(default)]
    magnitude_policy: oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainingEnvelope {
    content_revision: String,
    profile: serde_json::Value,
    #[serde(default, skip_serializing_if = "strict_magnitude_policy")]
    magnitude_policy: oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy,
}
fn strict_magnitude_policy(
    policy: &oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy,
) -> bool {
    *policy == oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::Strict
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SupplementsEnvelope {
    native_map_profile: NativeGameplayMapProfile,
    familiar_config: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    familiar_defenses: Option<String>,
    #[serde(deserialize_with = "required_supplement_option")]
    wheel_profile: Option<String>,
    /// The compiler binds the accepted Market type source into the activated outer digest.
    /// Historical artifacts without this pin retain their Item-profile-only admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    market_admission_sha256: Option<String>,
}
fn required_supplement_option<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FilePin {
    path: String,
    sha256: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProvisioningManifest {
    #[serde(default)]
    native_map_profile: NativeGameplayMapProfile,
    schema: String,
    catalog: FilePin,
    source_selection: FilePin,
    creature_profiles: FilePin,
    presentation_profiles: FilePin,
    #[serde(default)]
    item_profiles: Option<FilePin>,
    #[serde(default)]
    starting_loadout_item_profiles: Option<FilePin>,
    #[serde(default)]
    item_profile_updates: Option<FilePin>,
    #[serde(default)]
    spell_appearances: Option<FilePin>,
    #[serde(default)]
    build_training: Option<TrainingFilePin>,
    #[serde(default)]
    familiar_config: Option<FilePin>,
    #[serde(default)]
    familiar_defenses: Option<FilePin>,
    #[serde(default)]
    wheel_profile: Option<FilePin>,
    #[serde(default)]
    source_world: Option<FilePin>,
    #[serde(default)]
    progression: Option<FilePin>,
    #[serde(default)]
    item_keys: Option<FilePin>,
    #[serde(default)]
    loot_tables: Option<FilePin>,
    #[serde(default)]
    cosmetics: Option<FilePin>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureProfileRecord {
    pub profile: ProjectV2AuthoringProfile,
    pub presentation: ProjectV2DefinitionRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior: Option<ProjectV2AuthoringProfile>,
    /// Explicit source-qualified approximation; absence disables wild melee.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monster_melee: Option<NativeMonsterMeleeProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_item_abilities: Vec<ProjectV2AuthoringProfile>,
    /// Exact source records and authoring consumed by scheduled monster spells.
    /// References alone never enable execution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_definitions: Option<NativeMonsterAttackDefinitions>,
    /// Owner decision 22: explicit provenance limitation retained in the pinned generation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_qualification: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeMonsterAttackDefinitions {
    pub records: Vec<super::ProjectReferenceRecord>,
    pub profiles: Vec<ProjectV2AuthoringProfile>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeMonsterMeleeProfile {
    pub ability: ProjectV2DefinitionRef,
    pub interval_ms: u64,
    pub chance_ppm: u32,
    pub minimum: u32,
    pub maximum: u32,
    pub source_repository: String,
    pub source_revision: String,
    pub source_path: String,
    pub source_sha256: String,
    pub execution_status: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemCustody {
    #[serde(rename = "pouch")]
    _pouch: serde::de::IgnoredAny,
    #[serde(rename = "exaltation_chest")]
    _exaltation_chest: serde::de::IgnoredAny,
    hireling_lamp: String,
    #[serde(rename = "coins")]
    _coins: serde::de::IgnoredAny,
    #[serde(rename = "drawers")]
    _drawers: serde::de::IgnoredAny,
    #[serde(rename = "rat_stages")]
    _rat_stages: serde::de::IgnoredAny,
    #[serde(rename = "converters")]
    _converters: serde::de::IgnoredAny,
    #[serde(rename = "flat_crates")]
    _flat_crates: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static CUSTODY: std::sync::LazyLock<ItemCustody> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/items/custody.json"))
        .expect("invalid embedded items/custody.json")
});

#[cfg(test)]
#[test]
fn loads_custody() {
    assert!(!CUSTODY.hireling_lamp.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemAdmissionRules {
    bottle_binding: super::project::ProjectV2SourceIdentityBinding,
    sugar_corpse_binding: super::project::ProjectV2SourceIdentityBinding,
    arbaziloth_fire: super::project::ProjectV2SourceIdentityBinding,
    old_paper_binding: super::project::ProjectV2SourceIdentityBinding,
    tentacle: String,
    ground_candidate: String,
    sugar_capacity: u16,
    bottle_weight: u32,
    corpse_ids: [u32; 7],
    red_box: [String; 2],
    golden_box: [String; 2],
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static ITEM_RULES: std::sync::LazyLock<ItemAdmissionRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/native-admission.json"
    ))
    .expect("invalid embedded items/native-admission.json")
});

#[cfg(test)]
#[test]
fn loads_item_rules() {
    assert!(ITEM_RULES.sugar_capacity > 0 && ITEM_RULES.bottle_weight > 0);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MeleeAdmission {
    ability_key: String,
    minimum: u32,
    maximum: u32,
    interval_ms: u64,
    chance_ppm: u32,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static MELEE_ADMISSION: std::sync::LazyLock<MeleeAdmission> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/combat/melee-admission.json"
    ))
    .expect("invalid embedded combat/melee-admission.json")
});

#[cfg(test)]
#[test]
fn loads_melee_admission() {
    assert!(MELEE_ADMISSION.minimum <= MELEE_ADMISSION.maximum && MELEE_ADMISSION.interval_ms > 0);
}

impl NativeMonsterMeleeProfile {
    fn validate(
        &self,
        behavior: &super::project::ProjectV2BehaviorAuthoring,
    ) -> Result<(), ContentError> {
        let source_hex = |text: &str, length: usize| {
            text.len() == length
                && text
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        // M28 admits one fully pinned OTServBR-derived Fugue body. This is not
        // a repository-wide admission for arbitrary third-party creature rows.
        let fugue_source = self.source_repository == "Meth28/global"
            && self.source_revision == "d959b2a99136978fc714622d42f6906b6d90e892"
            && self.source_sha256
                == "834ff4317ac9072021905921751056e5dc466dc216589292c8274e250a19595c"
            && self.source_path == "data/monster/quests/the_order_of_the_lion/fugue.lua"
            && self.ability.key == MELEE_ADMISSION.ability_key
            && self.minimum == MELEE_ADMISSION.minimum
            && self.maximum == MELEE_ADMISSION.maximum
            && self.interval_ms == MELEE_ADMISSION.interval_ms
            && self.chance_ppm == MELEE_ADMISSION.chance_ppm;
        if !(fugue_source
            || matches!(
                self.source_repository.as_str(),
                "opentibiabr/canary" | "zimbadev/crystalserver"
            ))
            || !source_hex(&self.source_revision, 40)
            || !source_hex(&self.source_sha256, 64)
            || self.source_path.is_empty()
            || self.source_path.starts_with('/')
            || self
                .source_path
                .split('/')
                .any(|p| p == ".." || p.is_empty())
            || self.source_path.contains('\\')
            || !matches!(
                self.execution_status.as_str(),
                "approximate_nonlethal_physical_melee"
                    | "primaryphysicalonly_omits_secondary_conditions"
            )
            || !behavior.attacks.iter().any(|a| {
                a.ability == self.ability
                    && a.interval_ms == self.interval_ms
                    && a.chance_ppm == self.chance_ppm
                    && a.range_tiles.is_none_or(|range| range == 1)
            })
            || oteryn_gameplay_domain::domain::melee_definition::MeleeDefinition::new(
                [0; 32],
                self.interval_ms,
                self.chance_ppm,
                self.minimum,
                self.maximum,
            )
            .is_none()
        {
            return Err(invalid("native gameplay monster melee source binding"));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureProfilesDocument {
    pub schema: String,
    pub records: Vec<CreatureProfileRecord>,
    /// Exact canonical definition/provenance closure, independently pinned in this artifact.
    /// This is not the caller-supplied outer artifact digest or an actor identity claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_definitions_sha256: Option<String>,
    /// PREY-DIFF runtime data; absent on historical content generations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prey_rules: Option<serde_json::Value>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresentationProfilesDocument {
    pub schema: String,
    pub records: Vec<ProjectV2AuthoringProfile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeItemAttributes {
    /// Server-only numerical Item augments. Missing preserves pre-augment artifact bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spell_augments: Vec<super::item_spell_augments::ItemSpellAugment>,
    /// None is unknown, never a zero equipment contribution.
    pub speed_bonus: Option<i32>,
    pub blocks_movement: Option<bool>,
    pub blocks_projectile: Option<bool>,
    pub immovable_block_solid: Option<bool>,
    /// Missing is Unknown; only a source-qualified recipe may assert a non-damaging field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_condition: Option<crate::content::field_condition::QualifiedFieldCondition>,
    /// Explicit activated source/config policy; absence stays Unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rune_consumption: Option<NativeRuneConsumption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_replaceable: Option<bool>,
    pub has_height: Option<bool>,
    /// Crystal items.cpp:203-208: clip/top/bottom select orders 1/3/2.
    /// Missing remains unknown and cannot authorize automatic carpet removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_on_top: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_on_top_order: Option<u8>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeRuneConsumption {
    ItemCountOne,
}
/// Explicit candidate durable admission, independent from presentation membership or stats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeItemAdmission {
    pub materializable: bool,
    pub stack_class: NativeItemStackClass,
    pub legal_destinations: Vec<NativeItemDestination>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeItemStackClass {
    NonStackable,
    StackCapable,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NativeItemDestination {
    CharacterInventory,
    Ground,
    /// Explicit immovable Store custody; does not grant carried inventory access.
    CharacterInbox,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeProductionItemDefinition {
    pub family: String,
    pub production_key: String,
    pub revision_ref: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemProfileRecord {
    pub authoring: super::ProjectV2ItemAuthoring,
    pub semantics: super::ReferenceItemSemantics,
    pub attributes: NativeItemAttributes,
    pub admission: NativeItemAdmission,
    pub production_definition: NativeProductionItemDefinition,
    pub production_binding: super::project::ProjectV2SourceIdentityBinding,
    pub production_binding_qualification: Option<serde_json::Value>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemProfilesDocument {
    pub schema: String,
    pub records: Vec<ItemProfileRecord>,
}

#[derive(Debug, Clone, Copy)]
pub struct QualifiedItemPolicy<'a> {
    digest: [u8; 32],
    record: &'a ItemProfileRecord,
}
impl<'a> QualifiedItemPolicy<'a> {
    pub fn source_digest(self) -> [u8; 32] {
        self.digest
    }
    pub fn record(self) -> &'a ItemProfileRecord {
        self.record
    }
}

/// Look up immutable qualified records without scanning the combined Item provider on every kill.
#[derive(Debug)]
struct IndexedItemProfiles {
    records: Vec<ItemProfileRecord>,
    by_key: BTreeMap<String, Vec<usize>>,
    by_external_id: BTreeMap<String, usize>,
}

impl IndexedItemProfiles {
    fn new(document: ItemProfilesDocument) -> Self {
        let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut by_external_id = BTreeMap::new();
        for (index, record) in document.records.iter().enumerate() {
            let authoring = &record.authoring.item.key;
            let production = &record.production_definition.production_key;
            by_key.entry(authoring.clone()).or_default().push(index);
            if production != authoring {
                by_key.entry(production.clone()).or_default().push(index);
            }
            by_external_id
                .entry(record.production_binding.external_id.clone())
                .or_insert(index);
        }
        Self {
            records: document.records,
            by_key,
            by_external_id,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NativeGameplayState {
    native_map_profile: NativeGameplayMapProfile,
    source_digest: [u8; 32],
    // Equality tracks the complete qualified source; compiled representations are deterministic.
    encoded: Arc<[u8]>,
    book: Arc<SpellBook>,
    catalog: Arc<executable_catalog::CompiledCatalog>,
    policies: CompiledCreaturePolicies,
    creatures: CreatureProfilesDocument,
    /// The places of the records of `creatures`, in document order, by the key of their target.
    creature_places: Arc<BTreeMap<String, Vec<usize>>>,
    creature_profile_fingerprints: BTreeMap<String, [u8; 32]>,
    /// The colours and addons of the outfits that have any, by creature key.
    creature_outfits: Arc<BTreeMap<String, CreatureOutfit>>,
    presentations: PresentationProfilesDocument,
    items: Option<Arc<IndexedItemProfiles>>,
    market_catalogue: Option<market_catalogue::MarketCatalogue>,
    appearances: Option<super::native_spell_appearances::CompiledSpellAppearances>,
    training: Option<crate::content::training_formula::CompiledTrainingFormula>,
    magnitude_policy: oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy,
    familiar_config: Option<super::spell_familiar_config::CompiledFamiliarConfig>,
    familiar_defenses: Option<super::spell_familiar_defenses::CompiledFamiliarDefenses>,
    wheel_profile: Option<super::spell_wheel_profile::CompiledWheelProfile>,
    cosmetics: Option<NativeCosmeticsView>,
    progression: Option<Arc<CharacterProgressionContent>>,
    item_index: Option<Arc<super::item_ref::ItemDefinitionIndex>>,
    reward_table: Arc<super::creature_reward::CreatureRewardTable>,
}
/// How the outfit of a creature is worn: the colours of head, body, legs and feet, and the
/// addons as bits 1 and 2.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CreatureOutfit {
    pub colours: [u8; 4],
    pub addons: u8,
}
/// Immutable loader-qualified Item DATA from one exact outer artifact. It grants
/// no scope, custody, eligibility or mutation authority; readers prove those afresh.
#[derive(Clone)]
pub struct NativeItemProfileSource {
    digest: [u8; 32],
    items: Arc<IndexedItemProfiles>,
}
impl std::fmt::Debug for NativeItemProfileSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NativeItemProfileSource")
            .field("digest", &self.digest)
            .field("item_count", &self.items.records.len())
            .finish()
    }
}
impl PartialEq for NativeItemProfileSource {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest
    }
}
impl Eq for NativeItemProfileSource {}
impl NativeItemProfileSource {
    pub fn source_digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn item_policy(&self, key: &str, revision: &str) -> Option<QualifiedItemPolicy<'_>> {
        qualified_item_policy(&self.items, self.digest, key, revision)
    }
}

// One existing qualified-record factory serves active and retained immutable DATA.
// Only loader-validated ItemProfilesDocument storage reaches either caller.
fn qualified_item_policy<'a>(
    items: &'a IndexedItemProfiles,
    digest: [u8; 32],
    key: &str,
    revision: &str,
) -> Option<QualifiedItemPolicy<'a>> {
    let record = items
        .by_key
        .get(key)?
        .iter()
        .map(|&index| &items.records[index])
        .find(|p| {
            (p.authoring.item.key == key && p.authoring.item.revision == revision)
                || (p.production_definition.production_key == key
                    && p.production_definition.revision_ref == revision)
        })?;
    Some(QualifiedItemPolicy { digest, record })
}

/// Resolve stack facts for every loot route from the same exact native Item policy.
/// Older sections may omit these fields. Keep their facts for definitions that have
/// no matching materializable native profile.
fn apply_loot_item_stack_policies(
    loot: &mut super::creature_reward::LootTablesSection,
    profiles: &ItemProfilesDocument,
) {
    use super::ReferenceItemField as Field;
    let native: BTreeMap<_, _> = profiles
        .records
        .iter()
        .filter(|record| record.admission.materializable)
        .map(|record| {
            let definition = &record.production_definition;
            (
                (
                    definition.family.as_str(),
                    definition.production_key.as_str(),
                    definition.revision_ref.as_str(),
                ),
                record,
            )
        })
        .collect();
    for facts in loot.items.iter_mut().filter(|facts| facts.materializable) {
        let item = &facts.item;
        let Some(record) = native.get(&(
            item.family.as_str(),
            item.key.as_str(),
            item.revision.as_str(),
        )) else {
            continue;
        };
        facts.stackable = record.admission.stack_class == NativeItemStackClass::StackCapable;
        facts.stack_maximum = match &record.semantics.stack {
            Field::Known(stack) if facts.stackable => match stack.stack_max {
                Field::Known(maximum) => std::num::NonZeroU32::new(u32::from(maximum)),
                _ => None,
            },
            _ => None,
        };
    }
}

impl PartialEq for NativeGameplayState {
    fn eq(&self, other: &Self) -> bool {
        self.source_digest == other.source_digest && self.encoded == other.encoded
    }
}
impl Eq for NativeGameplayState {}
impl NativeGameplayState {
    /// Artifact-derived permanent cosmetics. Legacy/unavailable profiles expose no catalogue.
    /// The containing active generation, not this borrowed view, owns current authority.
    pub fn cosmetics(&self) -> Option<&NativeCosmeticsView> {
        self.cosmetics.as_ref()
    }
    /// The Item definition index of the pinned Item key set (MAP-ITEM-REF-1); `None` when the
    /// artifact carries no key set, which leaves capability 4 unoffered.
    pub fn item_index(&self) -> Option<&Arc<super::item_ref::ItemDefinitionIndex>> {
        self.item_index.as_ref()
    }
    /// The creature kill-reward rows of this generation (KILL-REWARD-COMP-1); empty for a pin
    /// without the loot section.
    pub fn reward_table(&self) -> &Arc<super::creature_reward::CreatureRewardTable> {
        &self.reward_table
    }
    /// Decoded Character progression content; `None` for V1-V5 pins.
    pub fn progression(&self) -> Option<&CharacterProgressionContent> {
        self.progression.as_deref()
    }
    pub fn native_map_profile(&self) -> NativeGameplayMapProfile {
        self.native_map_profile
    }
    pub fn source_digest(&self) -> [u8; 32] {
        self.source_digest
    }
    pub fn spell_book(&self) -> &SpellBook {
        &self.book
    }
    pub fn catalog(&self) -> &executable_catalog::CompiledCatalog {
        &self.catalog
    }
    /// Only loader-decoded profiles under the current outer artifact may authorize source actors.
    /// A caller's detached WorldProject or digest cannot supply this membership.
    pub fn qualifies_current_creature_profile(
        &self,
        server_digest: [u8; 32],
        profile: &ProjectV2AuthoringProfile,
    ) -> bool {
        self.source_digest == server_digest
            && self
                .creature_records(&profile.target.key)
                .filter(|r| r.profile.target == profile.target)
                .count()
                == 1
            && self
                .creature_records(&profile.target.key)
                .any(|r| &r.profile == profile)
    }
    /// Target facts for weapon proficiency from the admitted Crystal creature profile.
    pub fn creature_proficiency_target(&self, creature_key: &str) -> Option<(Option<u16>, bool)> {
        let record = self.creature_records(creature_key).next()?;
        let ProjectV2AuthoringProfileData::Creature(creature) = &record.profile.data else {
            return None;
        };
        let details = creature.details.as_ref()?;
        let class_id =
            details
                .bestiary
                .as_ref()
                .and_then(|bestiary| match bestiary.class.as_str() {
                    "Amphibic" => Some(1),
                    "Aquatic" => Some(2),
                    "Bird" => Some(3),
                    "Construct" => Some(4),
                    "Demon" => Some(5),
                    "Dragon" => Some(6),
                    "Elemental" => Some(7),
                    "Fey" => Some(8),
                    "Giant" => Some(9),
                    "Human" => Some(10),
                    "Humanoid" => Some(11),
                    "Lycanthrope" => Some(12),
                    "Magical" => Some(13),
                    "Mammal" => Some(14),
                    "Plant" => Some(15),
                    "Reptile" => Some(16),
                    "Slime" => Some(17),
                    "Undead" => Some(18),
                    "Vermin" => Some(19),
                    "Extra Dimensional" => Some(20),
                    "Inkborn" => Some(21),
                    _ => None,
                });
        Some((
            class_id,
            details.bosstiary.is_some() || creature.bosstiary.is_some(),
        ))
    }
    /// The decoded artifact, not the caller, supplies the expected source-membership digest.
    /// Bind the entire consumed closure, including children, heals, callbacks and provenance.
    pub fn qualifies_current_project_definitions(
        &self,
        server_digest: [u8; 32],
        draft: &super::ProjectV2Draft,
    ) -> bool {
        if self.source_digest != server_digest {
            return false;
        }
        let Some(expected) = &self.creatures.source_definitions_sha256 else {
            return false;
        };
        let value = serde_json::json!({
            "schema": "OTERYN_NATIVE_MONSTER_DEFINITIONS/v1",
            "records": draft.core.records,
            "authoring_profiles": draft.state.authoring_profiles,
            "declarations": draft.state.declarations,
            "sources": draft.state.sources,
            "source_identity_bindings": draft.state.source_identity_bindings,
        });
        let Ok(bytes) = serde_json::to_vec(&value) else {
            return false;
        };
        let actual: String = sha256(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        &actual == expected
    }
    /// Immutable public-template metadata of the active native generation.
    /// Share the actual validated records, never deserialize caller profiles.
    pub fn item_profile_source(&self) -> Option<NativeItemProfileSource> {
        Some(NativeItemProfileSource {
            digest: self.source_digest,
            items: self.items.as_ref()?.clone(),
        })
    }
    pub fn item_profiles(&self) -> impl Iterator<Item = &ItemProfileRecord> {
        self.items.iter().flat_map(|items| &items.records)
    }
    pub fn creature_profiles(&self) -> &CreatureProfilesDocument {
        &self.creatures
    }
    /// The records of [`Self::creature_profiles`] whose target has `key`, in document order,
    /// without a walk over the others.
    pub fn creature_records<'a>(
        &'a self,
        key: &str,
    ) -> impl Iterator<Item = &'a CreatureProfileRecord> + use<'a> {
        self.creature_places
            .get(key)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|place| self.creatures.records.get(*place))
    }
    /// The first record of [`Self::creature_profiles`] whose target has `key` and `revision`.
    pub fn creature_record_at(&self, key: &str, revision: &str) -> Option<&CreatureProfileRecord> {
        self.creature_records(key)
            .find(|record| record.profile.target.revision == revision)
    }
    /// Canonical identity of the original admitted record, retaining explicit null facts.
    pub fn creature_profile_fingerprint(&self, creature: &str) -> Option<[u8; 32]> {
        self.creature_profile_fingerprints.get(creature).copied()
    }
    pub fn presentation_profiles(&self) -> &PresentationProfilesDocument {
        &self.presentations
    }
    pub fn magnitude_policy(
        &self,
    ) -> oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy {
        self.magnitude_policy
    }
    pub fn training_formula(
        &self,
    ) -> Option<&crate::content::training_formula::CompiledTrainingFormula> {
        self.training.as_ref()
    }
    pub fn spell_appearances(
        &self,
    ) -> Option<&super::native_spell_appearances::CompiledSpellAppearances> {
        self.appearances.as_ref()
    }
    /// Source-qualified Market types need not carry a spell-use Item policy.
    /// Instance attributes remain the durable selector's responsibility.
    pub fn marketable_definition(&self, key: &str, revision: &str) -> bool {
        let Some(index) = self.item_index() else {
            return false;
        };
        if index.definition_ref("Item", key, revision).is_none() {
            return false;
        }
        self.market_catalogue
            .as_ref()
            .is_some_and(|catalogue| catalogue.admits(index, key, revision))
            || self.item_policy(key, revision).is_some_and(|policy| {
                use super::ReferenceItemField as F;
                matches!(&policy.record().semantics.trade_restrictions,
                    F::Known(trade) if trade.marketable == F::Known(true))
            })
    }

    pub fn item_policy(&self, key: &str, revision: &str) -> Option<QualifiedItemPolicy<'_>> {
        qualified_item_policy(self.items.as_ref()?, self.source_digest, key, revision)
    }

    /// The authored colours and addons of the creature with `key`; an outfit without any is plain.
    pub fn creature_outfit(&self, key: &str) -> CreatureOutfit {
        self.creature_outfits.get(key).copied().unwrap_or_default()
    }

    /// Resolve a creature's object appearance to a wire Item definition.
    pub fn object_look_item_ref(&self, source_id: u32) -> Option<std::num::NonZeroU32> {
        let index = self.item_index()?;
        if let Some(policy) = self.item_policy_for_source_id(source_id) {
            let item = &policy.record().production_definition;
            return index.definition_ref("Item", &item.production_key, &item.revision_ref);
        }
        let key = format!("oteryn:item.tibia.i{source_id}");
        index.definition_ref("Item", &key, index.revision(&key)?)
    }

    pub fn item_policy_for_source_id(&self, id: u32) -> Option<QualifiedItemPolicy<'_>> {
        let items = self.items.as_ref()?;
        let record = &items.records[*items.by_external_id.get(&id.to_string())?];
        Some(QualifiedItemPolicy {
            digest: self.source_digest,
            record,
        })
    }
    pub fn familiar_defenses(
        &self,
    ) -> Option<&super::spell_familiar_defenses::CompiledFamiliarDefenses> {
        self.familiar_defenses.as_ref()
    }
    pub fn familiar_config(&self) -> Option<&super::spell_familiar_config::CompiledFamiliarConfig> {
        self.familiar_config.as_ref()
    }
    pub fn wheel_profile(&self) -> Option<&super::spell_wheel_profile::CompiledWheelProfile> {
        self.wheel_profile.as_ref()
    }
    /// Stage invokes this only after the complete outer artifact matches independent issuance.
    /// Rebinds already validated immutable data; creates no active-generation authority.
    pub(super) fn bind_qualified_outer_artifact(
        &mut self,
        digest: [u8; 32],
    ) -> Result<(), ContentError> {
        if digest == [0; 32] {
            return Err(invalid("native gameplay outer content pin"));
        }
        self.policies
            .bind_qualified_outer_artifact(digest)
            .map_err(|_| invalid("native gameplay outer creature pin"))?;
        if let Some(value) = &mut self.appearances {
            value
                .bind_qualified_outer_artifact(digest)
                .map_err(|_| invalid("native gameplay outer profile pin"))?;
        }
        if let Some(value) = &mut self.familiar_config {
            value
                .bind_qualified_outer_artifact(digest)
                .map_err(|_| invalid("native gameplay outer profile pin"))?;
        }
        if let Some(value) = &mut self.familiar_defenses {
            value
                .bind_qualified_outer_artifact(digest)
                .map_err(|_| invalid("native gameplay outer familiar defense pin"))?;
        }
        if let Some(value) = &mut self.wheel_profile {
            value
                .bind_qualified_outer_artifact(digest)
                .map_err(|_| invalid("native gameplay outer Wheel pin"))?;
        }
        if let Some(cosmetics) = &mut self.cosmetics {
            cosmetics.source_digest = digest;
        }
        self.source_digest = digest;
        Ok(())
    }
    pub fn policies(&self) -> &CompiledCreaturePolicies {
        &self.policies
    }
}
fn invalid(reason: &'static str) -> ContentError {
    ContentError::InvalidArtifact(reason)
}
fn hex(bytes: [u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn bounded(bytes: &[u8], max: usize) -> Result<(), ContentError> {
    if bytes.is_empty() || bytes.len() > max {
        return Err(invalid("native gameplay section bounds"));
    }
    Ok(())
}
fn pin_composed_item_profiles(
    items: &ItemProfilesDocument,
) -> Result<PinnedGameplayBytes, ContentError> {
    let encoding = || invalid("composed Item profiles encoding");
    let legacy = serde_json::to_vec(items).map_err(|_| encoding())?;
    // Previously issuable providers retain their encoding. Use compact encodings
    // only when the preceding encoding exceeds the byte bound.
    let bytes = if legacy.len() <= LEGACY_ITEM_PROFILE_ENCODING_LIMIT {
        legacy
    } else {
        let mut compact = serde_json::to_value(items).map_err(|_| encoding())?;
        let records = compact["records"].as_array_mut().ok_or_else(encoding)?;
        for record in records {
            let attributes = record["attributes"].as_object_mut().ok_or_else(encoding)?;
            if attributes
                .get("field_condition")
                .is_some_and(serde_json::Value::is_null)
            {
                attributes.remove("field_condition");
            }
        }
        let fields_compacted = serde_json::to_vec(&compact).map_err(|_| encoding())?;
        if fields_compacted.len() <= LEGACY_ITEM_PROFILE_ENCODING_LIMIT {
            fields_compacted
        } else {
            let records = compact["records"].as_array_mut().ok_or_else(encoding)?;
            for record in records {
                let record = record.as_object_mut().ok_or_else(encoding)?;
                if record
                    .get("production_binding_qualification")
                    .is_some_and(serde_json::Value::is_null)
                {
                    record.remove("production_binding_qualification");
                }
                let attributes = record
                    .get_mut("attributes")
                    .and_then(serde_json::Value::as_object_mut)
                    .ok_or_else(encoding)?;
                for field in ["field_replaceable", "rune_consumption"] {
                    if attributes
                        .get(field)
                        .is_some_and(serde_json::Value::is_null)
                    {
                        attributes.remove(field);
                    }
                }
            }
            let optionals_compacted = serde_json::to_vec(&compact).map_err(|_| encoding())?;
            if optionals_compacted.len() <= LEGACY_ITEM_PROFILE_ENCODING_LIMIT {
                optionals_compacted
            } else {
                let records = compact["records"].as_array_mut().ok_or_else(encoding)?;
                let unknown = serde_json::json!({"state": "UNKNOWN"});
                for record in records {
                    // First-party constructor receipts bind the explicit raw semantics.
                    if record["production_binding"]["source_key"] == authored_items::SOURCE {
                        continue;
                    }
                    // ReferenceItemSemantics defaults missing top-level facts to Unknown.
                    record["semantics"]
                        .as_object_mut()
                        .ok_or_else(encoding)?
                        .retain(|_, fact| *fact != unknown);
                }
                serde_json::to_vec(&compact).map_err(|_| encoding())?
            }
        }
    };
    bounded(&bytes, MAX_ITEM_PROFILES)?;
    Ok(PinnedGameplayBytes {
        sha256: hex(sha256(&bytes)),
        bytes,
    })
}

fn qualify(pin: &PinnedGameplayBytes, max: usize) -> Result<(), ContentError> {
    bounded(&pin.bytes, max)?;
    if hex(sha256(&pin.bytes)) != pin.sha256 {
        return Err(ContentError::RevisionMismatch(
            "native gameplay input digest",
        ));
    }
    Ok(())
}
fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>, ContentError> {
    let metadata =
        std::fs::metadata(path).map_err(|_| invalid("native gameplay provisioning file"))?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > max as u64 {
        return Err(invalid("native gameplay provisioning file bounds"));
    }
    // Read at most max+1, even if the file grows between metadata and open.
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| invalid("native gameplay provisioning file"))?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid("native gameplay provisioning read"))?;
    bounded(&bytes, max)?;
    Ok(bytes)
}
impl NativeGameplayInput {
    pub(super) fn validate_cosmetics_pin(&self) -> Result<(), ContentError> {
        qualify(&self.cosmetics, native_cosmetics::MAX_BYTES)
    }

    /// A historical artifact version explicitly has no permanent-cosmetics activation.
    pub fn unavailable_cosmetics() -> PinnedGameplayBytes {
        native_cosmetics::unavailable()
    }
    pub fn from_manifest(path: &Path) -> Result<Self, ContentError> {
        let bytes = read_bounded(path, 16 * 1024)?;
        let manifest: ProvisioningManifest = serde_json::from_slice(&bytes)
            .map_err(|_| invalid("native gameplay provisioning manifest"))?;
        let is_v6 = manifest.schema.ends_with("/v6");
        let has_v5 = manifest.schema.ends_with("/v5") || is_v6;
        if !matches!(
            manifest.schema.as_str(),
            "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v1"
                | "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v2"
                | "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v3"
                | "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v4"
                | "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v5"
                | "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v6"
        ) || (manifest.schema.ends_with("/v1") == manifest.item_profiles.is_some())
            || ((manifest.schema.ends_with("/v3") || manifest.schema.ends_with("/v4") || has_v5)
                != manifest.spell_appearances.is_some())
            || ((manifest.schema.ends_with("/v4") || has_v5) != manifest.build_training.is_some())
            || (has_v5 != manifest.familiar_config.is_some())
            || (is_v6 != manifest.cosmetics.is_some())
            || (manifest.wheel_profile.is_some() && !has_v5)
            || (manifest.progression.is_some() && !has_v5)
            || (manifest.item_keys.is_some() && manifest.progression.is_none())
            || (manifest.loot_tables.is_some() && manifest.item_keys.is_none())
            || (manifest.native_map_profile != NativeGameplayMapProfile::AcceptedEntryR1 && !has_v5)
            || (manifest.native_map_profile != NativeGameplayMapProfile::AcceptedEntryR1
                && manifest.source_world.is_some())
        {
            return Err(invalid("native gameplay provisioning discriminator"));
        }
        let directory = path.parent().unwrap_or(Path::new("."));
        let load = |pin: FilePin, limit| -> Result<PinnedGameplayBytes, ContentError> {
            if pin.path.is_empty() {
                return Err(invalid("native gameplay empty locator"));
            }
            let pinned = PinnedGameplayBytes {
                bytes: read_bounded(&directory.join(pin.path), limit)?,
                sha256: pin.sha256,
            };
            qualify(&pinned, limit)?;
            Ok(pinned)
        };
        let cosmetics = match manifest.cosmetics {
            Some(pin) => {
                let locator = directory.join(&pin.path);
                let pin = load(pin, native_cosmetics::MAX_BYTES)?;
                let pin = native_cosmetics::materialize(pin, &locator)?;
                if native_cosmetics::decode(&pin.bytes)?.is_none() {
                    return Err(invalid("native gameplay v6 requires authored cosmetics"));
                }
                if manifest.loot_tables.is_none() {
                    return Err(invalid(
                        "native gameplay v6 cosmetics require the v8 section closure",
                    ));
                }
                pin
            }
            None => native_cosmetics::unavailable(),
        };
        let item_keys = manifest
            .item_keys
            .map(|pin| load(pin, MAX_PROFILES))
            .transpose()?;
        let item_profiles = starting_loadout_input::merge(
            item_profile_updates::merge(
                manifest
                    .item_profiles
                    .map(|pin| load(pin, MAX_ITEM_PROFILES))
                    .transpose()?,
                manifest
                    .item_profile_updates
                    .map(|pin| load(pin, MAX_PROFILES))
                    .transpose()?,
            )?,
            manifest
                .starting_loadout_item_profiles
                .map(|pin| load(pin, MAX_PROFILES))
                .transpose()?,
        )?;
        Ok(Self {
            cosmetics,
            native_map_profile: manifest.native_map_profile,
            wheel_profile: manifest
                .wheel_profile
                .map(|pin| load(pin, 64 * 1024))
                .transpose()?,
            familiar_defenses: manifest
                .familiar_defenses
                .map(|pin| load(pin, 32 * 1024))
                .transpose()?,
            familiar_config: manifest
                .familiar_config
                .map(|pin| load(pin, 4096))
                .transpose()?,
            source_world: manifest
                .source_world
                .map(|pin| load(pin, MAX_PROFILES))
                .transpose()?,
            progression: manifest
                .progression
                .map(|pin| load(pin, MAX_PROGRESSION_SECTION_BYTES))
                .transpose()?,
            item_keys,
            loot_tables: manifest
                .loot_tables
                .map(|pin| load(pin, MAX_PROFILES))
                .transpose()?,
            catalog: load(manifest.catalog, MAX_CATALOG)?,
            source_selection: load(manifest.source_selection, MAX_SELECTION)?,
            creature_profiles: load(manifest.creature_profiles, MAX_CREATURE_PROFILES)?,
            presentation_profiles: load(manifest.presentation_profiles, MAX_PROFILES)?,
            item_profiles,
            spell_appearances: manifest
                .spell_appearances
                .map(|pin| load(pin, MAX_PROFILES))
                .transpose()?,
            build_training: manifest
                .build_training
                .map(|pin| {
                    super::DefinitionRevisionRef::new(&pin.content_revision)?;
                    Ok::<_, ContentError>(NativeTrainingInput {
                        profile: load(
                            FilePin {
                                path: pin.path,
                                sha256: pin.sha256,
                            },
                            MAX_PROFILES,
                        )?,
                        content_revision: pin.content_revision,
                        magnitude_policy: pin.magnitude_policy,
                    })
                })
                .transpose()?,
        })
    }
}
/// Retains the exact admitted baseline artifact. This envelope changes neither its record limits
/// nor client projection, and only a control-plane issuance for the new OUTER digest activates it.
pub fn compile_native_gameplay(
    base: &CompiledFirstProductionContent,
    input: &NativeGameplayInput,
) -> Result<CompiledFirstProductionContent, ContentError> {
    if input.native_map_profile != NativeGameplayMapProfile::AcceptedEntryR1
        && (input.familiar_config.is_none() || input.source_world.is_some())
    {
        return Err(invalid(
            "native gameplay explicit map profile requires v5 and no world addon",
        ));
    }
    input.validate_cosmetics_pin()?;
    let has_cosmetics = native_cosmetics::decode(&input.cosmetics.bytes)?.is_some();
    if has_cosmetics && input.loot_tables.is_none() {
        return Err(invalid(
            "native gameplay v9 layout requires the v8 section closure",
        ));
    }
    let pins = [
        &input.catalog,
        &input.source_selection,
        &input.creature_profiles,
        &input.presentation_profiles,
    ];
    for (pin, limit) in pins.iter().zip(&LIMITS[1..]) {
        qualify(pin, *limit)?;
    }
    if is_envelope(&base.server_artifact) {
        return Err(invalid("nested native gameplay envelope"));
    }
    // Validate base before wrapping (also catches callers mutating public artifact bytes).
    super::production::StagedGeneration::stage(
        &base.server_artifact,
        &base.client_artifact,
        base.expectation(),
    )?;
    if let Some(items) = &input.item_profiles {
        qualify(items, MAX_ITEM_PROFILES)?;
    }
    if let Some(appearances) = &input.spell_appearances {
        if input.item_profiles.is_none() {
            return Err(invalid("native gameplay v3 requires item profiles"));
        }
        qualify(appearances, MAX_PROFILES)?;
    }
    let training_section = if let Some(training) = &input.build_training {
        if input.spell_appearances.is_none() {
            return Err(invalid("native gameplay v4 requires appearances"));
        }
        qualify(&training.profile, MAX_PROFILES)?;
        super::DefinitionRevisionRef::new(&training.content_revision)?;
        let profile = serde_json::from_slice(&training.profile.bytes)
            .map_err(|_| invalid("native gameplay training JSON"))?;
        let bytes = serde_json::to_vec(&TrainingEnvelope {
            content_revision: training.content_revision.clone(),
            profile,
            magnitude_policy: training.magnitude_policy,
        })
        .map_err(|_| invalid("native gameplay training envelope"))?;
        bounded(&bytes, MAX_PROFILES)?;
        Some(bytes)
    } else {
        None
    };
    if let Some(source) = &input.source_world {
        qualify(source, MAX_PROFILES)?;
    }
    if let Some(config) = &input.familiar_config {
        if training_section.is_none() {
            return Err(invalid("native gameplay v5 requires training"));
        }
        qualify(config, 4096)?;
    }
    if let Some(defenses) = &input.familiar_defenses {
        if input.familiar_config.is_none() {
            return Err(invalid("familiar defense requires explicit v5"));
        }
        qualify(defenses, 32 * 1024)?;
    }
    if let Some(wheel) = &input.wheel_profile {
        if input.familiar_config.is_none() {
            return Err(invalid("native gameplay Wheel requires explicit v5"));
        }
        qualify(wheel, 64 * 1024)?;
    }
    if let Some(progression) = &input.progression {
        if input.familiar_config.is_none() {
            return Err(invalid("native gameplay progression requires explicit v5"));
        }
        qualify(progression, MAX_PROGRESSION_SECTION_BYTES)?;
    }
    if let Some(keys) = &input.item_keys {
        if input.progression.is_none() {
            return Err(invalid("native gameplay Item key set requires progression"));
        }
        qualify(keys, MAX_PROFILES)?;
    }
    if let Some(loot) = &input.loot_tables {
        if input.item_keys.is_none() {
            return Err(invalid(
                "native gameplay loot section requires the Item key set",
            ));
        }
        qualify(loot, MAX_PROFILES)?;
    }
    let mut bytes = if has_cosmetics {
        MAGIC_V9
    } else if input.loot_tables.is_some() {
        MAGIC_V8
    } else if input.item_keys.is_some() {
        MAGIC_V7
    } else if input.progression.is_some() {
        MAGIC_V6
    } else if input.familiar_config.is_some() {
        MAGIC_V5
    } else if training_section.is_some() {
        MAGIC_V4
    } else if input.spell_appearances.is_some() {
        MAGIC_V3
    } else if input.item_profiles.is_some() {
        MAGIC_V2
    } else {
        MAGIC
    }
    .to_vec();
    for section in std::iter::once(base.server_artifact.as_slice())
        .chain(pins.iter().map(|p| p.bytes.as_slice()))
    {
        bytes.extend_from_slice(&(section.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(section));
        bytes.extend_from_slice(section);
    }
    if let Some(items) = &input.item_profiles {
        bytes.extend_from_slice(&(items.bytes.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&items.bytes));
        bytes.extend_from_slice(&items.bytes);
    }
    if let Some(appearances) = &input.spell_appearances {
        bytes.extend_from_slice(&(appearances.bytes.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&appearances.bytes));
        bytes.extend_from_slice(&appearances.bytes);
    }
    if let Some(training) = training_section {
        bytes.extend_from_slice(&(training.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&training));
        bytes.extend_from_slice(&training);
    }
    if let Some(config) = &input.familiar_config {
        let supplements = SupplementsEnvelope {
            market_admission_sha256: Some(market_catalogue::SOURCE_SHA256.to_owned()),
            native_map_profile: input.native_map_profile,
            familiar_config: String::from_utf8(config.bytes.clone())
                .map_err(|_| invalid("native gameplay config UTF8"))?,
            familiar_defenses: input
                .familiar_defenses
                .as_ref()
                .map(|pin| {
                    String::from_utf8(pin.bytes.clone())
                        .map_err(|_| invalid("native gameplay familiar defense UTF8"))
                })
                .transpose()?,
            wheel_profile: input
                .wheel_profile
                .as_ref()
                .map(|pin| {
                    String::from_utf8(pin.bytes.clone())
                        .map_err(|_| invalid("native gameplay Wheel UTF8"))
                })
                .transpose()?,
        };
        let section = serde_json::to_vec(&supplements)
            .map_err(|_| invalid("native gameplay supplements encoding"))?;
        bounded(&section, 128 * 1024)?;
        bytes.extend_from_slice(&(section.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&section));
        bytes.extend_from_slice(&section);
    }
    if let Some(progression) = &input.progression {
        bytes.extend_from_slice(&(progression.bytes.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&progression.bytes));
        bytes.extend_from_slice(&progression.bytes);
    }
    if let Some(keys) = &input.item_keys {
        bytes.extend_from_slice(&(keys.bytes.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&keys.bytes));
        bytes.extend_from_slice(&keys.bytes);
    }
    if let Some(loot) = &input.loot_tables {
        bytes.extend_from_slice(&(loot.bytes.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&loot.bytes));
        bytes.extend_from_slice(&loot.bytes);
    }
    if has_cosmetics {
        bytes.extend_from_slice(&(input.cosmetics.bytes.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&sha256(&input.cosmetics.bytes));
        bytes.extend_from_slice(&input.cosmetics.bytes);
    }
    bounded(&bytes, MAX_ARTIFACT_BYTES)?;
    decode(&bytes)?; // validate the full source policy, book and decoded creature policies now
    Ok(base.with_native_server_artifact(bytes))
}

pub struct DecodedNativeGameplay<'a> {
    pub baseline: &'a [u8],
    pub state: NativeGameplayState,
}
pub fn decode(bytes: &[u8]) -> Result<DecodedNativeGameplay<'_>, ContentError> {
    bounded(bytes, MAX_ARTIFACT_BYTES)?;
    if !is_envelope(bytes) {
        return Err(invalid("native gameplay discriminator"));
    }
    let mut cursor = MAGIC.len();
    let is_v9 = bytes.starts_with(MAGIC_V9);
    let is_v8 = bytes.starts_with(MAGIC_V8) || is_v9;
    let is_v7 = bytes.starts_with(MAGIC_V7) || is_v8;
    let is_v6 = bytes.starts_with(MAGIC_V6) || is_v7;
    let is_v5 = bytes.starts_with(MAGIC_V5) || is_v6;
    if !is_v5 && bytes.len() > 80 * 1024 * 1024 {
        return Err(invalid("native gameplay v4 bounds"));
    }
    let is_v4 = bytes.starts_with(MAGIC_V4) || is_v5;
    let is_v3 = bytes.starts_with(MAGIC_V3) || is_v4;
    if !is_v4 && bytes.len() > 72 * 1024 * 1024 {
        return Err(invalid("native gameplay v3 bounds"));
    }
    let is_v2 = bytes.starts_with(MAGIC_V2) || is_v3;
    if !is_v3 && bytes.len() > 64 * 1024 * 1024 {
        return Err(invalid("native gameplay v2 bounds"));
    }
    if !is_v2 && bytes.len() > 56 * 1024 * 1024 {
        return Err(invalid("native gameplay v1 bounds"));
    }
    let mut sections = Vec::with_capacity(if is_v9 {
        13
    } else if is_v8 {
        12
    } else if is_v7 {
        11
    } else if is_v6 {
        10
    } else if is_v5 {
        9
    } else if is_v4 {
        8
    } else if is_v3 {
        7
    } else if is_v2 {
        6
    } else {
        5
    });
    for limit in LIMITS
        .into_iter()
        .chain(is_v2.then_some(MAX_ITEM_PROFILES))
        .chain(is_v3.then_some(MAX_PROFILES))
        .chain(is_v4.then_some(MAX_PROFILES))
        .chain(is_v5.then_some(128 * 1024))
        .chain(is_v6.then_some(MAX_PROGRESSION_SECTION_BYTES))
        .chain(is_v7.then_some(MAX_PROFILES))
        .chain(is_v8.then_some(MAX_PROFILES))
        .chain(is_v9.then_some(native_cosmetics::MAX_BYTES))
    {
        let header_end = cursor
            .checked_add(36)
            .ok_or(ContentError::InvalidSectionBounds)?;
        let header = bytes
            .get(cursor..header_end)
            .ok_or(ContentError::InvalidSectionBounds)?;
        let len = u32::from_be_bytes(
            header[..4]
                .try_into()
                .map_err(|_| ContentError::InvalidSectionBounds)?,
        ) as usize;
        if len == 0 || len > limit {
            return Err(invalid("native gameplay section bounds"));
        }
        let end = header_end
            .checked_add(len)
            .ok_or(ContentError::InvalidSectionBounds)?;
        let section = bytes
            .get(header_end..end)
            .ok_or(ContentError::InvalidSectionBounds)?;
        if sha256(section).as_slice() != &header[4..] {
            return Err(ContentError::RevisionMismatch(
                "native gameplay section hash",
            ));
        }
        sections.push(section);
        cursor = end;
    }
    if cursor != bytes.len() || is_envelope(sections[0]) {
        return Err(invalid("native gameplay trailing or nested bytes"));
    }
    let catalog = executable_catalog::compile(sections[1], &hex(sha256(sections[1])))
        .map_err(|_| invalid("native gameplay executable catalog"))?;
    let selections = executable_catalog::compile_source_selection(
        sections[2],
        &hex(sha256(sections[2])),
        &catalog,
    )
    .map_err(|_| invalid("native gameplay source selections"))?;
    let book = catalog
        .clone()
        .into_spell_book_with_selections(&selections)
        .map_err(|_| invalid("native gameplay spell book"))?;
    let creatures: CreatureProfilesDocument = serde_json::from_slice(sections[3])
        .map_err(|_| invalid("native gameplay creature profiles"))?;
    let presentations: PresentationProfilesDocument = serde_json::from_slice(sections[4])
        .map_err(|_| invalid("native gameplay presentation profiles"))?;
    if creatures.schema != "OTERYN_NATIVE_CREATURE_PROFILES/v1"
        || presentations.schema != "OTERYN_NATIVE_PRESENTATION_PROFILES/v1"
        || creatures.records.len() > MAX_RECORDS
        || presentations.records.len() > MAX_RECORDS
    {
        return Err(invalid("native gameplay profile discriminator or bounds"));
    }
    let records = creature_policies(&creatures, &presentations)?;
    let creature_profile_fingerprints = raw_creature_profile_fingerprints(sections[3], &creatures)?;
    let items = if is_v2 {
        let items: ItemProfilesDocument = serde_json::from_slice(sections[5])
            .map_err(|_| invalid("native gameplay item profiles"))?;
        if items.schema != "OTERYN_NATIVE_ITEM_PROFILES/v1"
            || items.records.len() > MAX_ITEM_RECORDS
        {
            return Err(invalid(
                "native gameplay item profile discriminator or bounds",
            ));
        }
        let mut identities = BTreeSet::new();
        let mut production_identities = BTreeSet::new();
        let admitted: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../imports/crystalserver/bindings/items.json"
        ))
        .map_err(|_| invalid("native gameplay admitted item binding table"))?;
        let mut admitted: BTreeMap<String, super::project::ProjectV2SourceIdentityBinding> =
            admitted
                .get("bindings")
                .and_then(|v| v.as_array())
                .ok_or_else(|| invalid("native gameplay admitted item bindings"))?
                .iter()
                .map(|value| {
                    let binding: super::project::ProjectV2SourceIdentityBinding =
                        serde_json::from_value(value.clone())
                            .map_err(|_| invalid("native gameplay admitted item binding"))?;
                    Ok((binding.external_id.clone(), binding))
                })
                .collect::<Result<_, ContentError>>()?;
        let crystal_doors: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../imports/crystalserver/bindings/ordinary-doors.json"
        ))
        .map_err(|_| invalid("Crystal door item binding table"))?;
        for value in crystal_doors["bindings"]
            .as_array()
            .ok_or_else(|| invalid("Crystal door item bindings"))?
        {
            let binding: super::project::ProjectV2SourceIdentityBinding =
                serde_json::from_value(value.clone())
                    .map_err(|_| invalid("Crystal door item binding"))?;
            if admitted
                .insert(binding.external_id.clone(), binding)
                .is_some()
            {
                return Err(invalid("Crystal door item binding conflict"));
            }
        }
        // ITEMHOLD-Q: this existing canonical identity has no Crystal row. Its
        // own Wiki itemid/revision and admitted 15.30 appearance bind it exactly;
        // never fabricate a Crystal identity or admit a numeric-id fallback.
        let bottle_binding = ITEM_RULES.bottle_binding.clone();
        if admitted
            .insert(bottle_binding.external_id.clone(), bottle_binding)
            .is_some()
        {
            return Err(invalid("ITEMHOLD-Q Wiki identity collision"));
        }
        // Each Global Demonosaur Box has a separate Wiki and client appearance proof.
        for (id, key, proof) in [
            (
                ITEM_RULES.red_box[0].as_str(), ITEM_RULES.red_box[1].as_str(),
                include_bytes!("../../../../../tools/content-schema/native-gameplay/s06-red-box-profile.json").as_slice(),
            ),
            (
                ITEM_RULES.golden_box[0].as_str(), ITEM_RULES.golden_box[1].as_str(),
                include_bytes!("../../../../../tools/content-schema/native-gameplay/s06-golden-box-profile.json").as_slice(),
            ),
        ] {
            let proof: serde_json::Value = serde_json::from_slice(proof)
                .map_err(|_| invalid("S06 Demonosaur Box proof"))?;
            let binding: super::project::ProjectV2SourceIdentityBinding =
                serde_json::from_value(proof["records"][0]["production_binding"].clone())
                    .map_err(|_| invalid("S06 Demonosaur Box binding"))?;
            if binding.external_id != id
                || binding.target.key != key
                || admitted.insert(binding.external_id.clone(), binding).is_some()
            {
                return Err(invalid("S06 Demonosaur Box exact identity"));
            }
        }
        let loot_bindings: Vec<super::project::ProjectV2SourceIdentityBinding> =
            serde_json::from_slice(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/cloot2-wiki-item-bindings.json"
            ))
            .map_err(|_| invalid("creature loot Wiki identity"))?;
        for binding in loot_bindings {
            if admitted
                .insert(binding.external_id.clone(), binding)
                .is_some()
            {
                return Err(invalid("creature loot Wiki identity collision"));
            }
        }
        // Souvenirs without a Crystal identity are qualified by their own Global
        // item ID, revision and weight plus the matching client appearance.
        let souvenir_bindings: Vec<super::project::ProjectV2SourceIdentityBinding> =
            serde_json::from_slice(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/token-souvenir-wiki-bindings.json"
            ))
            .map_err(|_| invalid("token souvenir Wiki identity"))?;
        for binding in souvenir_bindings {
            if admitted
                .insert(binding.external_id.clone(), binding)
                .is_some()
            {
                return Err(invalid("token souvenir Wiki identity collision"));
            }
        }
        // W02: Crystal201189f items.cpp:163-174 indexes ItemType by the exact
        // appearance.id. Appearance48416 is independently captured by
        // boss_reward_item_profiles.py; the existing canonical identity is reused.
        // Its absent XML override retains Canary47df items.hpp:282,307 defaults.
        let sugar_corpse_binding = ITEM_RULES.sugar_corpse_binding.clone();
        if admitted
            .insert(
                sugar_corpse_binding.external_id.clone(),
                sugar_corpse_binding,
            )
            .is_some()
        {
            return Err(invalid("W02 Sugar corpse identity collision"));
        }
        // Crystal's retained Lua and appearance IDs bind these carried Items
        // and discharge targets outside the older binding inventory.
        for (bindings, refusal, collision) in [
            (
                &include_bytes!(
                    "../../../../../tools/content-schema/native-gameplay/cloot3-item-bindings.json"
                )[..],
                "CLOOT3 exact Item binding",
                "CLOOT3 Item binding collision",
            ),
            // Client Items that Global trades in Market and the donor XML omits.
            (
                &include_bytes!(
                    "../../../../../tools/content-schema/native-gameplay/market-ware-item-bindings.json"
                )[..],
                "Market ware exact Item binding",
                "Market ware Item binding collision",
            ),
        ] {
            let bindings: Vec<super::project::ProjectV2SourceIdentityBinding> =
                serde_json::from_slice(bindings).map_err(|_| invalid(refusal))?;
            for binding in bindings {
                if admitted
                    .insert(binding.external_id.clone(), binding)
                    .is_some()
                {
                    return Err(invalid(collision));
                }
            }
        }
        // Crystal 201189f8 appearances.dat and arbaziloth_fight.lua bind the
        // purple-fire projection to this exact Ground-only item identity.
        let arbaziloth_fire = ITEM_RULES.arbaziloth_fire.clone();
        if admitted
            .insert(arbaziloth_fire.external_id.clone(), arbaziloth_fire)
            .is_some()
        {
            return Err(invalid("Arbaziloth fire identity collision"));
        }
        #[derive(Deserialize)]
        struct CorpseSource {
            source_revision: String,
            new_item_bindings: Vec<u32>,
        }
        let corpse_source: CorpseSource = serde_json::from_str(FOURTH_QUARTER_CORPSE_SOURCE)
            .map_err(|_| invalid("fourth-quarter corpse binding facts"))?;
        for item in corpse_source.new_item_bindings {
            let binding = ProjectV2SourceIdentityBinding {
                source_key: "oteryn:source.crystalserver".to_owned(),
                source_revision: corpse_source.source_revision.clone(),
                identity_namespace: "ots/item_server_id".to_owned(),
                external_id: item.to_string(),
                target: ProjectV2DefinitionRef {
                    family: ProjectV2Family::Item,
                    key: format!("oteryn:item.tibia.i{item}"),
                    revision: "definition-r1".to_owned(),
                },
                disposition: ProjectV2SourceIdentityDisposition::Exact,
            };
            if admitted.insert(item.to_string(), binding).is_some() {
                return Err(invalid("fourth-quarter corpse binding collision"));
            }
        }
        // These exact bodies lack a historical XML binding. Their Crystal
        // appearance and the current client object agree on the server Item id.
        #[derive(Deserialize)]
        struct CorrectedCorpseBindings {
            crystal_revision: String,
            binding_corrections: BTreeMap<String, [u32; 2]>,
        }
        let corrected: CorrectedCorpseBindings = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/native-gameplay/ordinary-corpse-cohort.json"
        ))
        .map_err(|_| invalid("ordinary corpse binding corrections"))?;
        let mut extra = BTreeSet::from(ITEM_RULES.corpse_ids);
        extra.extend(
            corrected
                .binding_corrections
                .into_values()
                .map(|[_, item]| item)
                .filter(|item| !admitted.contains_key(&item.to_string())),
        );
        for external_id in extra {
            let binding = serde_json::from_value(serde_json::json!({
                "source_key": "oteryn:source.crystalserver",
                "source_revision": corrected.crystal_revision,
                "identity_namespace": "ots/item_server_id",
                "external_id": external_id.to_string(),
                "target": {"family": "Item", "key": format!("oteryn:item.tibia.i{external_id}"), "revision": "definition-r1"},
                "disposition": "EXACT"
            })).map_err(|_| invalid("ordinary corpse exact Item identity"))?;
            if admitted.insert(external_id.to_string(), binding).is_some() {
                return Err(invalid("ordinary corpse Item identity collision"));
            }
        }
        // The first and third loot slices independently qualify Spirited Soil.
        // Register it once above and require the two exact bindings to agree.
        let spirited_soil: super::project::ProjectV2SourceIdentityBinding =
            serde_json::from_slice(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/loot-slice-1-spirited-soil-binding.json"
            ))
            .map_err(|_| invalid("native gameplay Spirited Soil identity"))?;
        if admitted.get(&spirited_soil.external_id) != Some(&spirited_soil) {
            return Err(invalid("native gameplay Spirited Soil binding conflict"));
        }
        // Crystal 201189f items.xml binds the written 8747 to the exact 8748
        // appearance. The fixed variant has no separate XML override.
        let old_paper_binding = ITEM_RULES.old_paper_binding.clone();
        if admitted
            .insert(old_paper_binding.external_id.clone(), old_paper_binding)
            .is_some()
        {
            return Err(invalid("written old piece of paper binding collision"));
        }
        let cradle_profiles = qready1_cradle::profiles()?;
        for (id, record) in &cradle_profiles {
            if admitted
                .insert(id.clone(), record.production_binding.clone())
                .is_some()
            {
                return Err(invalid("M20 Cradle identity collision"));
            }
        }
        let candidate_bytes = include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/candidate-bindings/spell-items-candidate.json"
        );
        if hex(sha256(candidate_bytes))
            != "da75016a8948fe7e49279c6700acc6f6808b0f4890df89f4ad1048e4d738dd93"
        {
            return Err(invalid(
                "native gameplay candidate Item binding source hash",
            ));
        }
        let candidate: serde_json::Value = serde_json::from_slice(candidate_bytes)
            .map_err(|_| invalid("native gameplay candidate Item binding packet"))?;
        for value in candidate
            .get("bindings")
            .and_then(|v| v.as_array())
            .ok_or_else(|| invalid("native gameplay candidate Item bindings"))?
        {
            let binding: super::project::ProjectV2SourceIdentityBinding =
                serde_json::from_value(value.clone())
                    .map_err(|_| invalid("native gameplay candidate Item binding"))?;
            if admitted
                .insert(binding.external_id.clone(), binding)
                .is_some()
            {
                return Err(invalid("native gameplay candidate Item binding conflict"));
            }
        }
        let corpse_bindings: Vec<super::project::ProjectV2SourceIdentityBinding> =
            serde_json::from_slice(include_bytes!(
                "../../../../../imports/crystalserver/ordinary-corpses/bindings.json"
            ))
            .map_err(|_| invalid("native Crystal corpse Item bindings"))?;
        for binding in corpse_bindings {
            if admitted
                .insert(binding.external_id.clone(), binding)
                .is_some()
            {
                return Err(invalid("native Crystal corpse Item binding conflict"));
            }
        }
        authored_items::admit(&items, sections[5], &mut admitted)?;
        let mut source_reward_items = boss_reward_bindings::qualified_records()?;
        for record in &source_reward_items {
            let binding = &record.production_binding;
            if admitted
                .insert(binding.external_id.clone(), binding.clone())
                .is_some()
            {
                return Err(invalid("native boss reward exact binding conflict"));
            }
        }
        let movement_items = boss_movement_bindings::qualified_records()?;
        boss_movement_bindings::admit_exact_bindings(&mut admitted, &movement_items)?;
        source_reward_items.extend(movement_items);
        let terminal = boss_corpse_terminal::qualified_record()?;
        if admitted
            .insert(
                terminal.production_binding.external_id.clone(),
                terminal.production_binding.clone(),
            )
            .is_some()
        {
            return Err(invalid("native Elder corpse terminal binding conflict"));
        }
        source_reward_items.push(terminal);
        let m25_items = m25_corpse_items::qualified_records()?;
        m25_corpse_items::admit_exact_bindings(&mut admitted, &m25_items)?;
        source_reward_items.extend(m25_items);
        source_reward_items.extend(galthen_furniture::qualified_records()?);
        let galthen_source = galthen_loot::qualified_records()?;
        let galthen_global = galthen_loot::qualified_global_records(&galthen_source)?;
        source_reward_items.extend(galthen_source);
        // Exact Crystal 201189f8 corpse bodies missing from the older identity index.
        // The active profile still has to match the captured Ground custody.
        #[derive(Deserialize)]
        struct OrdinaryCorpseCapture {
            new_item_bindings: Vec<super::project::ProjectV2SourceIdentityBinding>,
            records: Vec<ItemProfileRecord>,
        }
        let ordinary_corpses: OrdinaryCorpseCapture = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/ordinary-corpse-slice2.json"
        ))
        .map_err(|_| invalid("native ordinary corpse source records"))?;
        for binding in ordinary_corpses.new_item_bindings {
            let record = ordinary_corpses
                .records
                .iter()
                .find(|record| record.production_binding == binding)
                .ok_or_else(|| invalid("native ordinary corpse source binding"))?;
            let mut expected = record.clone();
            if binding.external_id == ITEM_RULES.tentacle {
                // The fourth-quarter capture establishes that the shared
                // Tentacle body has no temporal policy.
                if admitted.get(&binding.external_id) != Some(&binding) {
                    return Err(invalid("native Tentacle corpse exact binding conflict"));
                }
                expected.semantics.temporal = super::ReferenceItemField::NotApplicable;
            } else if admitted
                .insert(binding.external_id.clone(), binding)
                .is_some()
            {
                return Err(invalid("native ordinary corpse exact binding conflict"));
            }
            source_reward_items.push(expected);
        }
        #[derive(Deserialize)]
        struct W4CorpseCapture {
            rootthing_bodies: Vec<W4Corpse>,
        }
        #[derive(Deserialize)]
        struct W4Corpse {
            record: ItemProfileRecord,
        }
        let w4: W4CorpseCapture = serde_json::from_slice(include_bytes!(
            "../../../../../imports/canary/w4-content.json"
        ))
        .map_err(|_| invalid("native W4 Rootthing corpse records"))?;
        for body in w4.rootthing_bodies {
            let binding = &body.record.production_binding;
            if admitted
                .insert(binding.external_id.clone(), binding.clone())
                .is_some()
            {
                return Err(invalid("native W4 Rootthing corpse binding conflict"));
            }
            source_reward_items.push(body.record);
        }
        let legacy_galthen_robes = galthen_loot::legacy_robes()?;
        let item_detail_weights: BTreeMap<String, u32> = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/item-detail-weight-facts.json"
        ))
        .map_err(|_| invalid("native Item Details weight facts"))?;
        let accepted_wares =
            market_catalogue::MarketCatalogue::load(market_catalogue::SOURCE_SHA256)?;
        for record in &items.records {
            let binding = &record.production_binding;
            if cradle_profiles
                .get(&binding.external_id)
                .is_some_and(|source| source != record)
            {
                return Err(invalid(
                    "M20 Cradle profile differs from its qualified source",
                ));
            }
            let external = binding
                .external_id
                .parse::<u32>()
                .map_err(|_| invalid("native gameplay item source identity"))?;
            if external == 0
                || external.to_string() != binding.external_id
                || admitted.get(&binding.external_id) != Some(binding)
                || record.production_definition.family != "Item"
                || record.production_definition.production_key != binding.target.key
                || record.production_definition.revision_ref != binding.target.revision
                || (record.authoring.item.key != format!("candidate:item/{external}")
                    && record.authoring.item.key != binding.target.key)
                || !production_identities.insert(binding.target.clone())
            {
                return Err(invalid("native gameplay item production binding"));
            }
            if let Some(expected) = source_reward_items
                .iter()
                .find(|expected| expected.production_binding.external_id == binding.external_id)
            {
                let compared = accepted_wares.without_ware_fact(record, expected);
                let record = compared.as_ref();
                if record != expected
                    && galthen_global.get(&binding.external_id) != Some(record)
                    && !legacy_galthen_robes.contains(record)
                {
                    // Accept the verified Global weight in addition to the historical
                    // donor record. Compare the entire profile in both cases.
                    use super::ReferenceItemField as F;
                    let refusal = || invalid("native boss reward complete source Item policy");
                    let weight = item_detail_weights
                        .get(&binding.external_id)
                        .copied()
                        .filter(|&weight| weight > 0)
                        .ok_or_else(refusal)?;
                    let mut corrected = expected.clone();
                    let F::Known(physical) = &mut corrected.semantics.physical else {
                        return Err(refusal());
                    };
                    if physical.weight != F::Known(0) {
                        return Err(refusal());
                    }
                    physical.weight = F::Known(weight);
                    // The Global appearance audit also names the conditional boss reward.
                    // Preserve the earlier weight-only profile and compare both in full.
                    if record != &corrected && binding.external_id == "43860" {
                        corrected.semantics.presentation =
                            F::Known(super::ReferenceItemPresentation {
                                name: F::Known("bag you covet".into()),
                                description: F::Unknown,
                            });
                    }
                    if record != &corrected {
                        return Err(refusal());
                    }
                }
            } else if binding.external_id == ITEM_RULES.arbaziloth_fire.external_id {
                use super::ReferenceItemField as F;
                if !record.admission.materializable
                    || record.admission.stack_class != NativeItemStackClass::NonStackable
                    || record.admission.legal_destinations != [NativeItemDestination::Ground]
                    || !matches!(&record.semantics.physical, F::Known(value)
                        if value.weight == F::Known(0)
                            && value.movable == F::Known(false)
                            && value.pickupable == F::Known(false))
                    || record.attributes.blocks_movement != Some(false)
                    || record.attributes.blocks_projectile != Some(false)
                    || record.production_binding_qualification.is_some()
                {
                    return Err(invalid("Arbaziloth fire Ground policy"));
                }
            } else if binding.external_id == ITEM_RULES.sugar_corpse_binding.external_id {
                use super::{ReferenceItemField as F, ReferenceItemType as Type};
                let semantics = &record.semantics;
                let attributes = &record.attributes;
                if !record.admission.materializable
                    || record.admission.stack_class != NativeItemStackClass::NonStackable
                    || record.admission.legal_destinations != [NativeItemDestination::Ground]
                    || !matches!(&semantics.physical, F::Known(p) if p.weight == F::Known(0)
                        && p.movable == F::Known(true) && p.pickupable == F::Known(false))
                    || !matches!(&semantics.classification, F::Known(c) if c.item_type == F::Known(Type::Container))
                    || !matches!(&semantics.stack, F::Known(s) if s.stackable == F::Known(false) && s.stack_max == F::NotApplicable)
                    || !matches!(&semantics.container, F::Known(c) if c.capacity == F::Known(ITEM_RULES.sugar_capacity))
                    || semantics.temporal != F::NotApplicable
                    || semantics.charges != F::NotApplicable
                    || record.production_binding_qualification.is_some()
                    || attributes.speed_bonus != Some(0)
                    || attributes.blocks_movement != Some(false)
                    || attributes.blocks_projectile != Some(false)
                    || attributes.immovable_block_solid != Some(false)
                    || attributes.has_height != Some(false)
                    || attributes.field_condition.is_some()
                    || attributes.field_replaceable.is_some()
                    || attributes.rune_consumption.is_some()
                    || !attributes.spell_augments.is_empty()
                {
                    return Err(invalid("W02 Sugar corpse source policy"));
                }
            } else if binding.external_id == ITEM_RULES.bottle_binding.external_id {
                use super::ReferenceItemField as F;
                let canonical: serde_json::Value = serde_json::from_slice(include_bytes!(
                    "../../../../../content/items/definitions/items-25500-25999.json"
                ))
                .map_err(|_| invalid("ITEMHOLD-Q canonical source"))?;
                let canonical = canonical["records"]
                    .as_array()
                    .and_then(|rows| {
                        rows.iter().find(|row| {
                            row["definition"]["identity"]["key"]
                                == ITEM_RULES.bottle_binding.target.key
                        })
                    })
                    .ok_or_else(|| invalid("ITEMHOLD-Q canonical identity"))?;
                let semantics: super::ReferenceItemSemantics =
                    serde_json::from_value(canonical["definition"]["semantics"].clone())
                        .map_err(|_| invalid("ITEMHOLD-Q canonical semantics"))?;
                let attrs = &record.attributes;
                if record.semantics != semantics
                    || !record.admission.materializable
                    || record.admission.stack_class != NativeItemStackClass::NonStackable
                    || record.admission.legal_destinations
                        != [
                            NativeItemDestination::CharacterInventory,
                            NativeItemDestination::Ground,
                        ]
                    || !matches!(&semantics.physical, F::Known(p) if p.weight == F::Known(ITEM_RULES.bottle_weight)
                        && p.movable == F::Known(true) && p.pickupable == F::Known(true))
                    || !matches!(&semantics.stack, F::Known(s) if s.stackable == F::Known(false))
                    || semantics.container != F::NotApplicable
                    || semantics.charges != F::NotApplicable
                    || semantics.temporal != F::NotApplicable
                    || semantics.fluid != F::NotApplicable
                    || record.production_binding_qualification.is_some()
                    || attrs.speed_bonus != Some(0)
                    || !attrs.spell_augments.is_empty()
                    || attrs.blocks_movement != Some(false)
                    || attrs.blocks_projectile != Some(false)
                    || attrs.immovable_block_solid != Some(false)
                    || attrs.field_condition.is_some()
                    || attrs.rune_consumption.is_some()
                    || attrs.field_replaceable.is_some()
                    || attrs.has_height != Some(false)
                {
                    return Err(invalid("ITEMHOLD-Q exact Wiki recipe"));
                }
            } else if binding.external_id == ITEM_RULES.ground_candidate {
                use super::ReferenceItemField as F;
                let F::Known(physical) = &record.semantics.physical else {
                    return Err(invalid("native gameplay40450 source physics"));
                };
                let F::Known(stack) = &record.semantics.stack else {
                    return Err(invalid("native gameplay40450 source stack"));
                };
                let F::Known(classification) = &record.semantics.classification else {
                    return Err(invalid("native gameplay40450 source classification"));
                };
                if record.production_binding_qualification.as_ref() != Some(&candidate)
                    || !record.admission.materializable
                    || record.admission.stack_class != NativeItemStackClass::NonStackable
                    || record.admission.legal_destinations != [NativeItemDestination::Ground]
                    || physical.weight != F::Known(0)
                    || physical.movable != F::Known(false)
                    || physical.pickupable != F::Known(false)
                    || stack.stackable != F::Known(false)
                    || classification.item_type != F::NotApplicable
                    || record.attributes.speed_bonus != Some(0)
                    || record.attributes.blocks_movement != Some(false)
                    || record.attributes.blocks_projectile != Some(false)
                    || record.attributes.immovable_block_solid != Some(false)
                    || record.attributes.field_condition.is_some()
                    || record.attributes.rune_consumption.is_some()
                    || !record.attributes.spell_augments.is_empty()
                    || record.attributes.field_replaceable.is_some()
                    || record.attributes.has_height.is_some_and(|height| height)
                {
                    return Err(invalid(
                        "native gameplay40450 closed candidate source policy",
                    ));
                }
            } else if record.production_binding_qualification.is_some()
                && binding.source_key != authored_items::SOURCE
            {
                return Err(invalid("native gameplay unexpected Item candidate proof"));
            }
            exact(&binding.target, ProjectV2Family::Item)?;
            if !matches!(
                (
                    record.attributes.always_on_top,
                    record.attributes.always_on_top_order
                ),
                (None, None) | (Some(false), Some(0)) | (Some(true), Some(1..=3))
            ) {
                return Err(invalid("native gameplay item top-order source facts"));
            }
            // WRITE0-RL-01: text belongs to a single item. Unmaterializable map
            // carriers may retain unknown stack facts; they grant no mint permission.
            if let super::ReferenceItemField::Known(text) = &record.semantics.readable_writeable {
                use super::ReferenceItemField as F;
                if text.writeable == F::Known(true)
                    && (text.readable != F::Known(true)
                        || record.admission.stack_class != NativeItemStackClass::NonStackable
                        || !matches!(text.max_text_length, F::Known(1..=4_000))
                        || matches!(&record.semantics.stack, F::Known(stack)
                            if stack.stackable == F::Known(true))
                        || (record.admission.materializable
                            && !matches!(&record.semantics.stack, F::Known(stack)
                                if stack.stackable == F::Known(false))))
                {
                    return Err(invalid("native gameplay writable item bounds or stack"));
                }
            }
            if record.attributes.rune_consumption.is_some() {
                use super::{ReferenceItemField as F, ReferenceItemType};
                if !matches!(&record.semantics.classification,
                    F::Known(classification) if classification.item_type == F::Known(ReferenceItemType::Rune))
                {
                    return Err(invalid("native gameplay Rune consumption classification"));
                }
            }
            if let Some(field) = &record.attributes.field_condition {
                field
                    .validate_for(&field.source.server, external)
                    .map_err(|_| invalid("native gameplay item field source recipe"))?;
            }
            use super::item_spell_augments::{ItemSpellAugmentKind, MAX_ITEM_SPELL_AUGMENTS};
            if record.attributes.spell_augments.len() > MAX_ITEM_SPELL_AUGMENTS
                || record.attributes.spell_augments.iter().any(|augment| {
                    augment.spell.is_empty()
                        || augment.spell.len() > 128
                        || augment.spell != augment.spell.to_ascii_lowercase()
                        || !augment
                            .spell
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b == b' ' || b == b'\'')
                        || augment.value
                            > match augment.kind {
                                ItemSpellAugmentKind::Cooldown => 86_400_000,
                                _ => 100_000,
                            }
                })
            {
                return Err(invalid("native gameplay Item spell augment bounds"));
            }
            exact(&record.authoring.item, ProjectV2Family::Item)?;
            super::project::validate_native_gameplay_item(&record.authoring)
                .map_err(|_| invalid("native gameplay item authoring"))?;
            if !identities.insert(record.authoring.item.clone()) {
                return Err(invalid("native gameplay duplicate item profile"));
            }
            // The same closed semantic validator used by the Reference linker.
            super::reference_playable::validate_native_item_semantics(&record.semantics)?;
            if record.admission.legal_destinations.is_empty()
                || record.admission.legal_destinations.len() > 2
                || record
                    .admission
                    .legal_destinations
                    .windows(2)
                    .any(|w| w[0] >= w[1])
            {
                return Err(invalid("native gameplay item admission destinations"));
            }
            if record
                .admission
                .legal_destinations
                .contains(&NativeItemDestination::CharacterInbox)
            {
                use super::ReferenceItemField as F;
                if record.production_definition.family != "Item"
                    || record.production_definition.production_key != CUSTODY.hireling_lamp
                    || !record.admission.materializable
                    || record.admission.stack_class != NativeItemStackClass::NonStackable
                    || record.admission.legal_destinations
                        != [NativeItemDestination::CharacterInbox]
                    || !matches!(&record.semantics.physical,
                        F::Known(physical) if physical.movable == F::Known(false))
                    || !matches!(&record.semantics.stack,
                        F::Known(stack) if stack.stackable == F::Known(false))
                {
                    return Err(invalid("native gameplay closed Hireling Inbox destination"));
                }
            }
        }
        // WRITE-0 §5.3 / owner decision 25: a write-once transform ends in
        // an explicitly readable, nonwritable definition of this same pin.
        // Checking the complete set also rejects missing targets and cycles.
        for record in &items.records {
            use super::ReferenceItemField as F;
            let F::Known(text) = &record.semantics.readable_writeable else {
                continue;
            };
            let F::Known(target) = &text.write_once_target else {
                continue;
            };
            if text.writeable != F::Known(true)
                || !items.records.iter().any(|candidate| {
                    candidate.production_definition.production_key == target.key
                        && candidate.production_definition.revision_ref == target.revision
                        && matches!(&candidate.semantics.readable_writeable,
                            F::Known(fixed) if fixed.readable == F::Known(true)
                                && fixed.writeable == F::Known(false)
                                && fixed.write_once_target == F::NotApplicable)
                })
            {
                return Err(invalid("native gameplay write-once target is not fixed"));
            }
        }
        Some(items)
    } else {
        None
    };
    let source_digest = sha256(bytes);
    let appearances = if is_v3 {
        let compiled = super::native_spell_appearances::compile(sections[6], source_digest)?;
        for (creature, look_type) in compiled.creature_links() {
            if !creatures
                .records
                .iter()
                .any(|r| &r.profile.target == creature)
                || !records.iter().any(|p| {
                    p.definition_key == creature.key
                        && p.definition_revision == creature.revision
                        && p.outfit_appearance() == Some(look_type)
                })
            {
                return Err(invalid("native gameplay appearance creature binding"));
            }
        }
        for policy in &records {
            if policy.flags.illusionable
                && policy.outfit_appearance().is_some()
                && compiled
                    .for_creature(&policy.definition_key, &policy.definition_revision)
                    .is_none()
            {
                return Err(invalid(
                    "native gameplay missing illusionable creature appearance",
                ));
            }
        }
        Some(compiled)
    } else {
        None
    };
    let (training, magnitude_policy) = if is_v4 {
        let envelope: TrainingEnvelope = serde_json::from_slice(sections[7])
            .map_err(|_| invalid("native gameplay training section"))?;
        super::DefinitionRevisionRef::new(&envelope.content_revision)?;
        let bytes = serde_json::to_vec(&envelope.profile)
            .map_err(|_| invalid("native gameplay training profile"))?;
        (
            Some(
                crate::content::training_formula::CompiledTrainingFormula::from_profile(
                    &bytes,
                    &envelope.content_revision,
                )
                .map_err(|_| invalid("native gameplay training qualification"))?,
            ),
            envelope.magnitude_policy,
        )
    } else {
        (
            None,
            oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::Strict,
        )
    };
    let mut market_catalogue = None;
    let (familiar_config, familiar_defenses, wheel_profile, native_map_profile) = if is_v5 {
        let envelope: SupplementsEnvelope = serde_json::from_slice(sections[8])
            .map_err(|_| invalid("native gameplay source supplements"))?;
        let config = super::spell_familiar_config::CompiledFamiliarConfig::from_active_artifact(
            envelope.familiar_config.as_bytes(),
            source_digest,
        )
        .map_err(|_| invalid("native gameplay familiar configuration"))?;
        let wheel = envelope
            .wheel_profile
            .as_ref()
            .map(|bytes| {
                super::spell_wheel_profile::CompiledWheelProfile::from_active_artifact(
                    bytes.as_bytes(),
                    source_digest,
                )
                .map_err(|_| invalid("native gameplay Wheel source profile"))
            })
            .transpose()?;
        let defenses = envelope
            .familiar_defenses
            .as_ref()
            .map(|bytes| {
                super::spell_familiar_defenses::CompiledFamiliarDefenses::from_active_artifact(
                    bytes.as_bytes(),
                    source_digest,
                    &records,
                )
                .map_err(|_| invalid("native gameplay familiar source defense"))
            })
            .transpose()?;
        market_catalogue = envelope
            .market_admission_sha256
            .as_deref()
            .map(market_catalogue::MarketCatalogue::load)
            .transpose()?;
        (Some(config), defenses, wheel, envelope.native_map_profile)
    } else {
        (None, None, None, NativeGameplayMapProfile::AcceptedEntryR1)
    };
    let progression = if is_v6 {
        Some(Arc::new(CharacterProgressionContent::decode(sections[9])?))
    } else {
        None
    };
    let item_index = if is_v7 {
        Some(Arc::new(super::item_ref::ItemDefinitionIndex::decode(
            sections[10],
        )?))
    } else {
        None
    };
    // An older pin carries no loot section: every creature then has no loot binding.
    let mut loot = is_v8
        .then(|| super::creature_reward::LootTablesSection::decode(sections[11], &creatures))
        .transpose()?;
    if let (Some(loot), Some(items)) = (&mut loot, &items) {
        apply_loot_item_stack_policies(loot, items);
    }
    let reward_table = Arc::new(
        super::creature_reward::CreatureRewardTable::from_pin_with_native_corpses(
            &creatures,
            loot.as_ref(),
            items.as_ref(),
        )
        .with_qualified_creature_health(&records)?
        .with_daily_boss_equipment(items.as_ref())
        .with_encounter_items(items.as_ref()),
    );
    let cosmetics = if is_v9 {
        let mut cosmetics = native_cosmetics::decode(sections[12])?
            .ok_or_else(|| invalid("native gameplay v9 cosmetics unavailable"))?;
        cosmetics.source_digest = source_digest;
        Some(cosmetics)
    } else {
        None
    };
    let mut policies = CompiledCreaturePolicies::from_active_artifact(source_digest, records)
        .map_err(|_| invalid("native gameplay creature policy table"))?;
    policies.bind_registration_names(&creatures);
    policies.bind_spawn_eligibility(&creatures);
    policies.bind_soul_war_health_callbacks(&creatures);
    Ok(DecodedNativeGameplay {
        baseline: sections[0],
        state: NativeGameplayState {
            cosmetics,
            progression,
            item_index,
            reward_table,
            native_map_profile,
            source_digest,
            encoded: Arc::from(bytes),
            book: Arc::new(book),
            catalog: Arc::new(catalog),
            policies,
            creature_places: Arc::new(places_by_key(&creatures)),
            creature_outfits: Arc::new(creature_outfits(&creatures, &presentations)?),
            creatures,
            creature_profile_fingerprints,
            presentations,
            items: items.map(IndexedItemProfiles::new).map(Arc::new),
            market_catalogue,
            appearances,
            training,
            magnitude_policy,
            familiar_config,
            familiar_defenses,
            wheel_profile,
        },
    })
}
fn places_by_key(creatures: &CreatureProfilesDocument) -> BTreeMap<String, Vec<usize>> {
    let mut places = BTreeMap::<String, Vec<usize>>::new();
    for (place, record) in creatures.records.iter().enumerate() {
        places
            .entry(record.profile.target.key.clone())
            .or_default()
            .push(place);
    }
    places
}
fn exact(reference: &ProjectV2DefinitionRef, family: ProjectV2Family) -> Result<(), ContentError> {
    if reference.family != family {
        return Err(invalid("native gameplay exact profile family"));
    }
    super::ProductionKey::new(&reference.key)?;
    super::DefinitionRevisionRef::new(&reference.revision)?;
    Ok(())
}
fn condition(text: &str) -> Result<ConditionType, ContentError> {
    Ok(match text {
        "drunk" => ConditionType::Status(StatusKind::Drunk),
        "invisible" | "invisibility" => ConditionType::Invisible,
        "haste" => ConditionType::Haste,
        "paralysis" | "paralyze" => ConditionType::Paralysis,
        "poison" | "earth" => ConditionType::DamageOverTime(DotElement::Poison),
        "fire" => ConditionType::DamageOverTime(DotElement::Fire),
        "energy" => ConditionType::DamageOverTime(DotElement::Energy),
        "bleeding" | "bleed" | "physical" => ConditionType::DamageOverTime(DotElement::Bleeding),
        "drown" => ConditionType::DamageOverTime(DotElement::Drown),
        "freezing" | "ice" => ConditionType::DamageOverTime(DotElement::Freezing),
        "dazzled" | "holy" => ConditionType::DamageOverTime(DotElement::Dazzled),
        "cursed" | "death" => ConditionType::DamageOverTime(DotElement::Cursed),
        "food_regeneration" => ConditionType::FoodRegeneration,
        "recovery" => ConditionType::Recovery,
        "mana_shield" => ConditionType::ManaShield,
        "light" => ConditionType::Light,
        "attributes" => ConditionType::Attributes,
        "outfit" => ConditionType::Outfit,
        _ => return Err(invalid("native gameplay unsupported condition immunity")),
    })
}
// tools/content-schema/encounters/import_boss_levers.py:68-69,135 hashes canonical original records,
// including explicit nulls. Typed serialization may omit those facts. Keep the
// original-byte typed validation above: decoding Value alone loses duplicate fields.
fn raw_creature_profile_fingerprints(
    bytes: &[u8],
    creatures: &CreatureProfilesDocument,
) -> Result<BTreeMap<String, [u8; 32]>, ContentError> {
    let document: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|_| invalid("native gameplay creature source identity"))?;
    let records = document
        .get("records")
        .and_then(serde_json::Value::as_array)
        .filter(|records| records.len() == creatures.records.len() && records.len() <= MAX_RECORDS)
        .ok_or_else(|| invalid("native gameplay creature source identity"))?;
    let mut fingerprints = BTreeMap::new();
    for (raw, typed) in records.iter().zip(&creatures.records) {
        let canonical = serde_json::to_vec(raw)
            .map_err(|_| invalid("native gameplay creature source identity"))?;
        if fingerprints
            .insert(typed.profile.target.key.clone(), sha256(&canonical))
            .is_some()
        {
            return Err(invalid("native gameplay duplicate creature"));
        }
    }
    Ok(fingerprints)
}

fn creature_outfits(
    creatures: &CreatureProfilesDocument,
    presentations: &PresentationProfilesDocument,
) -> Result<BTreeMap<String, CreatureOutfit>, ContentError> {
    use super::{ProjectV2AttachmentSlot as Attachment, ProjectV2PaletteSlot as Palette};
    let mut worn = BTreeMap::new();
    for profile in &presentations.records {
        let ProjectV2AuthoringProfileData::Presentation(value) = &profile.data else {
            continue;
        };
        let mut outfit = CreatureOutfit::default();
        for binding in &value.palette_bindings {
            let place = match binding.slot {
                Palette::Head => 0,
                Palette::Body => 1,
                Palette::Legs => 2,
                Palette::Feet => 3,
                Palette::MountHead
                | Palette::MountBody
                | Palette::MountLegs
                | Palette::MountFeet => continue,
            };
            outfit.colours[place] = binding
                .asset_binding
                .strip_prefix("canary.appearance:palette/")
                .and_then(|colour| colour.parse().ok())
                .ok_or(invalid("native gameplay outfit colour"))?;
        }
        for binding in &value.attachment_bindings {
            if binding.slot == Attachment::Addon {
                outfit.addons |= match binding.asset_binding.rsplit_once("/addon-") {
                    Some((_, "1")) => 1,
                    Some((_, "2")) => 2,
                    _ => return Err(invalid("native gameplay outfit addon")),
                };
            }
        }
        if outfit != CreatureOutfit::default() {
            worn.insert(&profile.target, outfit);
        }
    }
    Ok(creatures
        .records
        .iter()
        .filter_map(|record| {
            let outfit = worn.get(&record.presentation)?;
            Some((record.profile.target.key.clone(), *outfit))
        })
        .collect())
}

fn creature_policies(
    creatures: &CreatureProfilesDocument,
    presentations: &PresentationProfilesDocument,
) -> Result<Vec<CompiledCreaturePolicy>, ContentError> {
    if creatures
        .source_definitions_sha256
        .as_ref()
        .is_some_and(|value| {
            value.len() != 64
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
    {
        return Err(invalid(
            "native gameplay source definition membership digest",
        ));
    }
    let mut appearance = BTreeMap::new();
    for profile in &presentations.records {
        super::project::validate_native_gameplay_profile(profile)
            .map_err(|_| invalid("native gameplay invalid V2 presentation authoring"))?;
        exact(&profile.target, ProjectV2Family::Presentation)?;
        let ProjectV2AuthoringProfileData::Presentation(value) = &profile.data else {
            return Err(invalid("native gameplay presentation profile kind"));
        };
        let (look, object) = match (&value.asset_binding, value.selection) {
            (Some(token), None | Some(ProjectV2AppearanceSelection::OwnerFamiliarLook)) => {
                let (suffix, is_object) =
                    if let Some(suffix) = token.strip_prefix("canary.appearance:outfit/") {
                        (suffix, false)
                    } else if let Some(suffix) = token.strip_prefix("canary.appearance:object/") {
                        if value.selection.is_some() {
                            return Err(invalid("native gameplay object appearance selection"));
                        }
                        (suffix, true)
                    } else {
                        return Err(invalid("native gameplay unsupported appearance binding"));
                    };
                let look = suffix
                    .parse::<u32>()
                    .map_err(|_| invalid("native gameplay appearance binding"))?;
                if look == 0 || suffix != look.to_string() {
                    return Err(invalid("native gameplay noncanonical appearance binding"));
                }
                if is_object {
                    (0, Some(look))
                } else {
                    (look, None)
                }
            }
            (None, Some(ProjectV2AppearanceSelection::Invisible)) => (0, None),
            _ => return Err(invalid("native gameplay missing or conflicting appearance")),
        };
        if appearance
            .insert(profile.target.clone(), (look, object))
            .is_some()
        {
            return Err(invalid("native gameplay duplicate presentation"));
        }
    }
    let mut seen = BTreeSet::new();
    let mut records = Vec::new();
    for record in &creatures.records {
        if record
            .registration_name
            .as_ref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(invalid("native gameplay empty creature registration name"));
        }
        validate_source_item_abilities(record)?;
        validate_attack_definitions(record)?;
        super::project::validate_native_gameplay_profile(&record.profile)
            .map_err(|_| invalid("native gameplay invalid V2 creature authoring"))?;
        exact(&record.profile.target, ProjectV2Family::Creature)?;
        exact(&record.presentation, ProjectV2Family::Presentation)?;
        if !seen.insert(record.profile.target.key.clone()) {
            return Err(invalid("native gameplay duplicate creature"));
        }
        let ProjectV2AuthoringProfileData::Creature(value) = &record.profile.data else {
            return Err(invalid("native gameplay creature profile kind"));
        };
        let details = value.details.as_ref().ok_or(invalid(
            "native gameplay legacy creature lacks complete details",
        ))?;
        let maximum_health = value
            .health
            .and_then(|v| i64::try_from(v).ok())
            .filter(|v| *v > 0)
            .ok_or(invalid("native gameplay creature health"))?;
        let maximum_health = super::native_soul_war_callbacks::effective_creature_health(
            creatures,
            record,
            maximum_health,
        )?;
        let base_speed = value
            .speed
            .and_then(|v| i32::try_from(v).ok())
            .ok_or(invalid("native gameplay creature speed"))?;
        if details.critical_chance_ppm > 1_000_000
            || details
                .condition_immunities
                .windows(2)
                .any(|p| p[0] >= p[1])
        {
            return Err(invalid("native gameplay creature details"));
        }
        let condition_immunities = details
            .condition_immunities
            .iter()
            .map(|c| condition(c))
            .collect::<Result<Vec<_>, _>>()?;
        let (outfit_look_type, object_look_type) = *appearance.get(&record.presentation).ok_or(
            invalid("native gameplay exact creature presentation missing"),
        )?;
        if object_look_type.is_some() && details.summoning.is_familiar {
            return Err(invalid(
                "native gameplay object appearance incompatible creature flags",
            ));
        }
        let preferred_distance = if let Some(profile) = &record.behavior {
            exact(&profile.target, ProjectV2Family::Behavior)?;
            super::project::validate_native_gameplay_profile(profile)
                .map_err(|_| invalid("native gameplay creature behavior"))?;
            let ProjectV2AuthoringProfileData::Behavior(value) = &profile.data else {
                return Err(invalid("native gameplay behavior kind"));
            };
            if let Some(melee) = &record.monster_melee {
                melee.validate(value)?;
            }
            Some(u32::from(value.targeting.target_distance_tiles))
        } else {
            if record.monster_melee.is_some() {
                return Err(invalid("native gameplay monster melee lacks behavior"));
            }
            None
        };
        let forge_difficulty = value.bestiary.as_ref().and_then(|bestiary| {
            let difficulty = match bestiary.difficulty.as_str() {
                "trivial" => 1,
                "easy" => 2,
                "medium" => 4,
                "hard" => 6,
                "challenging" => 8,
                _ => return None,
            };
            let hostile = record.behavior.as_ref().is_some_and(|profile| {
                matches!(&profile.data, ProjectV2AuthoringProfileData::Behavior(b) if b.targeting.hostile)
            });
            (details.system_eligibility.forge
                && bestiary.occurrence.as_deref() == Some("common")
                && !details.system_eligibility.reward_boss
                && !details.summoning.is_familiar
                && value.familiar.is_none()
                && value.bosstiary.is_none()
                && details.bosstiary.is_none()
                && details.reward_encounter.is_none()
                && details.flags.attackable
                && details.corpse_item.is_some()
                && value.experience.is_some_and(|xp| xp > 0)
                && hostile).then_some(difficulty)
        });
        records.push(CompiledCreaturePolicy {
            forge_difficulty,
            preferred_distance,
            reward_boss: Some(details.system_eligibility.reward_boss),
            blocked_by_nearby_players: details.spawn_eligibility.blocked_by_nearby_players,
            defense: Some(details.defense),
            armor: value.armor,
            mitigation: value.mitigation.map(|v| {
                crate::content::creature_policy::CreatureExactRatio {
                    numerator: v.numerator,
                    denominator: v.denominator,
                }
            }),
            resistances: value
                .resistances
                .iter()
                .map(|v| crate::content::creature_policy::CreatureResistance {
                    damage_type: v.damage_type.clone(),
                    percent: crate::content::creature_policy::CreatureExactRatio {
                        numerator: v.percent.numerator,
                        denominator: v.percent.denominator,
                    },
                })
                .collect(),
            damage_immunities: value.immunities.clone(),
            healing_from_damage: details
                .healing_from_damage
                .iter()
                .map(|v| crate::content::creature_policy::CreatureResistance {
                    damage_type: v.damage_type.clone(),
                    percent: crate::content::creature_policy::CreatureExactRatio {
                        numerator: v.percent.numerator,
                        denominator: v.percent.denominator,
                    },
                })
                .collect(),
            flags: crate::content::creature_policy::CreatureFlags {
                attackable: details.flags.attackable,
                illusionable: details.flags.illusionable,
                health_hidden: details.flags.health_hidden,
            },
            definition_key: record.profile.target.key.clone(),
            definition_revision: record.profile.target.revision.clone(),
            display_name: details.display_name.clone(),
            maximum_health,
            base_speed,
            outfit_look_type,
            object_look_type,
            summonable: details.summoning.summonable,
            convinceable: details.summoning.convinceable,
            mana_cost: details.summoning.mana_cost,
            is_familiar: details.summoning.is_familiar,
            condition_immunities,
        });
    }
    Ok(records)
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
    pub mod cosmetics_fixture;
    pub mod drome_wave;
    use super::*;
    use crate::content::production::test_source;
    use crate::content::{
        ContentActivationController, NativeEntryActivationIssuance, NodeBootQuiescence,
        activate_native_entry_room_with_gameplay, qualify_native_entry_room_with_gameplay,
    };
    pub(super) fn pinned(bytes: &[u8]) -> PinnedGameplayBytes {
        PinnedGameplayBytes {
            bytes: bytes.to_vec(),
            sha256: hex(sha256(bytes)),
        }
    }

    pub(super) fn input() -> NativeGameplayInput {
        NativeGameplayInput {
            cosmetics: NativeGameplayInput::unavailable_cosmetics(),
            native_map_profile: NativeGameplayMapProfile::AcceptedEntryR1,
            catalog: pinned(include_bytes!(
                "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
            )),
            source_selection: pinned(include_bytes!(
                "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-source-selection.json"
            )),
            creature_profiles: pinned(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/creature_profiles.json"
            )),
            presentation_profiles: pinned(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/presentation_profiles.json"
            )),
            item_profiles: None,
            spell_appearances: None,
            build_training: None,
            familiar_config: None,
            familiar_defenses: None,
            wheel_profile: None,
            source_world: None,
            progression: None,
            item_keys: None,
            loot_tables: None,
        }
    }

    pub(super) fn v6_input() -> NativeGameplayInput {
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(
            br#"{"schema":"OTERYN_NATIVE_ITEM_PROFILES/v1","records":[]}"#,
        ));
        supplied.spell_appearances = Some(pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/spell_appearances.json"
        )));
        supplied.build_training = Some(NativeTrainingInput {
            profile: pinned(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/build-training.json"
            )),
            content_revision: "build-content-r1".into(),
            magnitude_policy:
                oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::Strict,
        });
        supplied.familiar_config = Some(pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/familiar-config.json"
        )));
        supplied.wheel_profile = Some(pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/wheel-profile.json"
        )));
        supplied
    }

    /// The V6 input (with progression), plus `item_keys` as its Item key set, which selects V7.
    pub(super) fn v7_input(item_keys: Option<&[u8]>) -> NativeGameplayInput {
        let mut supplied = v6_input();
        supplied.progression = Some(pinned(
            &super::super::character_progression_content::test_support::section_bytes(),
        ));
        supplied.item_keys = item_keys.map(pinned);
        supplied
    }

    /// A controller with the native gameplay generation activated at node boot: V7 with
    /// `item_keys` as its pinned Item key set section, or V6 without one.
    pub fn activated_with_item_keys(item_keys: Option<&[u8]>) -> ContentActivationController {
        let world = test_source(1).unwrap().world_id;
        let supplied = v7_input(item_keys);
        let room = qualify_native_entry_room_with_gameplay(world, &supplied).unwrap();
        let issuance = NativeEntryActivationIssuance {
            world_id: world,
            activation_sequence: 1,
            server_artifact_digest: room.compiled().server_digest(),
            client_artifact_digest: room.compiled().client_digest(),
            frame_binding_digest: room.frame_binding().digest(),
        };
        let mut controller = ContentActivationController::new();
        activate_native_entry_room_with_gameplay(
            &mut controller,
            &NodeBootQuiescence::before_channel_runtime(),
            world,
            &issuance,
            &supplied,
        )
        .unwrap();
        controller
    }

    mod activation_fixture;
    pub use activation_fixture::{
        activated_boss_slot_loot_fixture, activated_corpse_free_rat_fixture,
        activated_loop_monster, activated_loop_monster_missing_child,
        activated_nested_reward_boss_fixture, activated_reward_boss_corpse_capacity_fixture,
        activated_reward_boss_fixture, activated_with_custom_loot_tables,
        activated_with_loot_tables, loop_monster_inner_digest, try_activate_input,
    };
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
    use super::test_support::*;
    use super::*;
    use crate::content::production::{StagedGeneration, test_source};
    use crate::content::{
        ContentActivationController, NativeEntryActivationIssuance, NodeBootQuiescence,
        activate_native_entry_room_with_gameplay, qualify_native_entry_room,
        qualify_native_entry_room_with_gameplay,
    };
    use serde_json::Value;

    #[test]
    fn creature_records_by_key_are_the_ones_a_full_scan_finds()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = test_source(1)?.world_id;
        let supplied = NativeGameplayInput::from_manifest(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json"),
        )?;
        let (controller, _) = test_support::try_activate_input(world, &supplied)
            .map_err(|error| format!("{error:?}"))?;
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("active NativeGameplay")?;
        let records = &native.creature_profiles().records;
        assert!(!records.is_empty());
        for record in records {
            let target = &record.profile.target;
            assert!(
                native
                    .creature_records(&target.key)
                    .map(std::ptr::from_ref)
                    .eq(records
                        .iter()
                        .filter(|other| other.profile.target.key == target.key)
                        .map(std::ptr::from_ref))
            );
            let found = native.creature_record_at(&target.key, &target.revision);
            let scanned = records.iter().find(|other| {
                other.profile.target.key == target.key
                    && other.profile.target.revision == target.revision
            });
            assert_eq!(
                found.map(std::ptr::from_ref),
                scanned.map(std::ptr::from_ref)
            );
            assert!(native.creature_record_at(&target.key, "absent").is_none());
        }
        assert_eq!(native.creature_records("oteryn:creature.absent").count(), 0);
        Ok(())
    }

    #[test]
    fn spell_lookup_preserves_crystal_registration_names() -> Result<(), Box<dyn std::error::Error>>
    {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json");
        let fixture = callback_native_policy_fixture_at(&path)?;
        let input = NativeGameplayInput::from_manifest(&path)?;
        let appearances = super::super::native_spell_appearances::compile(
            &input.spell_appearances.ok_or("spell appearances")?.bytes,
            fixture.source_digest(),
        )?;
        let mut failures = Vec::new();
        for (name, suffix, summonable, illusion_bound) in [
            ("Bear", "bear", true, true),
            ("Bug", "bug", true, true),
            ("Nomad", "nomad", true, false),
            ("Orc", "orc", true, true),
            ("Pig", "pig", true, true),
            ("Spider", "spider", true, true),
            ("Wasp", "wasp", true, true),
            ("Wolf", "wolf", true, true),
            ("Purple Butterfly", "purple_butterfly", false, true),
        ] {
            let Some(policy) = fixture.policies().by_registration_name(name) else {
                failures.push(format!("{name}: missing or ambiguous registration"));
                continue;
            };
            assert_eq!(policy.definition_key, format!("oteryn:creature.{suffix}"));
            assert_eq!(policy.summonable, summonable, "{name}");
            assert_eq!(
                appearances
                    .for_creature(&policy.definition_key, &policy.definition_revision)
                    .is_some(),
                illusion_bound,
                "{name}",
            );
            if name == "Purple Butterfly" {
                assert_eq!(policy.display_name, "Butterfly");
            }
        }
        assert!(failures.is_empty(), "{failures:?}");
        for (name, key) in [
            ("Rat", "canary:creature/rat"),
            ("Skeleton", "canary:creature/skeleton"),
        ] {
            let mut matches = fixture.policies().matching_registration_name(name);
            let first = matches.next().ok_or("canary registration")?;
            assert_eq!(first.definition_key, key);
            assert!(matches.next().is_some());
            assert!(
                appearances
                    .for_creature(&first.definition_key, &first.definition_revision)
                    .is_some()
            );
        }
        Ok(())
    }

    fn global_item_details(ids: &[u64]) -> Result<BTreeMap<u64, Value>, ContentError> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl");
        let capture = std::fs::read_to_string(path).map_err(|_| invalid("Global Item capture"))?;
        let mut details = BTreeMap::new();
        for line in capture.lines() {
            let row: Value = serde_json::from_str(line).map_err(|_| invalid("Global Item row"))?;
            let id = row["id"]
                .as_u64()
                .ok_or_else(|| invalid("Global Item id"))?;
            if ids.contains(&id) {
                assert_eq!(row["compatibility"]["target"], "tibia-global", "Item {id}");
                assert!(
                    row["compatibility"]["details_from_alias_id"].is_null(),
                    "Item {id}"
                );
                details.insert(id, row["basic"].clone());
            }
        }
        assert_eq!(details.len(), ids.len(), "Global Item capture coverage");
        Ok(details)
    }

    #[test]
    fn crystal_delta_creatures_activate_with_native_policies_and_reward_rows()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::{
            ProjectV2RangedWeapon, ReferenceAmmoType, ReferenceItemField, ReferenceItemTarget,
            ReferenceMilliseconds,
        };

        let world = test_source(1)?.world_id;
        let supplied = NativeGameplayInput::from_manifest(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json"),
        )?;
        let (controller, _) = test_support::try_activate_input(world, &supplied)?;
        let active = controller
            .active()
            .ok_or_else(|| invalid("Crystal delta active content"))?;
        let native = active
            .native_gameplay()
            .ok_or_else(|| invalid("Crystal delta native content"))?;
        for name in [
            "common_beetle",
            "cublarc_the_plunderer",
            "gorga",
            "grove_guardian",
            "herd_weevil",
            "rootthing_cocoon",
        ] {
            let key = format!("oteryn:creature.{name}");
            assert!(native.creature_profile_fingerprint(&key).is_some(), "{key}");
        }
        for name in ["cublarc_the_plunderer", "gorga"] {
            let key = format!("oteryn:creature.{name}");
            assert!(native.reward_table().row(&key).is_ok(), "{key}");
        }
        for chain in [[9607, 9608, 9609, 9610], [10337, 10334, 10335, 10332]] {
            for (index, (number, duration_ms)) in chain
                .iter()
                .zip([10_000, 300_000, 300_000, 60_000])
                .enumerate()
            {
                let key = format!("oteryn:item.tibia.i{number}");
                let item = native
                    .item_policy(&key, "definition-r1")
                    .ok_or_else(|| invalid("Crystal raid corpse policy"))?;
                let ReferenceItemField::Known(temporal) = &item.record().semantics.temporal else {
                    return Err(invalid("Crystal raid corpse decay").into());
                };
                assert_eq!(
                    temporal.duration,
                    ReferenceItemField::Known(ReferenceMilliseconds(duration_ms))
                );
                let target =
                    chain
                        .get(index + 1)
                        .map_or(ReferenceItemField::NotApplicable, |next| {
                            ReferenceItemField::Known(ReferenceItemTarget {
                                key: format!("oteryn:item.tibia.i{next}"),
                                revision: "definition-r1".to_owned(),
                            })
                        });
                assert_eq!(temporal.decay_target, target);
            }
        }
        let bow = native
            .item_policy("oteryn:item.tibia.i8029", "definition-r1")
            .ok_or_else(|| invalid("Crystal raid loot weapon policy"))?;
        assert_eq!(
            bow.record().admission.legal_destinations,
            [
                NativeItemDestination::CharacterInventory,
                NativeItemDestination::Ground,
            ]
        );
        assert!(matches!(
            bow.record().authoring.ranged,
            Some(ProjectV2RangedWeapon::Distance {
                range_cells: 6,
                hit_chance: 3,
                ammunition: ReferenceAmmoType::Arrow,
                ..
            })
        ));
        let ReferenceItemField::Known(imbuement) = &bow.record().semantics.imbuement else {
            return Err(invalid("Silkweaver Bow imbuement policy").into());
        };
        assert_eq!(imbuement.slot_count, ReferenceItemField::Known(3));
        Ok(())
    }

    #[test]
    fn crystal_creature_admissions_activate_exact_source_health()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = test_source(1)?.world_id;
        let supplied = NativeGameplayInput::from_manifest(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json"),
        )?;
        let (controller, _) = test_support::try_activate_input(world, &supplied)
            .map_err(|error| format!("{error:?}"))?;
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("active NativeGameplay")?;
        let packet: Value = serde_json::from_slice(include_bytes!(
            "../../../../../imports/crystalserver/creature-parity-201189f.json"
        ))?;
        let mut missing = Vec::new();
        for row in packet["definitions"]
            .as_array()
            .ok_or("Crystal Creature definitions")?
        {
            let identity: ProjectV2DefinitionRef = serde_json::from_value(row["identity"].clone())?;
            let source = row["profiles"]
                .as_array()
                .ok_or("source profiles")?
                .iter()
                .find(|profile| profile["target"] == row["identity"])
                .ok_or("exact source Creature profile")?;
            let loaded = native
                .creature_profiles()
                .records
                .iter()
                .find(|record| record.profile.target == identity);
            let Some(loaded) = loaded else {
                missing.push(identity.key);
                continue;
            };
            let ProjectV2AuthoringProfileData::Creature(profile) = &loaded.profile.data else {
                return Err("native Creature profile".into());
            };
            assert_eq!(
                profile.health,
                source["data"]["profile"]["health"].as_u64(),
                "{}",
                identity.key
            );
        }
        assert!(
            missing.is_empty(),
            "missing Creature definitions: {missing:?}"
        );
        let items: std::collections::HashMap<_, _> = native
            .item_profiles()
            .map(|record| (record.production_definition.production_key.as_str(), record))
            .collect();
        for row in packet["item_admissions"]
            .as_array()
            .ok_or("Crystal Item admissions")?
        {
            let source: ItemProfileRecord = serde_json::from_value(row["record"].clone())?;
            let key = source.production_definition.production_key.as_str();
            let admitted = items.get(key).ok_or_else(|| format!("missing {key}"))?;
            assert_eq!(admitted.admission, source.admission, "{key}");
            if source.admission.legal_destinations == [NativeItemDestination::Ground] {
                assert_eq!(
                    admitted.semantics.temporal, source.semantics.temporal,
                    "{key}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn crystal_equipment_first_quarter_loads_weapon_and_armor_claims() -> Result<(), ContentError> {
        use crate::content::{
            ProjectV2RangedElement, ProjectV2RangedWeapon, ReferenceItemField as F,
        };
        use oteryn_gameplay_domain::domain::equipment_policy_abi::{
            EquipmentBaseVocation, EquipmentPolicyLookup,
        };

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let supplied =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        let (controller, _) = test_support::try_activate_input(test_source(1)?.world_id, &supplied)
            .unwrap_or_else(|error| panic!("Crystal equipment production activation: {error:?}"));
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or_else(|| invalid("Crystal equipment active content"))?;
        let facts: Value = serde_json::from_slice(
            &std::fs::read(root.join("imports/crystalserver/facts/equipment-audit-quarter-1.json"))
                .expect("Crystal equipment facts"),
        )
        .expect("Crystal equipment JSON");
        let rows = facts["records"].as_array().expect("Crystal equipment rows");
        assert_eq!(rows.len(), 182);
        let global = global_item_details(&[9020, 16094, 16107, 16116])?;
        assert_eq!(global[&16094]["Body Position"], "extra slot");
        let lamp = native
            .item_policy_for_source_id(16094)
            .ok_or_else(|| invalid("Global Crystal Lamp profile"))?;
        let abilities =
            crate::content::item_abilities::item_ability_profile(&lamp.record().semantics)
                .map_err(invalid)?;
        assert!(abilities.extra_slot);
        let mut usable = 0;
        for row in rows {
            let id = row["id"].as_u64().expect("donor item ID");
            let key = format!("oteryn:item.tibia.i{id}");
            let equipment = native.equipment_policy(&key, "definition-r1");
            if row.get("held").is_some() {
                if id == 3347 {
                    // The loot source independently supplies the hunting spear's
                    // custody and throwing facts. This audit still holds its break chance.
                    assert_eq!(row["held"], "throwing_break_chance");
                    let equipment = equipment.expect("loot-qualified hunting spear");
                    let claims = equipment
                        .claims()
                        .iter()
                        .filter_map(|(slot, claim)| claim.as_ref().ok().map(|claim| (*slot, claim)))
                        .collect::<Vec<_>>();
                    let [(slot, claim)] = claims.as_slice() else {
                        panic!("hunting spear must have one equipment claim");
                    };
                    assert_eq!((*slot, claim.level), (5, 20));
                    assert_eq!(claim.slots, [5]);
                    assert!(claim.groups.is_empty() && claim.vocations.is_empty());
                    let item = native
                        .item_policy_for_source_id(3347)
                        .expect("hunting spear");
                    assert!(matches!(
                        item.record().authoring.ranged,
                        Some(ProjectV2RangedWeapon::Throwing {
                            attack: 32,
                            range_cells: 3,
                            hit_chance: 0,
                            max_hit_chance: 80,
                            element: ProjectV2RangedElement::Physical,
                            elemental_attack: 0,
                        })
                    ));
                    continue;
                }
                if id == 9042 {
                    // The inventory grant source gives the magical torch the same
                    // extra-slot claim as the Crystal lamp. This audit still holds its decay.
                    assert_eq!(row["held"], "absolute_deadline_creation");
                    let ok_claims = |key: &str| {
                        native
                            .equipment_policy(key, "definition-r1")
                            .map(|policy| {
                                policy
                                    .claims()
                                    .iter()
                                    .filter_map(|(slot, claim)| {
                                        claim.as_ref().ok().map(|claim| {
                                            (
                                                *slot,
                                                claim.level,
                                                claim.slots.clone(),
                                                claim.groups.is_empty()
                                                    && claim.vocations.is_empty(),
                                            )
                                        })
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default()
                    };
                    let torch = ok_claims(&key);
                    assert_eq!(torch.len(), 1, "{key}");
                    assert_eq!(torch, ok_claims("oteryn:item.tibia.i16094"), "{key}");
                    continue;
                }
                // The two-handed elemental weapons can be worn; only their charge debit is held.
                let two_handed_level = match id {
                    673 | 692 | 792 | 809 => Some(35),
                    664 | 683 | 783 | 798 => Some(45),
                    674 | 693 | 793 | 810 => Some(50),
                    669 | 688 | 788 | 805 => Some(65),
                    _ => None,
                };
                if let Some(level) = two_handed_level {
                    assert_eq!(row["held"], "weapon_charge_consumption", "{key}");
                    let equipment = equipment.unwrap_or_else(|| panic!("missing {key}"));
                    let claims = equipment
                        .claims()
                        .iter()
                        .filter_map(|(slot, claim)| claim.as_ref().ok().map(|claim| (*slot, claim)))
                        .collect::<Vec<_>>();
                    let [(slot, claim)] = claims.as_slice() else {
                        panic!("{key} must have one equipment claim");
                    };
                    assert_eq!((*slot, claim.level), (5, level), "{key}");
                    assert_eq!(claim.slots, [5, 6], "{key}");
                    assert!(claim.groups.is_empty(), "{key}");
                    let vocations = if level == 35 {
                        vec![]
                    } else {
                        vec![EquipmentBaseVocation::Knight]
                    };
                    assert_eq!(claim.vocations, vocations, "{key}");
                    continue;
                }
                // xdecay admits these held items as Crystal decay stages.
                let decay_claim = match id {
                    9446 => Some((2, 0, vec![], false)),
                    9447 => Some((6, 0, vec![], true)),
                    11585 => Some((1, 0, vec![], false)),
                    12731 => Some((5, 40, vec![], false)),
                    12732 => Some((5, 40, vec![EquipmentBaseVocation::Druid], false)),
                    12733 => Some((5, 40, vec![EquipmentBaseVocation::Paladin], true)),
                    12741 => Some((5, 40, vec![EquipmentBaseVocation::Sorcerer], false)),
                    _ => None,
                };
                if let Some((slot, level, vocations, reserves_left_hand_group)) = decay_claim {
                    let equipment = equipment.unwrap_or_else(|| panic!("missing {key}"));
                    let mut claims = equipment.claims().iter().filter_map(|(slot, claim)| {
                        claim.as_ref().ok().map(|claim| (*slot, claim))
                    });
                    let (actual_slot, claim) = claims.next().unwrap_or_else(|| panic!("{key}"));
                    assert!(claims.next().is_none(), "{key}");
                    assert_eq!((actual_slot, claim.level), (slot, level), "{key}");
                    assert_eq!(claim.slots, [slot], "{key}");
                    assert_eq!(claim.vocations, vocations, "{key}");
                    let groups = if reserves_left_hand_group {
                        &["oteryn:equipment-group.non_quiver_left_hand"][..]
                    } else {
                        &[]
                    };
                    assert_eq!(claim.groups, groups, "{key}");
                    continue;
                }
                assert!(
                    equipment.is_none_or(|policy| policy
                        .claims()
                        .iter()
                        .all(|(_, claim)| claim.is_err())),
                    "{key}"
                );
                continue;
            }
            let policy = native
                .item_policy(&key, "definition-r1")
                .unwrap_or_else(|| panic!("missing Crystal equipment record {key}"));
            let record = policy.record();
            assert!(record.admission.materializable, "{key}");
            assert_eq!(
                record.admission.legal_destinations,
                [
                    NativeItemDestination::CharacterInventory,
                    NativeItemDestination::Ground
                ],
                "{key}"
            );
            assert_eq!(
                record.admission.stack_class,
                NativeItemStackClass::NonStackable,
                "{key}"
            );
            assert_eq!(record.semantics.container, F::NotApplicable, "{key}");
            let attributes = &row["attributes"];
            let number = |name: &str| {
                attributes[name]
                    .as_str()
                    .map(|value| value.parse::<i32>().expect("numeric XML fact"))
            };
            assert!(
                matches!(&record.semantics.physical, F::Known(physical)
                if physical.weight == F::Known(if id == 3101 {
                    5800 // Verified Global Cyclopedia.
                } else {
                    number("weight").expect("donor weight") as u32
                })
                   && physical.movable == F::Known(true) && physical.pickupable == F::Known(true)),
                "{key}"
            );

            let kind = attributes["weapontype"].as_str();
            let slot = match (id, attributes["slot"].as_str(), kind) {
                (9020, _, _) => 4,
                (3101, _, _) | (_, _, Some("shield" | "spellbook")) => 6,
                (_, Some("head"), _) | (14258, _, _) => 1,
                (_, Some("armor"), _) => 2,
                (_, Some("legs"), _) => 3,
                (_, Some("feet"), _) => 4,
                (_, Some("necklace"), _) => 7,
                (_, Some("ring"), _) => 8,
                (_, Some("hand"), _) | (_, _, Some(_)) => 5,
                _ => panic!("Crystal equipment source slot {key}"),
            };
            let equipment = equipment.unwrap_or_else(|| panic!("missing equipment policy {key}"));
            let mut claims = equipment
                .claims()
                .iter()
                .filter_map(|(slot, claim)| claim.as_ref().ok().map(|claim| (*slot, claim)));
            usable += 1;
            let (actual_slot, claim) = claims
                .next()
                .unwrap_or_else(|| panic!("missing eligible equipment slot for {key}"));
            assert_eq!(actual_slot, slot, "{key}");
            assert!(claims.next().is_none(), "{key}");
            let two_handed = attributes["slottype"] == "two-handed";
            let quiver_compatible = two_handed && kind == Some("distance");
            assert_eq!(
                claim.slots,
                if two_handed && !quiver_compatible {
                    vec![5, 6]
                } else {
                    vec![slot]
                },
                "{key}"
            );
            assert_eq!(
                claim.groups,
                if quiver_compatible || slot == 6 {
                    vec!["oteryn:equipment-group.non_quiver_left_hand"]
                } else {
                    vec![]
                },
                "{key}"
            );
            assert_eq!(
                i32::from(claim.level),
                if let Some(details) = global.get(&id) {
                    details["Required Level"]
                        .as_str()
                        .unwrap()
                        .parse::<i32>()
                        .unwrap()
                } else {
                    number("level").unwrap_or(if id == 14258 { 150 } else { 0 })
                },
                "{key}"
            );
            let vocations = attributes["vocation"].as_str().unwrap_or_default();
            for (name, vocation) in [
                ("Druid", EquipmentBaseVocation::Druid),
                ("Knight", EquipmentBaseVocation::Knight),
                ("Monk", EquipmentBaseVocation::Monk),
                ("Paladin", EquipmentBaseVocation::Paladin),
                ("Sorcerer", EquipmentBaseVocation::Sorcerer),
                ("None", EquipmentBaseVocation::None),
            ] {
                assert_eq!(
                    claim.vocations.contains(&vocation),
                    vocations
                        .split(", ")
                        .any(|source| source.split(';').next() == Some(name)),
                    "{key} {name}"
                );
            }
            let semantics = serde_json::to_value(&record.semantics).expect("loaded semantics");
            if kind.is_some() || id == 3101 {
                let weapon = &semantics["weapon"]["value"];
                for (name, field) in [
                    ("attack", "attack"),
                    ("defense", "defense"),
                    ("extradef", "extra_defense"),
                ] {
                    let expected = match (id, field) {
                        // Global Cyclopedia base defence supersedes the older Crystal values.
                        // Line numbers refer to docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl.
                        (3417, "defense") => 43, // 764
                        (3422, "defense") => 50, // 769
                        (3423, "defense") => 52, // 770
                        (3427, "defense") => 36, // 774
                        (3437, "defense") => 42, // 784
                        (3438, "defense") => 42, // 785
                        (3444, "defense") => 29, // 791
                        (3445, "defense") => 34, // 792
                        // Current Global Cyclopedia supersedes the Crystal defence.
                        (6390 | 6432, "defense") => 49,
                        (16107 | 16116, "defense") => global[&id]["Defence"]
                            .as_str()
                            .and_then(|value| value.parse().ok())
                            .expect("captured defence"),
                        (8076, "defense") => 20,  // 1433
                        (8090, "defense") => 26,  // 1442
                        (9372, "defense") => 13,  // 1694
                        (9377, "defense") => 11,  // 1699
                        (9380, "defense") => 11,  // 1702
                        (9401, "defense") => 33,  // 1723
                        (11688, "defense") => 47, // 2114
                        (11691, "defense") => 23, // 2117
                        (14769, "defense") => 31, // 2425
                        (17810, "defense") => 37, // 2564
                        _ => number(name).unwrap_or_default(),
                    };
                    assert_eq!(weapon[field]["value"], expected, "{key} {field}");
                }
            }
            if let Some(armor) = number("armor") {
                assert_eq!(
                    semantics["protection"]["value"]["armor"]["value"], armor,
                    "{key}"
                );
            }
            assert_eq!(
                record.attributes.speed_bonus,
                Some(number("speed").unwrap_or_default()),
                "{key}"
            );
            for (source, kind) in [
                ("absorbpercentdeath", "DEATH"),
                ("absorbpercentdrown", "DROWN"),
                ("absorbpercentenergy", "ENERGY"),
                ("absorbpercentfire", "FIRE"),
                ("absorbpercentholy", "HOLY"),
                ("absorbpercentice", "ICE"),
                ("absorbpercentphysical", "PHYSICAL"),
                ("absorbpercentpoison", "EARTH"),
                ("fieldabsorbpercentfire", "FIRE_FIELD"),
            ] {
                if let Some(percent) = number(source) {
                    let resistances = semantics["protection"]["value"]["resistances"]["value"]
                        .as_array()
                        .expect("equipment resistances");
                    assert!(
                        resistances.iter().any(|entry| {
                            entry["kind"] == kind
                                && entry["percent"]["value"]
                                    == serde_json::json!({
                                        "numerator": percent, "denominator": 1
                                    })
                        }),
                        "{key} {kind}"
                    );
                }
            }
            for (source, kind) in [
                ("magiclevelpoints", "MAGIC_LEVEL_POINTS"),
                ("skillaxe", "SKILL_AXE"),
                ("skillclub", "SKILL_CLUB"),
                ("skilldist", "SKILL_DISTANCE"),
                ("skillshield", "SKILL_SHIELD"),
                ("skillsword", "SKILL_SWORD"),
            ] {
                if let Some(points) = number(source) {
                    let modifiers = semantics["skill_modifiers"]["value"]["modifiers"]["value"]
                        .as_array()
                        .expect("equipment skill modifiers");
                    assert!(
                        modifiers.iter().any(|entry| {
                            entry["kind"] == kind && entry["parameter"]["value"]["value"] == points
                        }),
                        "{key} {kind}"
                    );
                }
            }
            if matches!(kind, Some("distance" | "wand")) {
                let ranged =
                    serde_json::to_value(&record.authoring.ranged).expect("loaded ranged profile");
                assert_eq!(
                    ranged["range_cells"],
                    number("range").expect("range"),
                    "{key}"
                );
                if kind == Some("wand") {
                    assert_eq!(
                        ranged["mana_per_shot"],
                        number("mana").expect("mana"),
                        "{key}"
                    );
                    assert_eq!(
                        ranged["damage_min"],
                        number("fromdamage").expect("damage minimum"),
                        "{key}"
                    );
                    assert_eq!(
                        ranged["damage_max"],
                        number("todamage").expect("damage maximum"),
                        "{key}"
                    );
                } else {
                    assert_eq!(
                        ranged["ammunition"],
                        attributes["ammotype"]
                            .as_str()
                            .expect("ammunition")
                            .to_uppercase(),
                        "{key}"
                    );
                }
            }
        }
        assert_eq!(usable, 150);
        // 6300: client Cyclopedia capture "Total Expire Time" 7 minutes, 30 seconds.
        for (base, active, duration) in [(6299, 6300, 450_000), (9019, 9018, 3_600_000)] {
            let base_key = format!("oteryn:item.tibia.i{base}");
            let active_key = format!("oteryn:item.tibia.i{active}");
            let carried = &native
                .item_policy(&base_key, "definition-r1")
                .expect("carried timed form")
                .record()
                .semantics;
            assert!(
                matches!(&carried.use_transform, F::Known(transforms) if transforms.targets.iter().any(|transform|
                transform.kind == crate::content::ReferenceTransformKind::Equip &&
                matches!(&transform.target, F::Known(target) if target.key == active_key)))
            );
            let worn = &native
                .item_policy(&active_key, "definition-r1")
                .expect("worn timed form")
                .record()
                .semantics;
            assert!(matches!(&worn.temporal, F::Known(temporal) if
                temporal.consumption_mode == F::Known(crate::content::ReferenceTemporalMode::AuthoritativeActiveTimeBudget) &&
                temporal.duration == F::Known(crate::content::ReferenceMilliseconds(duration))));
        }
        Ok(())
    }

    #[test]
    fn library_corpse_profiles_are_materializable_from_the_native_manifest()
    -> Result<(), Box<dyn std::error::Error>> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json");
        let input = NativeGameplayInput::from_manifest(&path)?;
        let profiles: ItemProfilesDocument = serde_json::from_slice(
            &input
                .item_profiles
                .ok_or("pinned native Item profiles")?
                .bytes,
        )?;
        for id in [
            "4191", "4192", "4193", "6023", "12333", "12334", "12335", "12336", "26133", "26134",
            "26135", "28599", "28600", "28601", "36840", "36841", "36842", "36843",
        ] {
            let key = format!("oteryn:item.tibia.i{id}");
            let mut matching = profiles.records.iter().filter(|row| {
                row.production_binding.external_id == id
                    && row.production_definition.production_key == key
            });
            let row = matching
                .next()
                .ok_or_else(|| format!("missing library corpse profile {id}"))?;
            assert!(row.admission.materializable, "library corpse profile {id}");
            assert!(
                matching.next().is_none(),
                "duplicate library corpse profile {id}"
            );
        }
        Ok(())
    }

    #[test]
    fn third_quarter_corpse_admissions_reach_the_pinned_reward_loader()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = test_source(1)?.world_id;
        let supplied = NativeGameplayInput::from_manifest(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json"),
        )?;
        let (controller, _) = test_support::try_activate_input(world, &supplied)
            .map_err(|_| invalid("corpse production activation"))?;
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let mut failures = Vec::new();
        for (creature, id) in [
            ("orc", 5966),
            ("nomad", 18185),
            ("necromancer", 18174),
            ("tentacle10", 35136),
            ("tentacle2", 35136),
            ("tentacle3", 35136),
            ("tentacle4", 35136),
            ("tentacle5", 35136),
        ] {
            let key = format!("oteryn:creature.{creature}");
            let expected = format!("oteryn:item.tibia.i{id}");
            match native.reward_table().row(&key) {
                Ok(row)
                    if row
                        .corpse_item
                        .as_ref()
                        .is_some_and(|corpse| corpse.production_key == expected)
                        && native.item_policy(&expected, "definition-r1").is_some() => {}
                other => failures.push(format!("{key}, expected {expected}: {other:?}")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    }

    #[test]
    fn third_quarter_pinned_corpse_facts_match_the_source_cohort()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::creature_reward::{LootTablesSection, NoSettlementReason};
        use crate::content::{ReferenceItemContainer, ReferenceItemField};
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let cohort: Value = serde_json::from_slice(&std::fs::read(
            path.join("tools/content-schema/native-gameplay/ordinary-corpse-cohort.json"),
        )?)?;
        let world = test_source(1)?.world_id;
        let supplied =
            NativeGameplayInput::from_manifest(&path.join("content/spells.manifest.json"))?;
        let loot: LootTablesSection =
            serde_json::from_slice(&supplied.loot_tables.as_ref().ok_or("pinned loot")?.bytes)?;
        let (controller, _) = test_support::try_activate_input(world, &supplied)
            .map_err(|_| invalid("corpse production activation"))?;
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let admissions = cohort["admissions"]
            .as_object()
            .ok_or("source admissions")?;
        assert_eq!(admissions.len(), 306);
        for (creature, source) in admissions {
            let key = format!("oteryn:creature.{creature}");
            let source = source.as_u64().ok_or("source Item id")?;
            let item = format!("oteryn:item.tibia.i{source}");
            let policy = native
                .item_policy(&item, "definition-r1")
                .ok_or_else(|| format!("{creature} is missing the {item} Item policy"))?;
            assert!(policy.record().admission.materializable, "{key}");
            let section = loot
                .items
                .iter()
                .find(|facts| facts.item.key == item)
                .ok_or("corpse fact")?;
            let capacity = cohort["items"][source.to_string()]["capacity"].as_u64();
            if creature == "munster" {
                assert_eq!(source, 3994);
                assert_eq!(capacity, Some(10));
                assert_eq!(
                    policy.record().semantics.container,
                    ReferenceItemField::Known(ReferenceItemContainer {
                        capacity: ReferenceItemField::Known(10),
                    })
                );
                assert!(
                    native.reward_table().reward_boss_corpse(&key).is_some(),
                    "{key}"
                );
            }
            if let Some(capacity) = capacity {
                assert!(section.materializable, "{key}");
                assert_eq!(
                    section.container_capacity,
                    Some(match source {
                        7344 => {
                            assert_eq!(capacity, 52, "{key}");
                            48
                        }
                        7893 | 18134 => {
                            assert_eq!(capacity, 60, "{key}");
                            48
                        }
                        15991 | 15872 | 18190 | 20996 | 15911 | 18194 | 18198 | 18202 | 18210
                        | 21004 => {
                            assert_eq!(capacity, 50, "{key}");
                            48
                        }
                        _ => u32::try_from(capacity)?,
                    }),
                    "{key}"
                );
            }
            // The Isle of Evil quest binds its plain quest body in place of the source
            // corpse (isle_of_evil_item_profiles.py CORPSES).
            let body = crate::content::creature_reward::ISLE_PLAIN_CORPSES
                .iter()
                .find(|(owner, _)| *owner == key)
                .map_or(item.as_str(), |(_, body)| *body);
            match native.reward_table().row(&key) {
                Ok(row) => {
                    assert_eq!(
                        row.corpse_item
                            .as_ref()
                            .ok_or("physical corpse")?
                            .production_key,
                        body
                    );
                }
                // A coupled loot table independently refuses unavailable yields
                // after the body's own source fact has qualified.
                Err(NoSettlementReason::LootItemInadmissible) if capacity.is_some() => {}
                Err(error) => return Err(format!("{key}: {error:?}").into()),
            }
        }
        let chains = cohort["chains"].as_object().ok_or("source chains")?;
        assert_eq!(chains.len(), 260);
        for stages in chains.values() {
            for stage in stages.as_array().ok_or("source chain")? {
                let id = stage[0].as_u64().ok_or("stage Item id")?;
                let item = format!("oteryn:item.tibia.i{id}");
                let record = native
                    .item_policy(&item, "definition-r1")
                    .ok_or_else(|| format!("{item} has no native decay stage policy"))?;
                assert!(record.record().admission.materializable, "{item}");
            }
        }
        Ok(())
    }

    #[test]
    fn m25_complete_canonical_item_policies_qualify_before_boss_admission()
    -> Result<(), ContentError> {
        let world = test_source(1)?.world_id;
        let supplied = NativeGameplayInput::from_manifest(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json"),
        )?;
        let (controller, _) = test_support::try_activate_input(world, &supplied)
            .map_err(|_| invalid("M25 actual production activation"))?;
        let active = controller
            .active()
            .ok_or_else(|| invalid("M25 active content"))?;
        let admitted = active
            .native_gameplay()
            .ok_or_else(|| invalid("M25 native content"))?;
        for boss in ["oteryn:creature.ahau", "oteryn:creature.mitmah_vanguard"] {
            assert_eq!(
                admitted.reward_table().row(boss).err(),
                None,
                "the complete production boss reward row must be admissible: {boss}"
            );
        }
        for corpse in [
            "oteryn:item.tibia.i42069",
            "oteryn:item.tibia.i44687",
            "oteryn:item.tibia.i31483",
            "oteryn:item.tibia.i21287",
        ] {
            assert!(admitted.item_policy(corpse, "definition-r1").is_some());
        }
        Ok(())
    }

    #[test]
    fn classic_quest_doors_load_their_native_collision_and_classification() {
        use crate::content::{ReferenceItemField as F, ReferenceItemType};

        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let generation = controller.active().unwrap();
        let native = generation.native_gameplay().unwrap();
        for (id, solid) in [
            (5106, true),
            (5107, true),
            (5108, false),
            (6251, true),
            (6252, true),
            (6253, false),
            (9565, true),
            (9566, false),
        ] {
            let policy = native.item_policy_for_source_id(id).unwrap();
            let record = policy.record();
            assert!(
                matches!(&record.semantics.classification, F::Known(classification)
                if classification.item_type == F::Known(ReferenceItemType::Door)),
                "Item {id}"
            );
            assert_eq!(record.attributes.blocks_movement, Some(solid), "Item {id}");
            assert_eq!(
                record.attributes.blocks_projectile,
                Some(solid),
                "Item {id}"
            );
            assert_eq!(
                record.admission.legal_destinations,
                [NativeItemDestination::Ground],
                "Item {id}"
            );
        }
    }

    #[test]
    fn admitted_imbuement_profiles_match_crystal_slots_and_families() -> Result<(), ContentError> {
        use super::super::{
            ReferenceImbuementAllowance, ReferenceImbuementTier, ReferenceItemField as Field,
        };

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let supplied =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        let world = test_source(1)?.world_id;
        let (controller, _) = try_activate_input(world, &supplied)
            .map_err(|_| invalid("imbuement parity activation"))?;
        let generation = controller
            .active()
            .ok_or_else(|| invalid("active content"))?;
        let native = generation
            .native_gameplay()
            .ok_or_else(|| invalid("native content"))?;
        let source: Value = serde_json::from_str(include_str!(
            "../../../../../imports/crystalserver/facts/items-imbuement-parity-201189f8.json"
        ))
        .unwrap();
        let rows = source["records"].as_object().unwrap();
        assert_eq!(rows.len(), 217);
        let global = global_item_details(&[
            43864, 43865, 43866, 51260, 51261, 51262, 51263, 51264, 51269,
        ])?;
        let mut wrong_slots = Vec::new();
        let mut wrong_families = Vec::new();
        for (id, donor) in rows {
            let key = format!("oteryn:item.tibia.i{id}");
            let policy = native
                .item_policy(&key, "definition-r1")
                .unwrap_or_else(|| panic!("missing admitted imbuement item {key}"));
            assert!(policy.record().admission.materializable, "{key}");
            let Field::Known(profile) = &policy.record().semantics.imbuement else {
                wrong_slots.push(id);
                wrong_families.push(id);
                continue;
            };
            // Global supplies the reviewed socket counts. Crystal still owns the families.
            let slots = if let Some(details) = global.get(&id.parse::<u64>().unwrap()) {
                details["Imbuement Slots"]
                    .as_str()
                    .unwrap()
                    .parse::<u8>()
                    .unwrap()
            } else {
                u8::try_from(donor["slot_count"].as_u64().unwrap()).unwrap()
            };
            if profile.slot_count != Field::Known(slots) {
                wrong_slots.push(id);
            }
            let Field::Known(allowances) = &profile.allowed_family_tiers else {
                wrong_families.push(id);
                continue;
            };
            let mut expected: Vec<_> = donor["families"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(family, tier)| ReferenceImbuementAllowance {
                    family: serde_json::from_value(Value::String(family.clone())).unwrap(),
                    tier: match tier.as_str().unwrap() {
                        "2" => ReferenceImbuementTier::Two,
                        "3" => ReferenceImbuementTier::Three,
                        "10" => ReferenceImbuementTier::Ten,
                        value => panic!("unexpected donor tier {value} on {key}"),
                    },
                })
                .collect();
            assert!(!expected.is_empty(), "{key}");
            expected.sort_unstable();
            let mut actual = allowances.clone();
            actual.sort_unstable();
            if actual != expected || profile.excluded_families != Field::Known(vec![]) {
                wrong_families.push(id);
            }
        }
        assert!(
            wrong_slots.is_empty() && wrong_families.is_empty(),
            "wrong slot counts: {wrong_slots:?}, wrong family allowances: {wrong_families:?}"
        );
        Ok(())
    }

    #[test]
    fn imbuement_policy_admits_green_backpack() -> Result<(), ContentError> {
        use super::super::{
            ReferenceImbuementAllowance, ReferenceImbuementFamily, ReferenceImbuementTier,
            ReferenceItemField as Field,
        };

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let supplied =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        let world = test_source(1)?.world_id;
        let (controller, _) = try_activate_input(world, &supplied)
            .map_err(|_| invalid("green backpack imbuement activation"))?;
        let generation = controller
            .active()
            .ok_or_else(|| invalid("active content"))?;
        let native = generation
            .native_gameplay()
            .ok_or_else(|| invalid("native content"))?;
        let policy = native
            .item_policy("oteryn:item.tibia.i2865", "definition-r1")
            .ok_or_else(|| invalid("green backpack policy"))?;
        let record = policy.record();
        assert!(record.admission.materializable);
        let Field::Known(profile) = &record.semantics.imbuement else {
            return Err(invalid("green backpack imbuement"));
        };
        assert_eq!(profile.slot_count, Field::Known(1));
        assert_eq!(
            profile.allowed_family_tiers,
            Field::Known(vec![ReferenceImbuementAllowance {
                family: ReferenceImbuementFamily::IncreaseCapacity,
                tier: ReferenceImbuementTier::Three,
            }])
        );
        assert_eq!(profile.excluded_families, Field::Known(vec![]));
        Ok(())
    }

    #[test]
    fn m18_exit_carpet_uses_validated_native_collision_and_ground_custody() {
        // Crystal201189f items.xml:35502-35504 and the pinned appearance's
        // clip/unmove flags: the source timeout exit is carpet17400, not a wall.
        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let generation = controller.active().unwrap();
        let native = generation.native_gameplay().unwrap();
        let profile = native
            .item_policy("oteryn:item.tibia.i17400", "definition-r1")
            .unwrap();
        let row = profile.record();
        assert_eq!(row.attributes.blocks_movement, Some(false));
        assert_eq!(row.attributes.blocks_projectile, Some(false));
        assert_eq!(
            row.admission.legal_destinations,
            vec![NativeItemDestination::Ground]
        );
        assert_eq!(row.attributes.always_on_top_order, Some(1));
    }

    #[test]
    fn active_item_details_preserve_canonical_elemental_bonds() {
        use crate::content::{
            ReferenceItemField::Known, ReferenceModifierElement, ReferenceModifierParameter,
            ReferenceSkillModifierKind,
        };
        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let generation = controller.active().unwrap();
        let native = generation.native_gameplay().unwrap();
        for (id, element) in [
            (3289, ReferenceModifierElement::Earth),
            (50166, ReferenceModifierElement::Energy),
        ] {
            let key = format!("oteryn:item.tibia.i{id}");
            let item = native.item_policy(&key, "definition-r1").unwrap();
            let has_bond = matches!(
                &item.record().semantics.skill_modifiers,
                Known(group) if matches!(&group.modifiers, Known(modifiers) if modifiers.iter().any(|modifier| {
                    modifier.kind == ReferenceSkillModifierKind::ElementalBond &&
                    modifier.parameter == Known(ReferenceModifierParameter::Element(element))
                }))
            );
            assert!(has_bond, "{key}");
        }
    }

    #[test]
    fn creature_source_identity_preserves_nulls_and_rejects_changed_pinned_bytes() {
        let baseline = qualify_native_entry_room(test_source(1).unwrap().world_id).unwrap();
        let mut supplied = input();
        let mut raw: Value = serde_json::from_slice(&supplied.creature_profiles.bytes).unwrap();
        let key = raw["records"][0]["profile"]["target"]["key"]
            .as_str()
            .unwrap()
            .to_owned();
        raw["records"][0]["profile"]["data"]["profile"]["details"]["reference_level"] = Value::Null;
        supplied.creature_profiles = pinned(&serde_json::to_vec(&raw).unwrap());
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let admitted = decode(&artifact.server_artifact).unwrap();
        let expected = sha256(&serde_json::to_vec(&raw["records"][0]).unwrap());
        assert_eq!(
            admitted.state.creature_profile_fingerprint(&key),
            Some(expected)
        );
        let typed = serde_json::to_value(&admitted.state.creature_profiles().records[0]).unwrap();
        assert_ne!(sha256(&serde_json::to_vec(&typed).unwrap()), expected);

        raw["records"][0]["profile"]["data"]["profile"]["details"]
            .as_object_mut()
            .unwrap()
            .remove("reference_level");
        supplied.creature_profiles.bytes = serde_json::to_vec(&raw).unwrap();
        // Even a semantically identical typed profile cannot change the admitted source bytes.
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
        supplied.creature_profiles = pinned(&supplied.creature_profiles.bytes);
        let changed = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let changed = decode(&changed.server_artifact).unwrap();
        assert_ne!(
            changed.state.creature_profile_fingerprint(&key),
            Some(expected)
        );
        assert_eq!(
            changed.state.creature_profiles(),
            admitted.state.creature_profiles()
        );
    }

    #[test]
    fn creature_source_identity_keeps_duplicate_record_and_field_rejection() {
        let baseline = qualify_native_entry_room(test_source(1).unwrap().world_id).unwrap();
        let mut supplied = input();
        let mut raw: Value = serde_json::from_slice(&supplied.creature_profiles.bytes).unwrap();
        let first = raw["records"][0].clone();
        raw["records"].as_array_mut().unwrap().push(first);
        supplied.creature_profiles = pinned(&serde_json::to_vec(&raw).unwrap());
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());

        let original = String::from_utf8(input().creature_profiles.bytes).unwrap();
        let original_value: Value = serde_json::from_str(&original).unwrap();
        let profile = serde_json::to_string(&original_value["records"][0]["profile"]).unwrap();
        let duplicate = original.replacen(
            "\"profile\":",
            &format!("\"profile\":{profile},\"profile\":"),
            1,
        );
        supplied.creature_profiles = pinned(duplicate.as_bytes());
        // Value parsing would collapse duplicate fields; admission must still parse original bytes.
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
    }

    #[test]
    fn w18_native_item_top_order_and_furniture_cohort_keep_input_bounds() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        let mut profiles: Value = serde_json::from_slice(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        ))
        .unwrap();
        supplied.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        let carpet = decoded
            .state
            .item_policy("oteryn:item.tibia.i37365", "definition-r1")
            .unwrap();
        let attributes = &carpet.record().attributes;
        assert_eq!(
            attributes.always_on_top,
            attributes.always_on_top_order.map(|order| order != 0)
        );
        assert!(attributes.always_on_top_order.is_some());

        profiles["records"][0]["attributes"]["always_on_top"] = true.into();
        profiles["records"][0]["attributes"]["always_on_top_order"] = 0.into();
        supplied.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
        assert!(
            matches!(compile_native_gameplay(baseline.compiled(), &supplied),
            Err(ContentError::InvalidArtifact(reason)) if reason == "native gameplay item top-order source facts")
        );

        // Duplicate identities would fail later; the record bound must refuse first.
        let smallest = profiles["records"]
            .as_array()
            .unwrap()
            .iter()
            .min_by_key(|record| serde_json::to_vec(record).unwrap().len())
            .unwrap()
            .clone();
        profiles["records"] = Value::Array(vec![smallest; MAX_ITEM_RECORDS + 1]);
        let bytes = serde_json::to_vec(&profiles).unwrap();
        assert!(bytes.len() <= MAX_ITEM_PROFILES);
        supplied.item_profiles = Some(pinned(&bytes));
        assert!(
            matches!(compile_native_gameplay(baseline.compiled(), &supplied),
            Err(ContentError::InvalidArtifact(reason)) if reason == "native gameplay item profile discriminator or bounds")
        );

        supplied.item_profiles = Some(PinnedGameplayBytes {
            bytes: vec![b' '; MAX_ITEM_PROFILES + 1],
            sha256: String::new(),
        });
        assert!(matches!(
            compile_native_gameplay(baseline.compiled(), &supplied),
            Err(ContentError::InvalidArtifact(
                "native gameplay section bounds"
            ))
        ));
    }
    #[test]
    fn itemcap_loader_admits_every_qualified_portable_profile() -> Result<(), ContentError> {
        use super::super::{ReferenceItemField as F, ReferenceItemType};
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let mut supplied = input();
        supplied.item_profiles = NativeGameplayInput::from_manifest(&manifest)?.item_profiles;
        let baseline = qualify_native_entry_room(test_source(1).unwrap().world_id).unwrap();
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied)?;
        let state = decode(&artifact.server_artifact)?.state;
        let item_bytes = supplied.item_profiles.as_ref().unwrap().bytes.len();
        eprintln!(
            "ITEMCAP composed Item section: {item_bytes} bytes; test envelope: {} bytes",
            artifact.server_artifact.len()
        );
        let report: Value = serde_json::from_slice(include_bytes!(
            "../../../../../docs/agents/evidence/ITEMCAP-2026-12-03-outcomes.json"
        ))
        .unwrap();
        let admitted: Vec<_> = report["outcomes"]
            .as_object()
            .unwrap()
            .iter()
            .filter_map(|(key, outcome)| (outcome == "admitted").then_some(key))
            .collect();
        assert_eq!(admitted.len(), 1_196);
        // The Radiant loot custody source qualifies nine additional portable Items outside ITEMCAP.
        // The q115 quest ports qualify three more: i11590, i36810 and i36813.
        // The q115 Thornfire owner publishes its two pond tools (i12722, i12819),
        // What a Foolish Quest admits three more (i118, i119 and i130), and the
        // integration 6 quest rewards, draws and world contributions qualify ten more.
        // Two quest ports add one native profile each: the Sea of Light collector body i9695
        // (quest_corpse_profiles.py COLLECTOR_BODY) and the Roshamuul bone-pile reward i20055
        // (roshamuul_journey.py, Crystal actions_bone.lua:9-31). The Isle of Evil quest
        // qualifies seven more: i9389 and the six boss bodies i9402-i9407 (isle_of_evil_item_profiles.py).
        // Verified ordinary-creature loot corpses and carried inventory grants add 35 spell-native
        // profiles, 29 of them portable Items.
        // The Herald field custody port adds two boss-movement profiles (i6383 and i25051,
        // boss_movement_item_profiles.py).
        // Quest inventory grants admit seven more (inventory_grant_sources.py: i9042, i12669,
        // i12672, i12724, i12784, i28483, i31306) and the Dark Trails key i21124 one more
        // (qengine_reward_item_profiles.py).
        // q115 train 2 admits 23 more quest, reward and world profiles: i7872,
        // i24943-i24947, i25302, i25303, i25780, i25797, i25975-i25977, i26181, i38844,
        // i39571, i39754, i44525, i44527, i44528, i50062, i54610 and the worn Star Ring
        // i12670 (timed_item_profiles.py; i21124 is the Dark Trails term above).
        // Recounted against origin/staging 06e9e18eed, which already holds
        // i54396-i54399, i54412-i54415 and i54678-i54681 in spell-native-profiles.json.
        // xdecay adds 201 distinct Items against staging 1ba2acf1cc:
        // 208 original primary keys minus five already in SRX-1 and two held lamp forms.
        // W4 adds i48397 and i48402. Cradle adds i2184 alongside the retained i42075.
        // Seasonal raids add i349 and the four Undead Jester corpse forms i18238-i18241.
        // The Chyllfroest melting horn adds its output i20355.
        // Quest callback rewards add six (quest_callback_profiles.py: i3547, i3548, i6113,
        // i9626, i9627, i12740) and the storm arrows five (storm_arrow_profiles.py:
        // i53168-i53172).
        // The Global client Market adds 200 wares (market_ware_item_profiles.py), and the
        // Heart of Destruction the worn ring of Silversun i22170.
        // The December client adds 73 further Market wares (additional_client).
        // The 24 new Global definitions enter through the Market packet. The client
        // admission packet adds i12904, i20182, i21323 and i21947 separately.
        // Quest callbacks add six more (quest_callback_profiles.py: i22254, i23810, i25306
        // and the ectoplasm buckets i29307-i29309), and the inventory grants four
        // (inventory_grant_sources.py: i27498, i28709, i31370, i31372).
        // The rubbish amulet, the secret map and the ornamented key add three
        // (i25296, i28908, i29351).
        // The quest audit adds three callback inputs (quest_callback_profiles.py: i2922,
        // i2924, i14162) and five more inventory grants (inventory_grant_sources.py: i20057,
        // i22190, i22650, i22651, i25297).
        // The map campfires add three burning fields (campfire_item_profiles.py: i1998-i2000).
        assert_eq!(
            state.item_profiles().count(),
            10_818
                + admitted.len()
                + 9
                + 2
                + 2
                + 3
                + 10
                + 29
                + 2
                + 7
                + 1
                + 23
                + 3
                + 7
                + 201
                + 3
                + 5
                + 1
                + 6
                + 5
                + 19 // Digging and fishing terrain in gathering_item_profiles.CRAFT_TERRAIN.
                + 200
                + 73
                + 1
                + 24
                + 4
                + 6
                + 4
                + 3
                + 3
                + 5
                + 3
                + 6 // Four searing fires and two traps from campfire_item_profiles.MAP_IDS.
                + 2 // Client admissions add i908 and i8903.
        );
        for key in admitted {
            let policy = state.item_policy(key, "definition-r1").unwrap();
            let record = policy.record();
            assert!(record.admission.materializable, "{key}");
            assert!(
                record
                    .admission
                    .legal_destinations
                    .contains(&NativeItemDestination::CharacterInventory),
                "{key}"
            );
            assert!(
                matches!(&record.semantics.classification, F::Known(value)
                if matches!(value.item_type, F::NotApplicable | F::Known(ReferenceItemType::Container))),
                "{key}"
            );
            assert!(
                matches!(record.semantics.temporal, F::NotApplicable | F::Known(_)),
                "{key}"
            );
        }
        Ok(())
    }

    #[test]
    fn itemcap_loader_enforces_the_full_cohort_record_boundary() -> Result<(), ContentError> {
        // Stated here on its own: the limit of the resource contract, version 3.
        const CONTRACT_RECORDS: usize = 12_700;
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let baseline = qualify_native_entry_room(test_source(1).unwrap().world_id).unwrap();
        let mut supplied = input();
        let production = NativeGameplayInput::from_manifest(&manifest)?;
        let mut bank: ItemProfilesDocument =
            serde_json::from_slice(&production.item_profiles.unwrap().bytes).unwrap();
        let existing: BTreeSet<_> = bank
            .records
            .iter()
            .map(|record| record.production_binding.external_id.clone())
            .collect();
        let binding_table: Value = serde_json::from_slice(include_bytes!(
            "../../../../../imports/crystalserver/bindings/items.json"
        ))
        .unwrap();
        let additional = CONTRACT_RECORDS + 1 - bank.records.len();
        assert!(additional > 1);
        // Exercise the remaining budget with distinct, exactly bound Crystal
        // identities. These fixtures supply no mechanics or materialization
        // permission. Every published profile is present unchanged.
        let held = NativeItemAdmission {
            materializable: false,
            stack_class: NativeItemStackClass::NonStackable,
            legal_destinations: vec![NativeItemDestination::Ground],
        };
        let unknown_attributes: NativeItemAttributes = serde_json::from_value(serde_json::json!({
            "speed_bonus": null,
            "blocks_movement": null,
            "blocks_projectile": null,
            "immovable_block_solid": null,
            "has_height": null,
        }))
        .unwrap();
        let additional_records = binding_table["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|value| {
                value["disposition"] == "EXACT"
                    && !existing.contains(value["external_id"].as_str().unwrap())
            })
            .take(additional)
            .map(|value| {
                let binding: super::super::project::ProjectV2SourceIdentityBinding =
                    serde_json::from_value(value.clone()).unwrap();
                ItemProfileRecord {
                    authoring: serde_json::from_value(
                        serde_json::json!({ "item": binding.target }),
                    )
                    .unwrap(),
                    semantics: super::super::ReferenceItemSemantics::default(),
                    attributes: unknown_attributes.clone(),
                    admission: held.clone(),
                    production_definition: NativeProductionItemDefinition {
                        family: "Item".to_owned(),
                        production_key: binding.target.key.clone(),
                        revision_ref: binding.target.revision.clone(),
                    },
                    production_binding: binding,
                    production_binding_qualification: None,
                }
            });
        bank.records.extend(additional_records);
        assert_eq!(bank.records.len(), CONTRACT_RECORDS + 1);
        let beyond_limit = bank.records.pop().unwrap();
        supplied.item_profiles = Some(pin_composed_item_profiles(&bank)?);
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied)?;
        let state = decode(&artifact.server_artifact)?.state;
        assert_eq!(state.item_profiles().count(), CONTRACT_RECORDS);

        bank.records.push(beyond_limit);
        supplied.item_profiles = Some(pin_composed_item_profiles(&bank)?);
        assert!(matches!(
            compile_native_gameplay(baseline.compiled(), &supplied),
            Err(ContentError::InvalidArtifact(reason)) if reason == "native gameplay item profile discriminator or bounds"
        ));
        Ok(())
    }

    #[test]
    fn itemhold_q_resolved_catalogue_materializes_and_remaining_holds_reject() {
        use super::super::ReferenceItemField as F;
        use crate::domain::timed_item::TimedValues;
        use crate::domain::timed_item_host::TimedDefinitionSource;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = starting_loadout_input::merge(
            Some(pinned(include_bytes!(
                "../../../../../content/items/definitions/spell-native-profiles.json"
            ))),
            Some(pinned(include_bytes!(
                "../../../../../content/items/definitions/starting-loadout-profiles.json"
            ))),
        )
        .unwrap();
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        for id in [
            2881, 2882, 3054, 3056, 3083, 3572, 12369, 14156, 33330, 39546, 44179, 52732,
        ] {
            let policy = decoded
                .state
                .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                .unwrap();
            let record = policy.record();
            assert!(record.admission.materializable, "Item {id}");
            assert_eq!(
                record.admission.stack_class,
                NativeItemStackClass::NonStackable
            );
            assert!(
                record
                    .admission
                    .legal_destinations
                    .contains(&NativeItemDestination::CharacterInventory)
            );
            assert_eq!(record.semantics.container, F::NotApplicable);
            assert_eq!(record.semantics.temporal, F::NotApplicable);
            if let Some(weight) = match id {
                33330 => Some(7500),
                44179 => Some(60),
                52732 => Some(90),
                _ => None,
            } {
                assert!(
                    matches!(&record.semantics.physical, F::Known(p) if p.weight == F::Known(weight))
                );
            }
            if let Some(count) = match id {
                3054 | 3056 => Some(200),
                3083 => Some(150),
                _ => None,
            } {
                assert!(
                    matches!(&record.semantics.charges, F::Known(charges) if charges.count == F::Known(count))
                );
                let target = super::super::ReferenceItemTarget {
                    key: record.production_definition.production_key.clone(),
                    revision: record.production_definition.revision_ref.clone(),
                };
                let timed = record
                    .semantics
                    .resolve_timed_definition(&target)
                    .unwrap()
                    .unwrap();
                assert_eq!(timed.full, TimedValues::new(Some(count), None).unwrap());
            }
            if matches!(id, 2881 | 2882) {
                assert!(
                    matches!(&record.semantics.fluid, F::Known(fluid) if fluid.fluid_type == F::NotApplicable)
                );
            }
        }
        // Main admits starter Item 34017; keep a held row and an unknown ID here.
        for id in [1000, 54609] {
            assert!(
                decoded
                    .state
                    .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                    .is_none()
            );
        }
        for (field, reason) in [
            ("weight", "ITEMHOLD-Q exact Wiki recipe"),
            ("revision", "native gameplay item production binding"),
        ] {
            let mut profiles: Value =
                serde_json::from_slice(&supplied.item_profiles.as_ref().unwrap().bytes).unwrap();
            let bottle = profiles["records"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|r| {
                    r["production_definition"]["production_key"] == "oteryn:item.tibia.i44179"
                })
                .unwrap();
            if field == "weight" {
                bottle["semantics"]["physical"]["value"]["weight"]["value"] = 0.into();
            } else {
                bottle["production_binding"]["source_revision"] = "unqualified".into();
            }
            let mut bad = supplied.clone();
            bad.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
            assert!(matches!(compile_native_gameplay(baseline.compiled(), &bad),
                Err(ContentError::InvalidArtifact(found)) if found == reason));
        }
    }

    #[test]
    fn sugar_corpse_source_binding_and_ground_policy_are_closed() {
        // Canary47df sugar_daddy.lua:24; Crystal201189f items.cpp:163-174.
        // The source DAT-only body keeps the actual loader's capacity8, and
        // its physical corpse admission never grants carried Item custody.
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        let raw =
            include_bytes!("../../../../../content/items/definitions/spell-native-profiles.json");
        supplied.item_profiles = Some(pinned(raw));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        let body = decoded
            .state
            .item_policy("oteryn:item.tibia.i48416", "definition-r1")
            .unwrap()
            .record();
        assert_eq!(
            body.admission.legal_destinations,
            [NativeItemDestination::Ground]
        );
        let original: Value = serde_json::from_slice(raw).unwrap();
        for (field, value, reason) in [
            (
                "/semantics/container/value/capacity/value",
                serde_json::json!(9),
                "W02 Sugar corpse source policy",
            ),
            (
                "/admission/legal_destinations",
                serde_json::json!(["CharacterInventory", "Ground"]),
                "W02 Sugar corpse source policy",
            ),
            (
                "/semantics/physical/value/pickupable/value",
                serde_json::json!(true),
                "W02 Sugar corpse source policy",
            ),
            (
                "/production_binding/source_revision",
                serde_json::json!("unqualified"),
                "native gameplay item production binding",
            ),
        ] {
            let mut profiles = original.clone();
            let body = profiles["records"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| {
                    row["production_definition"]["production_key"] == "oteryn:item.tibia.i48416"
                })
                .unwrap();
            *body.pointer_mut(field).unwrap() = value;
            let mut bad = supplied.clone();
            bad.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
            assert!(matches!(compile_native_gameplay(baseline.compiled(), &bad),
                Err(ContentError::InvalidArtifact(found)) if found == reason));
        }
    }

    #[test]
    fn hireling_lamp_inbox_destination_is_source_bound_and_not_portable() {
        use super::super::ReferenceItemField as F;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        let raw =
            include_bytes!("../../../../../content/items/definitions/spell-native-profiles.json");
        supplied.item_profiles = Some(pinned(raw));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        let lamp = decoded
            .state
            .item_policy("oteryn:item.tibia.i29432", "definition-r1")
            .unwrap()
            .record();
        assert_eq!(
            lamp.admission.legal_destinations,
            [NativeItemDestination::CharacterInbox]
        );
        assert_eq!(
            lamp.admission.stack_class,
            NativeItemStackClass::NonStackable
        );
        assert!(matches!(&lamp.semantics.physical, F::Known(physical)
            if physical.movable == F::Known(false) && physical.weight == F::Known(1_000)));
        let original: Value = serde_json::from_slice(raw).unwrap();
        let lamp_index = original["records"]
            .as_array()
            .unwrap()
            .iter()
            .position(|row| {
                row["production_definition"]["production_key"] == "oteryn:item.tibia.i29432"
            })
            .unwrap();
        let coin_index = original["records"]
            .as_array()
            .unwrap()
            .iter()
            .position(|row| {
                row["production_definition"]["production_key"] == "oteryn:item.tibia.i3031"
            })
            .unwrap();
        for mutation in 0..3 {
            let mut profiles = original.clone();
            match mutation {
                0 => {
                    profiles["records"][lamp_index]["semantics"]["physical"]["value"]["movable"] =
                        serde_json::json!({"state":"KNOWN", "value":true})
                }
                1 => {
                    profiles["records"][lamp_index]["admission"]["legal_destinations"] =
                        serde_json::json!(["CharacterInventory", "CharacterInbox"])
                }
                _ => {
                    profiles["records"][coin_index]["admission"]["legal_destinations"] =
                        serde_json::json!(["CharacterInbox"])
                }
            }
            supplied.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
            assert!(
                compile_native_gameplay(baseline.compiled(), &supplied).is_err(),
                "a source/definition/destination substitution must not grant the new Inbox surface"
            );
        }
    }

    #[test]
    fn item_spell_augments_artifact_roundtrip_and_bounds() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        )));
        let mut profiles: Value =
            serde_json::from_slice(&supplied.item_profiles.as_ref().unwrap().bytes).unwrap();
        let augment =
            serde_json::json!({"spell":"a".repeat(128),"kind":"base_damage","value":100000});
        profiles["records"][0]["attributes"]["spell_augments"] =
            serde_json::json!(vec![augment; 16]);
        supplied.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        let records = decoded.state.items.as_ref().unwrap();
        assert_eq!(records.records[0].attributes.spell_augments.len(), 16);
        for invalid in [
            serde_json::json!([{ "spell":"a".repeat(129), "kind":"base_damage", "value":0 }]),
            serde_json::json!([{ "spell":"a", "kind":"base_damage", "value":100001 }]),
            serde_json::json!([{ "spell":"a", "kind":"cooldown", "value":86400001 }]),
            serde_json::json!(vec![
                serde_json::json!({"spell":"a","kind":"base_healing","value":0});
                17
            ]),
            serde_json::json!([{ "spell":"", "kind":"base_damage", "value":0 }]),
            serde_json::json!([{ "spell":"a", "kind":"wheel", "value":0 }]),
        ] {
            profiles["records"][0]["attributes"]["spell_augments"] = invalid;
            supplied.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
            assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
        }
    }

    #[test]
    fn m07_too_hot_tools_survive_native_artifact_with_portable_custody() {
        use super::super::ReferenceItemField as F;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        )));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        for item in [36543, 36544, 36545] {
            let key = format!("oteryn:item.tibia.i{item}");
            let record = decoded
                .state
                .item_policy(&key, "definition-r1")
                .expect("qualified Too Hot tool")
                .record();
            assert!(record.admission.materializable);
            assert_eq!(
                record.admission.legal_destinations,
                [
                    NativeItemDestination::CharacterInventory,
                    NativeItemDestination::Ground
                ]
            );
            assert!(matches!(&record.semantics.physical, F::Known(physical)
                if physical.movable == F::Known(true) && physical.weight == F::Known(850)));
        }
    }

    #[test]
    fn m07_fire_bug_profile_survives_native_artifact_with_portable_custody() {
        use super::super::ReferenceItemField as F;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        )));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        let record = decoded
            .state
            .item_policy("oteryn:item.tibia.i5467", "definition-r1")
            .expect("qualified Machinery Fire Bug")
            .record();
        assert!(record.admission.materializable);
        assert_eq!(
            record.admission.legal_destinations,
            [
                NativeItemDestination::CharacterInventory,
                NativeItemDestination::Ground
            ]
        );
        assert!(matches!(&record.semantics.physical, F::Known(physical)
            if physical.movable == F::Known(true) && physical.weight == F::Known(3050)));
    }

    #[test]
    fn m07_lion_flower_profile_preserves_annotation_without_an_active_deadline() {
        use super::super::ReferenceItemField as F;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        )));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        let record = decoded
            .state
            .item_policy("oteryn:item.tibia.i21389", "definition-r1")
            .expect("qualified Lion Beauty input")
            .record();
        assert!(record.admission.materializable);
        let F::Known(temporal) = &record.semantics.temporal else {
            panic!("source duration annotation must survive artifact loading");
        };
        assert_eq!(
            temporal.duration,
            F::Known(super::super::ReferenceMilliseconds(3_600_000))
        );
        // Crystal 201189f8 items.xml:42586-42590 declares a one-hour duration.
        // This is the admitted clock representation, not an instantiated Item deadline.
        assert_eq!(
            temporal.consumption_mode,
            F::Known(super::super::ReferenceTemporalMode::DurableAbsoluteDeadline)
        );
        assert_eq!(temporal.stop_duration, F::Known(false));
        assert_eq!(temporal.decay_target, F::NotApplicable);
    }

    #[test]
    fn writable_profiles_survive_native_artifact_and_preserve_definition_admission() {
        use super::super::ReferenceItemField as F;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        )));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        for (id, maximum) in [
            (2813, 511),
            (2815, 511),
            (2598, 1023),
            (3505, 1999),
            (3507, 79),
        ] {
            let record = decoded
                .state
                .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                .unwrap()
                .record();
            // E09 mail (#2755) admits the letter and the parcel label as carried items
            // (Crystal items.xml 3505 maxtextlen 1999, 3507 maxtextlen 79).
            assert_eq!(
                record.admission.materializable,
                matches!(id, 2815 | 3505 | 3507)
            );
            assert_eq!(
                record.admission.stack_class,
                NativeItemStackClass::NonStackable
            );
            let F::Known(text) = &record.semantics.readable_writeable else {
                panic!("qualified document semantics missing");
            };
            assert_eq!(text.readable, F::Known(true));
            assert_eq!(text.writeable, F::Known(true));
            assert_eq!(text.max_text_length, F::Known(maximum));
            assert_eq!(text.write_once_target, F::NotApplicable);
        }
        // W15b admits the quest book 2816 as a chest child. The cyclic
        // write-once mapping remains unqualified, and 2837 stays unadmitted.
        let book = decoded
            .state
            .item_policy("oteryn:item.tibia.i2816", "definition-r1")
            .unwrap()
            .record();
        assert!(book.admission.materializable);
        assert!(matches!(&book.semantics.readable_writeable,
            F::Known(text) if text.write_once_target == F::Unknown
                && text.writeable == F::Known(true)
                && text.max_text_length == F::Known(1023)));
        assert!(
            decoded
                .state
                .item_policy("oteryn:item.tibia.i2837", "definition-r1")
                .is_none()
        );
        for (source, target) in [(2817, 2819), (2818, 2834), (2839, 2824)] {
            let record = decoded
                .state
                .item_policy(&format!("oteryn:item.tibia.i{source}"), "definition-r1")
                .unwrap()
                .record();
            let F::Known(text) = &record.semantics.readable_writeable else {
                panic!("write-once source missing");
            };
            let F::Known(to) = &text.write_once_target else {
                panic!("write-once transform missing");
            };
            assert_eq!(to.key, format!("oteryn:item.tibia.i{target}"));
            let fixed = decoded
                .state
                .item_policy(&to.key, &to.revision)
                .unwrap()
                .record();
            assert!(matches!(&fixed.semantics.readable_writeable,
                F::Known(text) if text.readable == F::Known(true)
                    && text.writeable == F::Known(false)
                    && text.write_once_target == F::NotApplicable));
        }
        for id in [27932, 27933, 27934] {
            let record = decoded
                .state
                .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                .unwrap()
                .record();
            assert!(matches!(&record.semantics.readable_writeable,
                F::Known(text) if text.max_text_length == F::Known(1500)));
        }
        let profiles: Value =
            serde_json::from_slice(&supplied.item_profiles.as_ref().unwrap().bytes).unwrap();
        for failure in ["writable", "unknown", "missing", "cycle"] {
            let mut changed = profiles.clone();
            let rows = changed["records"].as_array_mut().unwrap();
            if failure == "missing" {
                rows.retain(|row| row["production_binding"]["external_id"] != "2819");
            } else {
                let fixed = rows
                    .iter_mut()
                    .find(|row| row["production_binding"]["external_id"] == "2819")
                    .unwrap();
                let text = &mut fixed["semantics"]["readable_writeable"]["value"];
                text["writeable"] = if failure == "unknown" {
                    serde_json::json!({"state":"UNKNOWN"})
                } else {
                    serde_json::json!({"state":"KNOWN","value":true})
                };
                if failure == "cycle" {
                    text["write_once_target"] = serde_json::json!({"state":"KNOWN","value":{
                        "key":"oteryn:item.tibia.i2817","revision":"definition-r1"
                    }});
                }
            }
            supplied.item_profiles = Some(pinned(&serde_json::to_vec(&changed).unwrap()));
            assert!(
                compile_native_gameplay(baseline.compiled(), &supplied).is_err(),
                "{failure}"
            );
        }
        for (field, replacement, accepted) in [
            (
                "max_text_length",
                serde_json::json!({"state":"KNOWN","value":4000}),
                true,
            ),
            (
                "max_text_length",
                serde_json::json!({"state":"KNOWN","value":4001}),
                false,
            ),
            (
                "max_text_length",
                serde_json::json!({"state":"KNOWN","value":0}),
                false,
            ),
            (
                "max_text_length",
                serde_json::json!({"state":"UNKNOWN"}),
                false,
            ),
            (
                "readable",
                serde_json::json!({"state":"KNOWN","value":false}),
                false,
            ),
        ] {
            let mut changed = profiles.clone();
            let row = changed["records"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|r| r["production_binding"]["external_id"] == "2815")
                .unwrap();
            row["semantics"]["readable_writeable"]["value"][field] = replacement;
            supplied.item_profiles = Some(pinned(&serde_json::to_vec(&changed).unwrap()));
            assert_eq!(
                compile_native_gameplay(baseline.compiled(), &supplied).is_ok(),
                accepted
            );
        }
        for field in ["admission", "semantics", "unknown_stack"] {
            let mut changed = profiles.clone();
            let row = changed["records"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|r| r["production_binding"]["external_id"] == "2815")
                .unwrap();
            if field == "admission" {
                row["admission"]["stack_class"] = serde_json::json!("StackCapable");
            } else if field == "semantics" {
                row["semantics"]["stack"] = serde_json::json!({"state":"KNOWN","value":{
                    "stackable":{"state":"KNOWN","value":true},"stack_max":{"state":"KNOWN","value":100}
                }});
            } else {
                row["semantics"]["stack"] = serde_json::json!({"state":"UNKNOWN"});
            }
            supplied.item_profiles = Some(pinned(&serde_json::to_vec(&changed).unwrap()));
            assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
        }
    }
    #[test]
    fn equipment_review_oversized_composed_provider_keeps_all_item_facts()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut source: ItemProfilesDocument = serde_json::from_slice(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        ))?;
        // Exercise the compact encoding before the independent Item identity and count checks.
        let legacy_len = serde_json::to_vec(&source)?.len();
        if legacy_len <= LEGACY_ITEM_PROFILE_ENCODING_LIMIT {
            let sample = source
                .records
                .first()
                .ok_or("Item profile fixture")?
                .clone();
            let row_len = serde_json::to_vec(&sample)?.len() + 1;
            let copies = (LEGACY_ITEM_PROFILE_ENCODING_LIMIT - legacy_len) / row_len + 1;
            source.records.extend(std::iter::repeat_n(sample, copies));
        }
        assert!(serde_json::to_vec(&source)?.len() > LEGACY_ITEM_PROFILE_ENCODING_LIMIT);
        let pin = pin_composed_item_profiles(&source)?;
        qualify(&pin, MAX_ITEM_PROFILES)?;
        let authored = source
            .records
            .iter()
            .position(|record| record.production_binding.source_key == authored_items::SOURCE)
            .ok_or("first-party constructor fixture")?;
        let encoded: Value = serde_json::from_slice(&pin.bytes)?;
        assert_eq!(
            encoded["records"][authored]["semantics"],
            serde_json::to_value(&source.records[authored].semantics)?,
            "compaction must preserve the raw semantics sealed by constructor receipts"
        );
        assert!(
            serde_json::from_slice::<ItemProfilesDocument>(&pin.bytes)? == source,
            "compaction must round-trip every known and unknown fact"
        );
        Ok(())
    }

    #[test]
    fn equipment_review_rebuild_preserves_issued_item_provider_encoding()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::qualify_selected_native_gameplay_room;

        let fixture = input();
        let scratch =
            std::env::temp_dir().join(format!("oteryn-item-issuance-{}", std::process::id()));
        std::fs::create_dir_all(&scratch)?;
        let write = |name: &str, bytes: &[u8]| -> Result<Value, std::io::Error> {
            std::fs::write(scratch.join(name), bytes)?;
            Ok(serde_json::json!({"path": name, "sha256": hex(sha256(bytes))}))
        };
        let source: ItemProfilesDocument = serde_json::from_slice(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        ))?;
        let item = |id: &str| {
            source
                .records
                .iter()
                .find(|record| record.production_binding.external_id == id)
                .cloned()
                .ok_or("fixture Item")
        };
        let provider = |records| {
            serde_json::to_vec(&ItemProfilesDocument {
                schema: source.schema.clone(),
                records,
            })
        };
        let base = provider(vec![item("3264")?])?;
        let updates = serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_NATIVE_ITEM_UPDATES/v1",
            "base_sha256": hex(sha256(&base)),
            "records": [item("3264")?],
        }))?;
        let supplement = provider(vec![item("3031")?])?;
        let manifest = scratch.join("manifest.json");
        std::fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "schema": "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v2",
                "catalog": write("catalog.json", &fixture.catalog.bytes)?,
                "source_selection": write("selection.json", &fixture.source_selection.bytes)?,
                "creature_profiles": write("creatures.json", &fixture.creature_profiles.bytes)?,
                "presentation_profiles": write("presentation.json", &fixture.presentation_profiles.bytes)?,
                "item_profiles": write("items.json", &base)?,
                "item_profile_updates": write("updates.json", &updates)?,
                "starting_loadout_item_profiles": write("starter.json", &supplement)?,
            }))?,
        )?;
        let world = test_source(1)?.world_id;
        let mut issued = NativeGameplayInput::from_manifest(&manifest)?;
        issued.source_world = None;
        let items = issued
            .item_profiles
            .as_ref()
            .ok_or("composed Item provider")?;
        let encoded = std::str::from_utf8(&items.bytes)?;
        // Restore the historical serde field position only when a null was omitted.
        let legacy = encoded
            .split_inclusive(",\"rune_consumption\":")
            .map(|part| {
                let Some(prefix) = part.strip_suffix(",\"rune_consumption\":") else {
                    return part.to_owned();
                };
                if prefix
                    .rsplit_once(",\"immovable_block_solid\":")
                    .is_some_and(|(_, fields)| !fields.contains("\"field_condition\":"))
                {
                    format!("{prefix},\"field_condition\":null,\"rune_consumption\":")
                } else {
                    part.to_owned()
                }
            })
            .collect::<String>();
        issued.item_profiles = Some(pinned(legacy.as_bytes()));
        let qualified = qualify_selected_native_gameplay_room(world, &issued)?;
        let issuance = NativeEntryActivationIssuance {
            world_id: world,
            activation_sequence: 1,
            server_artifact_digest: qualified.compiled().server_digest(),
            client_artifact_digest: qualified.compiled().client_digest(),
            frame_binding_digest: qualified.frame_binding().digest(),
        };

        let restarted = NativeGameplayInput::from_manifest(&manifest)?;
        std::fs::remove_dir_all(scratch)?;
        activate_native_entry_room_with_gameplay(
            &mut ContentActivationController::new(),
            &NodeBootQuiescence::before_channel_runtime(),
            world,
            &issuance,
            &restarted,
        )?;
        Ok(())
    }

    #[test]
    fn equipment_review_legacy_galthen_robe_artifact_still_decodes()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let legacy_records = galthen_loot::legacy_robes()?;
        assert_eq!(legacy_records.len(), 3);
        let provider = input.item_profiles.as_ref().ok_or("Item provider")?;
        let mut items: ItemProfilesDocument = serde_json::from_slice(&provider.bytes)?;
        let room = qualify_native_entry_room(test_source(1)?.world_id)?;
        for legacy in legacy_records {
            let old = items
                .records
                .iter_mut()
                .find(|record| record.production_binding == legacy.production_binding)
                .ok_or("Galthen robe")?;
            *old = legacy;
            input.item_profiles = Some(pin_composed_item_profiles(&items)?);
            let artifact = compile_native_gameplay(room.compiled(), &input)?;
            assert!(
                decode(&artifact.server_artifact)?
                    .state
                    .item_policy_for_source_id(50255)
                    .is_some()
            );
        }
        Ok(())
    }

    fn with_crystal_equipment(
        check: impl FnOnce(&NativeGameplayState) -> Result<(), Box<dyn std::error::Error>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut supplied =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        supplied.source_world = None;
        let room = qualify_native_entry_room(test_source(1)?.world_id)?;
        let artifact = compile_native_gameplay(room.compiled(), &supplied)?;
        check(&decode(&artifact.server_artifact)?.state)
    }

    #[test]
    fn crystal_equipment_quiver_exclusion_claims() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup;
        with_crystal_equipment(|state| {
            let group = ["oteryn:equipment-group.non_quiver_left_hand"];
            for (slot, ids) in [
                (
                    5,
                    &[19356, 19362, 20082, 20083, 20084, 20085, 20086, 20087][..],
                ),
                (
                    6,
                    &[
                        19363, 19373, 20050, 20088, 20089, 20090, 20140, 21401, 22755, 22758,
                    ][..],
                ),
            ] {
                for id in ids {
                    let key = format!("oteryn:item.tibia.i{id}");
                    let policy = state
                        .equipment_policy(&key, "definition-r1")
                        .ok_or("equipment policy")?;
                    let claims = policy
                        .claims()
                        .iter()
                        .find(|(target, _)| *target == slot)
                        .and_then(|(_, claim)| claim.as_ref().ok())
                        .ok_or("equipment claim")?;
                    assert_eq!(claims.slots, [slot], "{key}");
                    assert_eq!(claims.groups, group, "{key}");
                }
            }
            Ok(())
        })
    }

    #[test]
    fn crystal_equipment_firewalker_expiry_target_has_feet_claim()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::{ReferenceItemField as F, ReferenceTemporalMode};
        use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup;
        with_crystal_equipment(|state| {
            let active = state
                .item_policy_for_source_id(9018)
                .ok_or("worn Firewalker boots")?;
            let F::Known(temporal) = &active.record().semantics.temporal else {
                return Err("Firewalker wear budget".into());
            };
            assert_eq!(
                temporal.consumption_mode,
                F::Known(ReferenceTemporalMode::AuthoritativeActiveTimeBudget)
            );
            let F::Known(target) = &temporal.decay_target else {
                return Err("Firewalker expiry target".into());
            };
            assert_eq!(target.key, "oteryn:item.tibia.i9020");
            let spent = state
                .equipment_policy(&target.key, &target.revision)
                .ok_or("spent Firewalker policy")?;
            assert!(
                spent.claims().iter().any(|(slot, claim)| *slot == 4
                    && claim.as_ref().is_ok_and(|claim| claim.slots == [4]))
            );
            Ok(())
        })
    }

    #[test]
    fn crystal_equipment_keeps_verified_global_weights() -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::ReferenceItemField as F;
        with_crystal_equipment(|state| {
            for (id, expected) in [
                (3101, 5800),
                (22765, 2250),
                (22766, 3400),
                (35520, 1200),
                (43860, 200),
                (47372, 2000),
                (49864, 6700),
                (49865, 6700),
                (49866, 6700),
                (49867, 8500),
                (49868, 8500),
                (50255, 12800),
                (51265, 1150),
                (51266, 1150),
                (51267, 1150),
                (51268, 1250),
                (51269, 1100),
                (52334, 8500),
                (52335, 6800),
                (52357, 6200),
                (52964, 850),
            ] {
                let policy = state
                    .item_policy_for_source_id(id)
                    .ok_or("portable item policy")?;
                let F::Known(physical) = &policy.record().semantics.physical else {
                    return Err(format!("Item {id} missing physical facts").into());
                };
                assert_eq!(physical.weight, F::Known(expected), "Item {id}");
                if id == 43860 {
                    assert_eq!(
                        policy.record().semantics.presentation,
                        F::Known(crate::content::ReferenceItemPresentation {
                            name: F::Known("bag you covet".into()),
                            description: F::Unknown,
                        })
                    );
                }
            }
            Ok(())
        })
    }

    #[test]
    fn crystal_equipment_forgemaster_shot_values_agree_with_item_facts()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::{
            ProjectV2RangedWeapon, ReferenceItemField as F, ReferenceSignedPoints,
        };
        with_crystal_equipment(|state| {
            let bow = state
                .item_policy_for_source_id(49520)
                .ok_or("Inferniarch bow")?;
            let bow = bow.record();
            assert!(matches!(&bow.semantics.weapon, F::Known(weapon)
                if weapon.attack == F::Known(ReferenceSignedPoints(6))));
            assert!(
                matches!(
                    bow.authoring.ranged,
                    Some(ProjectV2RangedWeapon::Distance { attack: 6, .. })
                ),
                "{:?}",
                bow.authoring.ranged
            );
            let rod = state
                .item_policy_for_source_id(49529)
                .ok_or("Inferniarch rod")?;
            assert!(
                matches!(rod.record().authoring.ranged, Some(ProjectV2RangedWeapon::Rod(ref rod)) if rod.mana_per_shot == 21),
                "{:?}",
                rod.record().authoring.ranged
            );
            Ok(())
        })
    }

    #[test]
    fn crystal_equipment_slice_two_loads_inventory_and_combat_facts()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::{ReferenceItemField as F, ReferenceSignedPoints};
        use oteryn_gameplay_domain::domain::equipment_policy_abi::{
            EquipmentBaseVocation, EquipmentPolicyLookup,
        };

        let baseline = qualify_native_entry_room(test_source(1)?.world_id)?;
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        )));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied)?;
        let decoded = decode(&artifact.server_artifact)?;
        let state = &decoded.state;
        let capture: Value = serde_json::from_str(include_str!(
            "../../../../../imports/crystalserver/facts/equipment-slice-two.json"
        ))?;
        let source = capture["records"]
            .as_array()
            .ok_or("Crystal source records")?;
        assert_eq!(source.len(), 183);
        let global = global_item_details(&[22127, 22129, 22130, 22132])?;
        let held = [22047, 22048, 22049, 22119, 22759, 22760, 25757, 25758];
        let mut qualified = 0;
        for row in source {
            let id = u32::try_from(row["id"].as_u64().ok_or("Crystal Item id")?)?;
            // These two held audit inputs are already admitted by the loot source.
            let separately_admitted = matches!(id, 22759 | 22760);
            if held.contains(&id) && !separately_admitted {
                assert!(state.item_policy_for_source_id(id).is_none(), "Item {id}");
                continue;
            }
            let item = state
                .item_policy_for_source_id(id)
                .ok_or_else(|| format!("missing native Item {id}"))?;
            let record = item.record();
            let semantics = &record.semantics;
            assert!(record.admission.materializable, "Item {id}");
            assert_eq!(
                record.admission.legal_destinations,
                [
                    NativeItemDestination::CharacterInventory,
                    NativeItemDestination::Ground
                ],
                "Item {id}"
            );
            let stackable = row["stackable"] == true;
            assert_eq!(
                record.admission.stack_class,
                if stackable {
                    NativeItemStackClass::StackCapable
                } else {
                    NativeItemStackClass::NonStackable
                },
                "Item {id}"
            );
            let F::Known(physical) = &semantics.physical else {
                return Err(format!("Item {id} is missing physical facts").into());
            };
            assert_eq!(physical.movable, F::Known(true), "Item {id}");
            assert_eq!(physical.pickupable, F::Known(true), "Item {id}");
            assert_eq!(
                physical.weight,
                F::Known(match id {
                    22765 => 2250,
                    22766 => 3400,
                    _ => row["xml"]["weight"]
                        .as_str()
                        .ok_or("Crystal weight")?
                        .parse()?,
                }),
                "Item {id}"
            );

            let slot = match row["clothes"].as_u64() {
                Some(0 | 6) => 5,
                Some(1) => 1,
                Some(2) => 7,
                Some(4) => 2,
                Some(5) => 6,
                Some(7) => 3,
                Some(8) => 4,
                None if id == 19400 => 5,
                None if matches!(id, 22043 | 22046 | 22050) => 10,
                _ => return Err(format!("Item {id} has unqualified slot").into()),
            };
            let definition = &record.production_definition;
            let policy = state
                .equipment_policy(&definition.production_key, &definition.revision_ref)
                .ok_or("equipment policy")?;
            let mut accepted = policy
                .claims()
                .iter()
                .filter_map(|(slot, result)| result.as_ref().ok().map(|claims| (*slot, claims)));
            let (target_slot, claims) = accepted
                .next()
                .ok_or_else(|| format!("Item {id} has no usable equipment claim"))?;
            assert!(accepted.next().is_none(), "Item {id}");
            assert_eq!(target_slot, slot, "Item {id}");
            let launcher = row["xml"]["ammotype"].is_string()
                && (row["registration"]["weapontype"] == "distance"
                    || row["xml"]["weapontype"] == "distance");
            let expected_slots = if row["xml"]["slottype"] == "two-handed" && !launcher {
                vec![5, 6]
            } else {
                vec![slot]
            };
            assert_eq!(claims.slots, expected_slots, "Item {id}");
            assert_eq!(
                claims.groups,
                if launcher || slot == 6 {
                    vec!["oteryn:equipment-group.non_quiver_left_hand"]
                } else {
                    vec![]
                },
                "Item {id}"
            );
            let client = global.get(&u64::from(id));
            let level = if let Some(details) = client {
                details["Required Level"]
                    .as_str()
                    .ok_or("Global equipment level")?
            } else {
                row["registration"]["level"].as_str().unwrap_or("0")
            };
            assert_eq!(claims.level, level.parse::<u16>()?, "Item {id}");
            let names = row["registration"]["vocation"].as_str().unwrap_or_default();
            let expected_vocations = [
                ("Druid", EquipmentBaseVocation::Druid),
                ("Knight", EquipmentBaseVocation::Knight),
                ("Monk", EquipmentBaseVocation::Monk),
                ("Paladin", EquipmentBaseVocation::Paladin),
                ("Sorcerer", EquipmentBaseVocation::Sorcerer),
            ]
            .into_iter()
            .filter_map(|(name, vocation)| {
                let allowed = if let Some(details) = client {
                    details["Vocations"]
                        .as_str()
                        .unwrap()
                        .split(", ")
                        .any(|global_name| global_name.eq_ignore_ascii_case(&format!("{name}s")))
                } else {
                    names.contains(name)
                };
                allowed.then_some(vocation)
            })
            .collect::<Vec<_>>();
            assert_eq!(claims.vocations, expected_vocations, "Item {id}");

            if let Some(armor) = row["xml"]["armor"].as_str() {
                assert!(
                    matches!(&semantics.protection, F::Known(protection)
                    if protection.armor == F::Known(ReferenceSignedPoints(armor.parse()?))),
                    "Item {id}"
                );
            }
            for field in ["attack", "defense", "extradef"] {
                let Some(points) = row["xml"][field].as_str() else {
                    continue;
                };
                let F::Known(weapon) = &semantics.weapon else {
                    return Err(format!("Item {id} is missing {field}").into());
                };
                let projected = match field {
                    "attack" => &weapon.attack,
                    "defense" => &weapon.defense,
                    _ => &weapon.extra_defense,
                };
                let expected = match (id, field) {
                    // Global Cyclopedia base defence supersedes the older Crystal values.
                    // Line numbers refer to docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl.
                    (17810, "defense") => 37, // 2564
                    // The approved Global Cyclopedia capture supersedes the
                    // Crystal defence for these two quest shields.
                    (19363, "defense") => 41,
                    (19373, "defense") => 45,
                    (20088, "defense") => 23, // 2741
                    (20089, "defense") => 26, // 2742
                    (20090, "defense") => 32, // 2743
                    (21401, "defense") => 15, // 2877
                    (22755, "defense") => 29, // 3099
                    (22758, "defense") => 50, // 3102
                    // Crystal gives its whole 22043-22050 ammunition range attack 20.
                    (22046, "attack") => 24,
                    (22050, "attack") => 16,
                    _ => points.parse()?,
                };
                assert_eq!(
                    *projected,
                    F::Known(ReferenceSignedPoints(expected)),
                    "Item {id} {field}"
                );
            }
            if separately_admitted {
                assert!(held.contains(&id));
                assert_eq!(
                    record
                        .authoring
                        .forge
                        .map(|forge| (forge.classification, forge.max_tier)),
                    Some((4, 10)),
                    "loot-qualified Forge Item {id}"
                );
            } else if row["paired_dependency"] != true {
                qualified += 1;
            }
        }
        assert_eq!(qualified, 171);

        let policy = |id| state.item_policy_for_source_id(id).ok_or("Crystal Item");
        use crate::content::item_abilities::{AbilitySkill, ItemAbility, item_ability_profile};
        let helmet = policy(22130)?;
        let abilities = item_ability_profile(&helmet.record().semantics)?;
        assert!(abilities.timed);
        assert_eq!(
            abilities.abilities,
            [
                // Client Cyclopedia capture and TibiaWiki: 22130 is the knight
                // axe fighting helmet; 22127 carries the magic level.
                ItemAbility::SkillBoost {
                    skill: AbilitySkill::Axe,
                    points: 1
                },
                ItemAbility::Protection {
                    element: crate::content::ReferenceResistanceKind::Physical,
                    percent: crate::content::ReferenceRationalPercent {
                        numerator: 4,
                        denominator: 1
                    },
                    field_only: false,
                },
            ]
        );
        assert!(
            matches!(&helmet.record().semantics.temporal, F::Known(temporal)
            if temporal.consumption_mode == F::Known(crate::content::ReferenceTemporalMode::DurableAbsoluteDeadline)
                && matches!(&temporal.decay_target, F::Known(target) if target.key == "oteryn:item.tibia.i22062"))
        );
        let crossbow = policy(19356)?;
        assert_eq!(
            crossbow.record().authoring.ranged,
            Some(crate::content::ProjectV2RangedWeapon::Distance {
                attack: 3,
                range_cells: 5,
                hit_chance: 2,
                max_hit_chance: 90,
                ammunition: crate::content::ReferenceAmmoType::Bolt,
            })
        );
        let cuirass = policy(22518)?;
        let protection = &cuirass.record().semantics.protection;
        assert!(
            matches!(protection, F::Known(p) if matches!(&p.resistances, F::Known(values)
            if values.iter().any(|value| value.kind == crate::content::ReferenceResistanceKind::Ice
                && value.percent == F::Known(crate::content::ReferenceRationalPercent { numerator: -8, denominator: 1 }))))
        );
        for (base, active, armor) in [(22061, 22134, 3), (23474, 23475, 7), (23477, 23476, 2)] {
            let base = policy(base)?;
            assert!(
                matches!(&base.record().semantics.protection, F::Known(protection)
                if protection.armor == F::Known(ReferenceSignedPoints(armor)))
            );
            let active_key = format!("oteryn:item.tibia.i{active}");
            assert!(
                matches!(&base.record().semantics.use_transform, F::Known(transforms)
                if transforms.targets.iter().any(|entry| entry.kind == crate::content::ReferenceTransformKind::Equip
                    && matches!(&entry.target, F::Known(target) if target.key == active_key)))
            );
            let active = policy(active)?;
            assert!(
                matches!(&active.record().semantics.temporal, F::Known(temporal)
                if temporal.consumption_mode == F::Known(crate::content::ReferenceTemporalMode::AuthoritativeActiveTimeBudget)
                    && temporal.duration == F::Known(crate::content::ReferenceMilliseconds(3_600_000)))
            );
        }
        Ok(())
    }

    #[test]
    fn ranged_profiles_survive_native_artifact_and_incomplete_weapon_is_rejected() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(include_bytes!(
            "../../../../../content/items/definitions/spell-native-profiles.json"
        )));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&artifact.server_artifact).unwrap();
        for id in [3277, 3349, 3350, 3446, 3447] {
            let policy = decoded
                .state
                .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                .unwrap();
            assert!(policy.record().authoring.ranged.is_some());
        }
        let mut profiles: Value =
            serde_json::from_slice(&supplied.item_profiles.as_ref().unwrap().bytes).unwrap();
        let bow = profiles["records"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["production_binding"]["external_id"] == "3350")
            .unwrap();
        bow["authoring"]["ranged"]
            .as_object_mut()
            .unwrap()
            .remove("ammunition");
        supplied.item_profiles = Some(pinned(&serde_json::to_vec(&profiles).unwrap()));
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
    }
    #[test]
    fn twenty_miles_overlays_reject_rehashed_invalid_records()
    -> Result<(), Box<dyn std::error::Error>> {
        let baseline = qualify_native_entry_room(test_source(1)?.world_id)?;
        let mut supplied = input();
        let items =
            include_bytes!("../../../../../content/items/definitions/spell-native-profiles.json");
        let appearances =
            include_bytes!("../../../../../content/presentations/bindings/spell-appearances.json");
        supplied.item_profiles = Some(pinned(items));
        compile_native_gameplay(baseline.compiled(), &supplied)?;

        let mut profiles: Value = serde_json::from_slice(items)?;
        let slab = profiles["records"]
            .as_array_mut()
            .ok_or("item records")?
            .iter_mut()
            .find(|row| {
                row["production_definition"]["production_key"] == "oteryn:item.tibia.i21753"
            })
            .ok_or("nacre slab profile")?;
        slab["unknown_field"] = true.into();
        supplied.item_profiles = Some(pinned(&serde_json::to_vec(&profiles)?));
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());

        let compile_appearance = |bytes: &[u8]| {
            super::super::native_spell_appearances::compile(
                bytes,
                super::super::digest::sha256(bytes),
            )
        };
        compile_appearance(appearances)?;
        let mut poses: Value = serde_json::from_slice(appearances)?;
        let swimming = poses["records"]
            .as_array_mut()
            .ok_or("appearance records")?
            .iter_mut()
            .find(|row| row["outfit_key"] == "oteryn:outfit.source.crystal.look267")
            .ok_or("swimming appearance")?;
        swimming["look_type"] = 268.into();
        assert!(compile_appearance(&serde_json::to_vec(&poses)?).is_err());
        Ok(())
    }

    /// Explicit local qualification of the real composed input, without runtime activation.
    #[test]
    #[ignore = "requires OTERYN_FULL_SPELL_TEST_MANIFEST from the explicit source producer"]
    fn actual_full_manifest_qualifies_source_world_and_all_owner_profiles() {
        let path = std::env::var_os("OTERYN_FULL_SPELL_TEST_MANIFEST")
            .expect("explicit full source manifest locator");
        let manifest_bytes = std::fs::read(Path::new(&path)).unwrap();
        let input = NativeGameplayInput::from_manifest(Path::new(&path)).unwrap();
        assert_eq!(manifest_bytes, std::fs::read(Path::new(&path)).unwrap());
        let world = test_source(1).unwrap().world_id;
        let source = input
            .source_world
            .as_ref()
            .expect("actual source world pin");
        let room = super::super::qualify_native_source_spell_world_with_gameplay(
            world,
            &input,
            &source.bytes,
        )
        .unwrap();
        let issued =
            super::super::qualify_native_entry_room_from_gameplay_manifest(world, Path::new(&path))
                .unwrap();
        let selected = super::super::qualify_selected_native_gameplay_room(world, &input).unwrap();
        for equivalent in [&issued, &selected] {
            assert_eq!(
                equivalent.compiled().server_digest(),
                room.compiled().server_digest()
            );
            assert_eq!(
                equivalent.compiled().client_digest(),
                room.compiled().client_digest()
            );
            assert_eq!(
                equivalent.frame_binding().digest(),
                room.frame_binding().digest()
            );
            assert_eq!(equivalent.entry_start(), room.entry_start());
        }
        let compiled = room.compiled();
        let staged = StagedGeneration::stage(
            &compiled.server_artifact,
            &compiled.client_artifact,
            compiled.expectation(),
        )
        .unwrap();
        assert_eq!(
            staged.runtime_state().native_source_world().unwrap(),
            source.bytes.as_slice()
        );
        // Change exactly one issued outer pin while retaining all source bytes.
        let mut other_server_bytes = compiled.server_artifact.clone();
        other_server_bytes[0] ^= 1;
        let wrong_server = compiled
            .with_native_artifact_pair(other_server_bytes, compiled.client_artifact.clone());
        assert!(matches!(
            StagedGeneration::stage(
                &compiled.server_artifact,
                &compiled.client_artifact,
                wrong_server.expectation()
            ),
            Err(ContentError::RevisionMismatch(
                "native source world outer issuance pins"
            ))
        ));
        let mut other_client_bytes = compiled.client_artifact.clone();
        other_client_bytes[0] ^= 1;
        let wrong_client = compiled
            .with_native_artifact_pair(compiled.server_artifact.clone(), other_client_bytes);
        assert!(matches!(
            StagedGeneration::stage(
                &compiled.server_artifact,
                &compiled.client_artifact,
                wrong_client.expectation()
            ),
            Err(ContentError::RevisionMismatch(
                "native source world outer issuance pins"
            ))
        ));
        let native = staged.runtime_state().native_gameplay().unwrap();
        assert_eq!(native.source_digest(), compiled.server_digest());
        assert_eq!(native.catalog().entries.len(), 246);
        // Compare all typed provider facts, including newly appended canonical
        // profiles, rather than fixing qualification to one historical pack size.
        let expected_creatures: CreatureProfilesDocument =
            serde_json::from_slice(&input.creature_profiles.bytes).unwrap();
        let expected_presentations: PresentationProfilesDocument =
            serde_json::from_slice(&input.presentation_profiles.bytes).unwrap();
        assert_eq!(
            serde_json::to_value(native.creature_profiles()).unwrap(),
            serde_json::to_value(&expected_creatures).unwrap()
        );
        assert_eq!(
            serde_json::to_value(native.presentation_profiles()).unwrap(),
            serde_json::to_value(&expected_presentations).unwrap()
        );
        let expected_items: ItemProfilesDocument =
            serde_json::from_slice(&input.item_profiles.as_ref().unwrap().bytes).unwrap();
        let expected_item_policy_count = expected_items.records.len();
        assert_eq!(
            native.items.as_ref().unwrap().records.len(),
            expected_item_policy_count
        );
        for species in [
            "rat",
            "skeleton",
            "druid_familiar",
            "knight_familiar",
            "monk_familiar",
            "paladin_familiar",
            "sorcerer_familiar",
        ] {
            let key = format!("canary:creature/{species}");
            assert!(
                native
                    .creature_profiles()
                    .records
                    .iter()
                    .any(|r| r.profile.target.key == key
                        && r.profile.target.revision == "canary-47dfd51f")
            );
            if species.ends_with("_familiar") {
                assert!(
                    native
                        .familiar_defenses()
                        .unwrap()
                        .defense(&key, "canary-47dfd51f")
                        .is_some()
                );
            }
        }
        let item = native.item_policy_for_source_id(40450).unwrap();
        assert_eq!(item.source_digest(), compiled.server_digest());
        assert!(item.record().production_binding_qualification.is_some());
        assert_eq!(
            native.training_formula().unwrap().content_revision(),
            input.build_training.as_ref().unwrap().content_revision
        );
        assert_eq!(
            native.magnitude_policy(),
            input.build_training.as_ref().unwrap().magnitude_policy
        );
        assert_eq!(
            native.familiar_config().unwrap().source_digest(),
            compiled.server_digest()
        );
        assert_eq!(
            native.wheel_profile().unwrap().source_digest(),
            compiled.server_digest()
        );
        assert_eq!(
            native.spell_appearances().unwrap().source_digest(),
            compiled.server_digest()
        );
        assert_eq!(
            room.movement_cells().scope().generation_digest,
            compiled.server_digest()
        );
        if let Some(directory) = std::env::var_os("OTERYN_FULL_SPELL_TEST_OUTPUT") {
            let directory = Path::new(&directory);
            std::fs::create_dir_all(directory).unwrap();
            std::fs::write(
                directory.join("server-artifact.bin"),
                &compiled.server_artifact,
            )
            .unwrap();
            std::fs::write(
                directory.join("client-artifact.bin"),
                &compiled.client_artifact,
            )
            .unwrap();
            let proof = serde_json::json!({
                "schema": "OTERYN_LOCAL_FULL_SPELL_ARTIFACT_QUALIFICATION/v1",
                "manifest_sha256": hex(sha256(&manifest_bytes)),
                "server_sha256": hex(compiled.server_digest()),
                "client_sha256": hex(compiled.client_digest()),
                "source_world_sha256": source.sha256,
                "executable_spell_count": 246,
                "creature_profile_count": native.creature_profiles().records.len(),
                "presentation_profile_count": native.presentation_profiles().records.len(),
                "item_policy_count": expected_item_policy_count,
                "qualification_boundary": "Actual source-world candidate compiled, strictly decoded and staged under both exact outer pins; runtime activation not performed",
                "production_stage": "Passed; altered server and client issuance pins rejected",
                "runtime_activation": "Not performed"
            });
            std::fs::write(
                directory.join("qualification-proof.json"),
                serde_json::to_vec_pretty(&proof).unwrap(),
            )
            .unwrap();
        }
        println!(
            "qualified and staged full source candidate: server={}, client={}, source_world={}",
            hex(compiled.server_digest()),
            hex(compiled.client_digest()),
            source.sha256
        );
    }
    /// SPAWN-BLOCK-1 (CREATURE-AI-0 §6.3): each served policy carries its own profile's
    /// `blocked_by_nearby_players`. The source rat is not blockable (`rat.lua` `isBlockable`);
    /// the same rat profile declared blockable serves a blockable policy.
    #[test]
    fn actual_profile_policies_carry_the_profile_spawn_blocking() {
        let input = input();
        let mut creatures: CreatureProfilesDocument =
            serde_json::from_slice(&input.creature_profiles.bytes).unwrap();
        let presentations: PresentationProfilesDocument =
            serde_json::from_slice(&input.presentation_profiles.bytes).unwrap();
        let rat = |policies: &[CompiledCreaturePolicy]| {
            policies
                .iter()
                .find(|p| p.display_name == "Rat")
                .unwrap()
                .blocked_by_nearby_players
        };
        let policies = creature_policies(&creatures, &presentations).unwrap();
        assert!(!rat(&policies));
        let mut declared = 0;
        for record in &mut creatures.records {
            let ProjectV2AuthoringProfileData::Creature(value) = &mut record.profile.data else {
                continue;
            };
            let Some(details) = value.details.as_mut() else {
                continue;
            };
            if details.display_name == "Rat" {
                details.spawn_eligibility.blocked_by_nearby_players = true;
                declared += 1;
            }
        }
        assert_eq!(declared, 1);
        let blocked = creature_policies(&creatures, &presentations).unwrap();
        assert!(rat(&blocked));
        assert_eq!(
            blocked
                .iter()
                .filter(|p| p.blocked_by_nearby_players)
                .count(),
            1
        );
    }
    #[test]
    fn actual_profile_policies_preserve_health_speed_look_cost_and_flags() {
        let input = input();
        let creatures: CreatureProfilesDocument =
            serde_json::from_slice(&input.creature_profiles.bytes).unwrap();
        let presentations: PresentationProfilesDocument =
            serde_json::from_slice(&input.presentation_profiles.bytes).unwrap();
        let policies = creature_policies(&creatures, &presentations).unwrap();
        let rat = policies.iter().find(|p| p.display_name == "Rat").unwrap();
        assert_eq!(
            (
                rat.maximum_health,
                rat.base_speed,
                rat.outfit_look_type,
                rat.mana_cost
            ),
            (20, 67, 21, Some(200))
        );
        assert!(rat.summonable && rat.convinceable && !rat.is_familiar);
        assert_eq!(rat.preferred_distance, Some(1));
        assert_eq!(rat.reward_boss, Some(false));
        let familiar = policies.iter().find(|p| p.is_familiar).unwrap();
        assert_eq!((familiar.maximum_health, familiar.base_speed), (10000, 154));
        assert_eq!(familiar.preferred_distance, Some(4));
        assert_eq!(
            familiar.condition_immunities,
            vec![ConditionType::Invisible, ConditionType::Paralysis]
        );
        let ProjectV2AuthoringProfileData::Creature(value) = &creatures.records[1].profile.data
        else {
            panic!("creature profile");
        };
        assert!(!value.details.as_ref().unwrap().flags.illusionable);
        assert!(
            value
                .details
                .as_ref()
                .unwrap()
                .condition_immunities
                .contains(&"invisible".into())
        );
    }
    fn object_profile_fixture() -> (CreatureProfilesDocument, PresentationProfilesDocument) {
        let supplied = input();
        let mut creatures: CreatureProfilesDocument =
            serde_json::from_slice(&supplied.creature_profiles.bytes).unwrap();
        let mut presentations: PresentationProfilesDocument =
            serde_json::from_slice(&supplied.presentation_profiles.bytes).unwrap();
        creatures.records.truncate(1);
        presentations.records.truncate(1);
        let ProjectV2AuthoringProfileData::Creature(creature) =
            &mut creatures.records[0].profile.data
        else {
            panic!("creature fixture");
        };
        creature.details.as_mut().unwrap().flags.illusionable = false;
        let ProjectV2AuthoringProfileData::Presentation(presentation) =
            &mut presentations.records[0].data
        else {
            panic!("presentation fixture");
        };
        presentation.asset_binding = Some("canary.appearance:object/2122".into());
        (creatures, presentations)
    }
    #[test]
    fn actual_object_presentation_qualifies_as_object_without_outfit_or_invisibility() {
        let (creatures, presentations) = object_profile_fixture();
        let policies = creature_policies(&creatures, &presentations).unwrap();
        let object = &policies[0];
        assert_eq!(object.outfit_look_type, 0);
        assert_eq!(object.object_look_type, Some(2122));
        assert_eq!(object.outfit_appearance(), None);
        assert!(!object.flags.illusionable);
        CompiledCreaturePolicies::from_active_artifact([1; 32], policies).unwrap();
    }
    #[test]
    fn object_presentation_rejects_noncanonical_bindings_and_conflicting_selection() {
        for binding in [
            "canary.appearance:object/0",
            "canary.appearance:object/02122",
            "canary.appearance:object/+2122",
            "canary.appearance:object/-2122",
            "canary.appearance:object/4294967296",
            "canary.appearance:object/",
            "canary.appearance:object/2122/extra",
            "crystal.appearance:object/2122",
        ] {
            let (creatures, mut presentations) = object_profile_fixture();
            let ProjectV2AuthoringProfileData::Presentation(presentation) =
                &mut presentations.records[0].data
            else {
                panic!("presentation fixture");
            };
            presentation.asset_binding = Some(binding.into());
            assert!(
                creature_policies(&creatures, &presentations).is_err(),
                "{binding}"
            );
        }
        for selection in [
            ProjectV2AppearanceSelection::OwnerFamiliarLook,
            ProjectV2AppearanceSelection::Invisible,
        ] {
            let (creatures, mut presentations) = object_profile_fixture();
            let ProjectV2AuthoringProfileData::Presentation(presentation) =
                &mut presentations.records[0].data
            else {
                panic!("presentation fixture");
            };
            presentation.selection = Some(selection);
            assert!(creature_policies(&creatures, &presentations).is_err());
        }
        for change in 0..2 {
            let (mut creatures, presentations) = object_profile_fixture();
            let ProjectV2AuthoringProfileData::Creature(creature) =
                &mut creatures.records[0].profile.data
            else {
                panic!("creature fixture");
            };
            let details = creature.details.as_mut().unwrap();
            if change == 0 {
                details.flags.illusionable = true;
            } else {
                details.summoning.is_familiar = true;
            }
            if change == 0 {
                let policies = creature_policies(&creatures, &presentations).unwrap();
                assert!(policies[0].flags.illusionable);
                assert_eq!(policies[0].object_look_type, Some(2122));
                assert_eq!(policies[0].outfit_appearance(), None);
                CompiledCreaturePolicies::from_active_artifact([1; 32], policies).unwrap();
            } else {
                assert!(creature_policies(&creatures, &presentations).is_err());
            }
        }
    }
    #[test]
    fn fugue_melee_admission_is_limited_to_the_exact_source_body() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/creatures/definitions/spell-native-profiles.json");
        let document: CreatureProfilesDocument =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let row = document
            .records
            .iter()
            .find(|r| r.profile.target.key == "oteryn:creature.fugue")
            .expect("production Fugue body");
        let melee = row.monster_melee.clone().expect("source melee");
        let ProjectV2AuthoringProfileData::Behavior(behavior) =
            &row.behavior.as_ref().unwrap().data
        else {
            unreachable!()
        };
        assert!(melee.validate(behavior).is_ok());
        for mutation in 0..6 {
            let mut changed = melee.clone();
            match mutation {
                0 => changed.source_repository = "unknown/creatures".into(),
                1 => changed.source_revision = "0".repeat(40),
                2 => changed.source_sha256 = "0".repeat(64),
                3 => changed.source_path = "other/fugue.lua".into(),
                4 => changed.minimum += 1,
                _ => changed.maximum += 1,
            }
            assert!(
                changed.validate(behavior).is_err(),
                "unqualified Fugue source mutation {mutation}"
            );
        }
    }

    #[test]
    fn monster_melee_requires_exact_active_schedule_and_explicit_approximation_status() {
        let mut creatures: CreatureProfilesDocument =
            serde_json::from_slice(&input().creature_profiles.bytes).unwrap();
        let presentations: PresentationProfilesDocument =
            serde_json::from_slice(&input().presentation_profiles.bytes).unwrap();
        let index = creatures.records.iter().position(|r| matches!(&r.behavior,
            Some(ProjectV2AuthoringProfile { data: ProjectV2AuthoringProfileData::Behavior(b), .. }) if !b.attacks.is_empty())).unwrap();
        let ProjectV2AuthoringProfileData::Behavior(behavior) =
            &creatures.records[index].behavior.as_ref().unwrap().data
        else {
            unreachable!()
        };
        let schedule = behavior.attacks[0].clone();
        let profile = NativeMonsterMeleeProfile {
            ability: schedule.ability,
            interval_ms: schedule.interval_ms,
            chance_ppm: schedule.chance_ppm,
            minimum: 0,
            maximum: 8,
            source_repository: "opentibiabr/canary".into(),
            source_revision: "99902524e052f37574194466c2949c576e4ab269".into(),
            source_path: "data-otservbr-global/monster/mammals/rat.lua".into(),
            source_sha256: "a".repeat(64),
            execution_status: "approximate_nonlethal_physical_melee".into(),
        };
        creatures.records[index].monster_melee = Some(profile.clone());
        assert!(creature_policies(&creatures, &presentations).is_ok());
        let mut primary_only = profile.clone();
        primary_only.execution_status = "primaryphysicalonly_omits_secondary_conditions".into();
        creatures.records[index].monster_melee = Some(primary_only);
        assert!(creature_policies(&creatures, &presentations).is_ok());
        for mutation in 0..4 {
            let mut invalid = profile.clone();
            match mutation {
                0 => invalid.interval_ms += 1,
                1 => invalid.source_sha256 = "unknown".into(),
                2 => invalid.execution_status = "retail_verified".into(),
                _ => invalid.source_path = "../unrelated.lua".into(),
            }
            creatures.records[index].monster_melee = Some(invalid);
            assert!(creature_policies(&creatures, &presentations).is_err());
        }
        creatures.records[index].monster_melee = Some(profile);
        creatures.records[index].behavior = None;
        assert!(creature_policies(&creatures, &presentations).is_err());
    }

    #[test]
    fn caller_artifact_activates_full_book_under_outer_pin_without_changing_baseline() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let room = qualify_native_entry_room_with_gameplay(world, &input()).unwrap();
        let selected =
            super::super::qualify_selected_native_gameplay_room(world, &input()).unwrap();
        assert_eq!(
            selected.compiled().server_digest(),
            room.compiled().server_digest()
        );
        assert_eq!(
            selected.compiled().client_digest(),
            room.compiled().client_digest()
        );
        assert_eq!(
            selected.frame_binding().digest(),
            room.frame_binding().digest()
        );
        assert_ne!(
            baseline.compiled().server_digest(),
            room.compiled().server_digest()
        );
        assert_eq!(
            baseline.compiled().client_artifact,
            room.compiled().client_artifact
        );
        assert_eq!(
            room.movement_cells().scope().generation_digest,
            room.compiled().server_digest()
        );
        assert_eq!(room.map_revision_digest(), baseline.map_revision_digest());
        assert_eq!(
            room.frame_binding().digest(),
            baseline.frame_binding().digest()
        );
        let entry = room.entry_start();
        // ENTRY-SPELL-TILES-1: the room's tile facts are qualified under the outer pin.
        assert!(
            room.movement_cells()
                .spell_tiles()
                .lookup(
                    room.movement_cells().scope(),
                    super::super::LogicalCell {
                        x: entry.x,
                        y: entry.y,
                        z: i32::from(entry.floor)
                    }
                )
                .is_ok_and(|tile| !tile.flags().protection_zone)
        );

        let issuance = NativeEntryActivationIssuance {
            world_id: world,
            activation_sequence: 1,
            server_artifact_digest: room.compiled().server_digest(),
            client_artifact_digest: room.compiled().client_digest(),
            frame_binding_digest: room.frame_binding().digest(),
        };
        let mut controller = ContentActivationController::new();
        let pin = activate_native_entry_room_with_gameplay(
            &mut controller,
            &NodeBootQuiescence::before_channel_runtime(),
            world,
            &issuance,
            &input(),
        )
        .unwrap();
        let active = controller.active().unwrap();
        let baseline_staged = StagedGeneration::stage(
            &baseline.compiled().server_artifact,
            &baseline.compiled().client_artifact,
            baseline.compiled().expectation(),
        )
        .unwrap();
        assert_eq!(
            active.server_record_count(),
            baseline_staged.runtime_state().server_record_count()
        );
        assert_eq!(
            decode(&room.compiled().server_artifact).unwrap().baseline,
            baseline.compiled().server_artifact.as_slice()
        );
        assert_eq!(
            pin.identity().server_artifact_digest(),
            room.compiled().server_digest()
        );
        let native = active.native_gameplay().unwrap();
        assert_eq!(
            native.source_digest(),
            pin.identity().server_artifact_digest()
        );
        assert_eq!(native.catalog().entries.len(), 246);
        for number in 1..=246 {
            assert!(
                native
                    .spell_book()
                    .source_indexed(std::num::NonZeroU32::new(number).unwrap())
                    .is_some()
            );
        }
        let classic = StagedGeneration::stage(
            &baseline.compiled().server_artifact,
            &baseline.compiled().client_artifact,
            baseline.compiled().expectation(),
        )
        .unwrap();
        assert!(classic.runtime_state().native_gameplay().is_none());
    }
    #[test]
    fn explicit_v2_items_bind_hash_and_reject_duplicate_or_invalid_authoring() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut extended = input();
        extended.item_profiles = Some(pinned(
            br#"{"schema":"OTERYN_NATIVE_ITEM_PROFILES/v1","records":[]}"#,
        ));
        let artifact = compile_native_gameplay(baseline.compiled(), &extended).unwrap();
        assert!(artifact.server_artifact.starts_with(MAGIC_V2));
        let decoded = decode(&artifact.server_artifact).unwrap();
        assert!(decoded.state.item_policy("missing", "missing").is_none());
        assert!(decoded.state.spell_appearances().is_none());
        assert!(decoded.state.training_formula().is_none());
        let mut changed = extended.clone();
        changed.item_profiles.as_mut().unwrap().bytes.push(b' ');
        assert!(compile_native_gameplay(baseline.compiled(), &changed).is_err());
        changed.item_profiles = Some(pinned(br#"{"schema":"wrong","records":[]}"#));
        assert!(compile_native_gameplay(baseline.compiled(), &changed).is_err());
        // A later section cannot implicitly authorize omitted owner providers.
        changed.item_profiles = None;
        changed.spell_appearances = Some(pinned(b"{}"));
        assert!(compile_native_gameplay(baseline.compiled(), &changed).is_err());
    }
    #[test]
    fn srx3_reward_binding_requires_complete_source_profile_at_real_decoder() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let records = boss_reward_bindings::qualified_records().unwrap();
        let original = serde_json::json!({
            "schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": records,
        });
        let mut supplied = input();
        let bytes = serde_json::to_vec(&original).unwrap();
        supplied.item_profiles = Some(pinned(&bytes));
        let compiled = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let decoded = decode(&compiled.server_artifact).unwrap();
        assert!(
            decoded
                .state
                .item_policy("oteryn:item.tibia.i43946", "definition-r1")
                .is_some()
        );
        let scroll = original["records"]
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["production_binding"]["external_id"] == "43946")
            .unwrap();
        let mut corrected = original.clone();
        for (weight, admissible) in [(120, true), (121, false)] {
            corrected["records"][scroll]["semantics"]["physical"]["value"]["weight"]["value"] =
                weight.into();
            let bytes = serde_json::to_vec(&corrected).unwrap();
            supplied.item_profiles = Some(pinned(&bytes));
            assert_eq!(
                compile_native_gameplay(baseline.compiled(), &supplied).is_ok(),
                admissible,
                "scroll weight {weight}"
            );
        }
        for pointer in [
            "/records/0/production_binding_qualification/scope",
            "/records/0/authoring/item/revision",
        ] {
            let mut changed = original.clone();
            *changed.pointer_mut(pointer).unwrap() = "unqualified-splice".into();
            let bytes = serde_json::to_vec(&changed).unwrap();
            supplied.item_profiles = Some(pinned(&bytes));
            assert!(
                compile_native_gameplay(baseline.compiled(), &supplied).is_err(),
                "{pointer}"
            );
        }
    }

    #[test]
    fn existing_twenty_two_record_baseline_is_preserved_exactly_by_envelope() {
        let source = test_source(3).unwrap();
        let baseline = super::super::production::compile_first_production(
            &source,
            super::super::production::FirstProductionCompileTarget::OrdinaryRelease,
        )
        .unwrap();
        let wrapped = compile_native_gameplay(&baseline, &input()).unwrap();
        let staged = StagedGeneration::stage(
            &wrapped.server_artifact,
            &wrapped.client_artifact,
            wrapped.expectation(),
        )
        .unwrap();
        assert_eq!(staged.runtime_state().server_record_count(), 23);
        assert_eq!(staged.runtime_state().client_record_count(), 6);
        assert_eq!(
            decode(&wrapped.server_artifact).unwrap().baseline,
            baseline.server_artifact.as_slice()
        );
    }
    #[test]
    fn explicit_v4_profiles_activate_and_bind_training_revision_and_appearance() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(
            br#"{"schema":"OTERYN_NATIVE_ITEM_PROFILES/v1","records":[]}"#,
        ));
        supplied.spell_appearances = Some(pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/spell_appearances.json"
        )));
        supplied.build_training = Some(NativeTrainingInput {
            profile: pinned(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/build-training.json"
            )),
            content_revision: "build-content-r1".into(),
            magnitude_policy:
                oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::Strict,
        });
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        assert!(artifact.server_artifact.starts_with(MAGIC_V4));
        let state = decode(&artifact.server_artifact).unwrap().state;
        assert_eq!(
            state.training_formula().unwrap().content_revision(),
            "build-content-r1"
        );
        assert_eq!(
            state.magnitude_policy(),
            oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::Strict
        );
        let mut baseline_test = supplied.clone();
        baseline_test
            .build_training
            .as_mut()
            .unwrap()
            .magnitude_policy =
            oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::BaselineTest;
        let test_artifact = compile_native_gameplay(baseline.compiled(), &baseline_test).unwrap();
        let test_state = decode(&test_artifact.server_artifact).unwrap().state;
        assert_eq!(
            test_state.magnitude_policy(),
            oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::BaselineTest
        );
        assert_ne!(test_artifact.server_digest(), artifact.server_digest());
        let appearances = state.spell_appearances().unwrap();
        let rat = appearances
            .for_creature("canary:creature/rat", "canary-47dfd51f")
            .unwrap();
        assert_eq!(rat.look_type(), 21);
        assert_eq!(rat.source_digest(), artifact.server_digest());
        let mut changed = supplied.clone();
        changed.build_training.as_mut().unwrap().content_revision = "build-content-r2".into();
        let other = compile_native_gameplay(baseline.compiled(), &changed).unwrap();
        assert_ne!(artifact.server_digest(), other.server_digest());
        assert!(
            StagedGeneration::stage(
                &other.server_artifact,
                &other.client_artifact,
                artifact.expectation()
            )
            .is_err()
        );
        let mut profile: Value =
            serde_json::from_slice(&changed.build_training.as_ref().unwrap().profile.bytes)
                .unwrap();
        profile["magic_base"] = 999.into();
        changed.build_training.as_mut().unwrap().profile =
            pinned(&serde_json::to_vec(&profile).unwrap());
        assert!(compile_native_gameplay(baseline.compiled(), &changed).is_err());
        let mut mismatched = supplied;
        let mut creatures: Value =
            serde_json::from_slice(&mismatched.creature_profiles.bytes).unwrap();
        creatures["records"][0]["profile"]["target"]["revision"] = "source-revision-changed".into();
        mismatched.creature_profiles = pinned(&serde_json::to_vec(&creatures).unwrap());
        assert!(compile_native_gameplay(baseline.compiled(), &mismatched).is_err());
    }
    #[test]
    fn altered_payload_with_correct_inner_hash_still_fails_independent_outer_pin() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let original = compile_native_gameplay(baseline.compiled(), &input()).unwrap();
        let mut changed = input();
        let mut document: Value = serde_json::from_slice(&changed.creature_profiles.bytes).unwrap();
        document["records"][0]["profile"]["target"]["revision"] =
            Value::String("canary-other-revision".into());
        changed.creature_profiles = pinned(&serde_json::to_vec(&document).unwrap());
        let altered = compile_native_gameplay(baseline.compiled(), &changed).unwrap();
        assert!(
            StagedGeneration::stage(
                &altered.server_artifact,
                &altered.client_artifact,
                original.expectation()
            )
            .is_err()
        );
        assert!(
            StagedGeneration::stage(
                &original.server_artifact,
                &original.client_artifact,
                baseline.compiled().expectation()
            )
            .is_err()
        );
    }
    #[test]
    fn v6_progression_section_is_pinned_strict_and_older_pins_carry_none() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let section = super::super::character_progression_content::test_support::section_bytes();
        let v5 = compile_native_gameplay(baseline.compiled(), &v6_input()).unwrap();
        assert!(
            decode(&v5.server_artifact)
                .unwrap()
                .state
                .progression()
                .is_none()
        );
        let mut supplied = v6_input();
        supplied.progression = Some(pinned(&section));
        let v6 = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        assert!(v6.server_artifact.starts_with(MAGIC_V6));
        assert_ne!(v5.server_digest(), v6.server_digest());
        let state = decode(&v6.server_artifact).unwrap().state;
        let content = state.progression().unwrap();
        assert_eq!(
            content.simulation(),
            "oteryn-simulation-determinism-exact-i64-v1"
        );
        assert_eq!(
            content,
            &CharacterProgressionContent::decode(&section).unwrap()
        );
        // Tampered section bytes fail the section digest.
        let mut tampered = v6.server_artifact.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(decode(&tampered).is_err());
        // A V6 artifact without the section, or with bytes after it, is refused.
        let cut = tampered.len() - section.len() - 36;
        let mut missing = v6.server_artifact[..cut].to_vec();
        assert!(decode(&missing).is_err());
        missing = v6.server_artifact.clone();
        missing.push(0);
        assert!(decode(&missing).is_err());
        // Progression requires the explicit V5 inputs.
        let mut bare = input();
        bare.progression = Some(pinned(&section));
        assert!(compile_native_gameplay(baseline.compiled(), &bare).is_err());
        // A section above 256 KiB is refused before it is framed.
        let mut oversized = v6_input();
        oversized.progression = Some(pinned(&vec![b' '; MAX_PROGRESSION_SECTION_BYTES + 1]));
        assert!(compile_native_gameplay(baseline.compiled(), &oversized).is_err());
        // Section bytes that are not a valid canonical progression document are refused.
        let mut invalid_section = v6_input();
        invalid_section.progression = Some(pinned(b"{}"));
        assert!(compile_native_gameplay(baseline.compiled(), &invalid_section).is_err());
    }

    #[test]
    fn forge_profile_corrections_are_served() -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Deserialize)]
        struct Correction {
            item: ProjectV2DefinitionRef,
            forge: crate::content::ProjectV2ItemForgeProfile,
        }

        let expected: Vec<Correction> = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-migration/forge-item-profile-corrections.json"
        ))?;
        assert!(!expected.is_empty());
        let manifest = std::env::var_os("OTERYN_FORGE_TEST_MANIFEST")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json")
            });
        let mut supplied = NativeGameplayInput::from_manifest(&manifest)?;
        supplied.source_world = None;
        let room = qualify_native_entry_room(test_source(1)?.world_id)?;
        let artifact = compile_native_gameplay(room.compiled(), &supplied)?;
        let state = decode(&artifact.server_artifact)?.state;
        for row in expected {
            let policy = state
                .item_policy(&row.item.key, &row.item.revision)
                .ok_or_else(|| format!("missing native Item policy for {}", row.item.key))?;
            assert_eq!(
                policy.record().authoring.forge,
                Some(row.forge),
                "{}",
                row.item.key
            );
        }
        Ok(())
    }

    #[test]
    fn itemglob3_loaded_item_stats() {
        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller.active().unwrap().native_gameplay().unwrap();
        let armor = native
            .item_policy("oteryn:item.tibia.i3361", "definition-r1")
            .unwrap();
        let forge = armor.record().authoring.forge.unwrap();
        assert_eq!((forge.classification, forge.max_tier), (1, 1));
        assert!(matches!(
            &armor.record().semantics.protection,
            crate::content::ReferenceItemField::Known(protection)
                if protection.armor == crate::content::ReferenceItemField::Known(crate::content::ReferenceSignedPoints(4))
        ));
        for (id, pointer, value) in [
            (
                8063,
                "/imbuement/value/slot_count/value",
                serde_json::json!(1),
            ),
            (
                8063,
                "/skill_modifiers/value/modifiers/value/0/parameter/value/value",
                serde_json::json!(2),
            ),
            (8078, "/weapon/value/defense/value", serde_json::json!(47)),
            (
                34088,
                "/protection/value/resistances/value/0/kind",
                serde_json::json!("HOLY"),
            ),
            (
                34088,
                "/equipment/value/patterns/value/0/level/value",
                serde_json::json!(400),
            ),
            (
                761,
                "/use_requirements/value/min_level/value",
                serde_json::json!(20),
            ),
        ] {
            let policy = native
                .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                .unwrap();
            let semantics = serde_json::to_value(&policy.record().semantics).unwrap();
            assert_eq!(
                semantics.pointer(pointer),
                Some(&value),
                "Item {id} {pointer}"
            );
        }
    }

    #[test]
    fn itemglob3_loaded_launcher_combat_values() {
        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller.active().unwrap().native_gameplay().unwrap();
        for (id, expected_range, expected_hit) in [(7438, 6, 3), (22866, 6, 3), (22867, 5, 3)] {
            let launcher = native
                .item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")
                .unwrap();
            assert!(
                matches!(
                    launcher.record().authoring.ranged,
                    Some(crate::content::ProjectV2RangedWeapon::Distance { range_cells, hit_chance, .. })
                        if (range_cells, hit_chance) == (expected_range, expected_hit)
                ),
                "launcher {id}: {:?}",
                launcher.record().authoring.ranged
            );
        }
    }

    #[test]
    fn production_crazed_beggar_reward_has_a_materializable_corpse() -> Result<(), String> {
        let key = "oteryn:creature.crazed_beggar";
        let world = test_source(1)
            .map_err(|error| format!("{error:?}"))?
            .world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("missing active native gameplay")?;
        let profile = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == key)
            .ok_or("missing Crazed Beggar profile")?;
        let ProjectV2AuthoringProfileData::Creature(profile) = &profile.profile.data else {
            return Err("expected a Creature profile".into());
        };
        let expected = profile
            .details
            .as_ref()
            .and_then(|details| details.corpse_item.as_ref())
            .ok_or("missing declared corpse")?;
        let reward = native
            .reward_table()
            .row(key)
            .map_err(|reason| format!("{key}: {}", reason.as_str()))?;
        let corpse = reward.corpse_item.as_ref().ok_or("missing reward corpse")?;
        assert_eq!(
            (&corpse.production_key, &corpse.revision_ref),
            (&expected.key, &expected.revision)
        );
        assert_eq!(
            serde_json::to_value(expected.family).ok(),
            Some(Value::from(corpse.family.as_str()))
        );
        assert_eq!(
            u64::try_from(reward.xp_amount.get()).ok(),
            profile.experience
        );
        let policy = native
            .item_policy(&corpse.production_key, &corpse.revision_ref)
            .ok_or("missing native corpse Item policy")?;
        assert!(policy.record().admission.materializable);
        assert_eq!(
            policy.record().admission.legal_destinations,
            [NativeItemDestination::Ground]
        );
        Ok(())
    }

    #[test]
    fn production_manifest_activates_with_the_rat_reward_row() {
        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller.active().unwrap().native_gameplay().unwrap();
        let rat = native.reward_table().row("oteryn:creature.rat").unwrap();
        assert_eq!(
            rat.xp_amount,
            oteryn_simulation_determinism::ExactI64::new(5)
        );
        assert!(!rat.loot_table.entries.is_empty());
        assert!(rat.boss.is_none());
        let ferumbras = native
            .reward_table()
            .row("oteryn:creature.ferumbras")
            .unwrap();
        assert_eq!(ferumbras.loot_table.entries.len(), 53);
        assert_eq!(
            ferumbras.loot_table_ref.as_ref().unwrap().production_key,
            "oteryn:loot.creature.ferumbras"
        );
        let boss = native
            .reward_table()
            .boss("oteryn:creature.ferumbras")
            .unwrap();
        assert_eq!(boss.category.as_str(), "nemesis");
    }
    #[test]
    fn legacy_loot_facts_use_active_item_stack_policy() -> Result<(), Box<dyn std::error::Error>> {
        // The predecessor loot section omitted stackable for these admitted Items.
        let mut loot: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/loot-tables.json"
        ))?;
        let legacy_keys = [
            "oteryn:item.tibia.i37109",
            "oteryn:item.tibia.i3577",
            "oteryn:item.tibia.i3032",
        ];
        for facts in loot["items"].as_array_mut().ok_or("loot Item facts")? {
            if legacy_keys.iter().any(|key| facts["item"]["key"] == *key) {
                facts
                    .as_object_mut()
                    .ok_or("loot Item fact")?
                    .remove("stackable");
            }
        }
        let world = test_source(1)?.world_id;
        let (controller, _) =
            activated_with_custom_loot_tables(world, None, Some(&serde_json::to_vec(&loot)?));
        let native = controller
            .active()
            .ok_or("active generation")?
            .native_gameplay()
            .ok_or("native gameplay")?;
        let rewards = native.reward_table();
        let wolf = rewards
            .row("oteryn:creature.wolf")
            .map_err(|reason| reason.as_str())?;
        let boss = rewards
            .row("oteryn:creature.glooth_fairy")
            .map_err(|reason| reason.as_str())?;
        let sliver = rewards.forge_sliver().ok_or("admitted Fiendish sliver")?;
        let find_stack = |table: &crate::content::creature_reward::CreatureRewardRow, key| {
            table.loot_table.entries.iter().any(|entry| {
                entry.item.production_key == key && entry.max_count > 1 && entry.details.stackable
            })
        };
        assert_eq!(
            (
                sliver.details.stackable,
                find_stack(&wolf, legacy_keys[1]),
                find_stack(&boss, legacy_keys[2])
            ),
            (true, true, true),
            "Fiendish, ordinary, and private loot must all use the qualified Item stack class",
        );
        Ok(())
    }

    #[test]
    fn slice_three_manifest_activates_carried_rewards() {
        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller.active().unwrap().native_gameplay().unwrap();
        let row = native
            .reward_table()
            .row("oteryn:creature.spirit_overlord")
            .unwrap();
        assert!(row.loot_table.entries.iter().any(|entry| {
            entry.item.production_key == "oteryn:item.tibia.i51276"
                && entry.probability_ppm == Some(70_000)
                && entry.details.stackable
                && (entry.min_count, entry.max_count) == (1, 1)
        }));
        let source: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/cloot3-item-profiles.json"
        ))
        .unwrap();
        for entry in source["records"].as_array().unwrap() {
            let key = entry["production_definition"]["production_key"]
                .as_str()
                .unwrap();
            let item = native.item_policy(key, "definition-r1").unwrap().record();
            assert!(item.admission.materializable, "{key}");
            assert!(
                item.admission
                    .legal_destinations
                    .contains(&NativeItemDestination::CharacterInventory),
                "{key}"
            );
        }
    }
    #[test]
    fn crystal_spawn_delta_creatures_and_gorga_corpse_load_from_native_manifest()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::super::{ReferenceItemField as F, ReferenceMilliseconds};
        let world = test_source(1)?.world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("missing active native gameplay")?;
        for (slug, hp, speed, outfit, object) in [
            ("common_beetle", 3700, 120, 1770, None),
            ("gorga", 15000, 140, 330, None),
            ("grove_guardian", 20000, 100, 1767, None),
            ("herd_weevil", 3700, 120, 1770, None),
            ("rootthing_cocoon", 5000, 0, 0, Some(45600)),
        ] {
            let key = format!("oteryn:creature.{slug}");
            let policy = native
                .policies()
                .policies()
                .iter()
                .find(|policy| policy.definition_key == key)
                .ok_or_else(|| format!("missing Crystal Creature policy {key}"))?;
            assert_eq!(policy.maximum_health, hp, "{key}");
            assert_eq!(policy.base_speed, speed, "{key}");
            assert_eq!(policy.outfit_look_type, outfit, "{key}");
            assert_eq!(policy.object_look_type, object, "{key}");
        }
        let reward = native
            .reward_table()
            .row("oteryn:creature.gorga")
            .map_err(|reason| format!("Gorga reward row: {reason:?}"))?;
        assert_eq!(reward.loot_table.entries.len(), 12);
        let corpse = native
            .reward_table()
            .reward_boss_corpse("oteryn:creature.gorga")
            .ok_or("missing Gorga reward corpse")?;
        assert_eq!(
            corpse
                .corpse_item
                .as_ref()
                .map(|item| item.production_key.as_str()),
            Some("oteryn:item.tibia.i9607"),
        );
        for (id, duration) in [
            (9607, 10_000),
            (9608, 300_000),
            (9609, 300_000),
            (9610, 60_000),
        ] {
            let policy = native
                .item_policy_for_source_id(id)
                .ok_or("missing Gorga decay stage")?;
            let F::Known(temporal) = &policy.record().semantics.temporal else {
                return Err(format!("missing Gorga decay policy for {id}").into());
            };
            assert_eq!(temporal.duration, F::Known(ReferenceMilliseconds(duration)));
            if id == 9610 {
                assert_eq!(temporal.decay_target, F::NotApplicable);
            } else {
                let F::Known(target) = &temporal.decay_target else {
                    return Err(format!("missing Gorga decay target for {id}").into());
                };
                assert_eq!(target.key, format!("oteryn:item.tibia.i{}", id + 1));
            }
        }
        Ok(())
    }

    #[test]
    fn outfit_tokens_are_in_admitted_native_boss_loot() -> Result<(), Box<dyn std::error::Error>> {
        let (controller, _) = activated_with_loot_tables(test_source(1)?.world_id, None);
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        for (creature, items) in [
            ("magma_bubble", &[39544, 39545][..]),
            ("count_vlarkorth", &[31738][..]),
            ("duke_krule", &[31738][..]),
            ("earl_osam", &[31738][..]),
            ("lord_azaram", &[31738][..]),
            ("sir_baeloc", &[31738][..]),
            ("king_zelos", &[31737][..]),
        ] {
            let row = native
                .reward_table()
                .row(&format!("oteryn:creature.{creature}"))
                .map_err(|reason| format!("{creature}: {reason:?}"))?;
            for item in items {
                let key = format!("oteryn:item.tibia.i{item}");
                assert!(
                    row.loot_table
                        .entries
                        .iter()
                        .any(|entry| entry.item.production_key == key),
                    "{creature}: {key}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn reward_boss_empty_corpse_does_not_admit_missing_private_loot() {
        let world = test_source(1).unwrap().world_id;
        let (controller, _) = activated_with_loot_tables(world, None);
        let native = controller.active().unwrap().native_gameplay().unwrap();
        let production_rewards = native.reward_table();
        use crate::content::creature_reward::NoSettlementReason;
        let (creature, item, private_refusal) = (
            "oteryn:creature.bakragore",
            "oteryn:item.tibia.i44012",
            NoSettlementReason::LootItemInadmissible,
        );
        // The actual source now admits Bakragore's complete private table.
        // Withhold one exact retained yield only in this independently pinned fixture.
        let production_private = production_rewards.row(creature).unwrap();
        let production_corpse = production_rewards.reward_boss_corpse(creature).unwrap();
        let missing_key = "oteryn:item.tibia.i43946";
        // The complete private table includes the figurine restored by train 8.
        assert_eq!(production_private.loot_table.entries.len(), 27);
        assert!(production_private.loot_table.entries.iter().any(|entry| {
            entry.item
                == oteryn_gameplay_domain::domain::loot_data::LootDefinitionRef::new(
                    "Item",
                    missing_key,
                    "definition-r1",
                )
        }));
        let supplied = NativeGameplayInput::from_manifest(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json"),
        )
        .unwrap();
        let original: serde_json::Value =
            serde_json::from_slice(&supplied.loot_tables.as_ref().unwrap().bytes).unwrap();
        let mut missing = original.clone();
        let facts = missing["items"].as_array_mut().unwrap();
        assert_eq!(
            facts
                .iter()
                .filter(|fact| fact["item"]["key"] == missing_key)
                .count(),
            1
        );
        let index = facts
            .iter()
            .position(|fact| fact["item"]["key"] == missing_key)
            .unwrap();
        assert_eq!(
            facts[index]["item"],
            serde_json::json!({
                "family": "Item",
                "key": missing_key,
                "revision": "definition-r1"
            })
        );
        assert_eq!(
            facts[index]["materializable"],
            serde_json::Value::Bool(true)
        );
        facts[index]["materializable"] = serde_json::Value::Bool(false);
        let missing_bytes = serde_json::to_vec(&missing).unwrap();
        let mut restored = missing.clone();
        restored["items"][index]["materializable"] = serde_json::Value::Bool(true);
        assert_eq!(
            restored, original,
            "all private recipes, tables, identities and unrelated facts stay exact"
        );
        let (refused_controller, _) =
            activated_with_custom_loot_tables(world, None, Some(&missing_bytes));
        let refused_native = refused_controller
            .active()
            .unwrap()
            .native_gameplay()
            .unwrap();
        let rewards = refused_native.reward_table();
        assert_eq!(rewards.row(creature).err(), Some(private_refusal));
        let corpse = rewards.reward_boss_corpse(creature).unwrap();
        assert_eq!(corpse, production_corpse);
        assert_eq!(
            corpse
                .corpse_item
                .as_ref()
                .expect("source Bakragore corpse")
                .production_key,
            item
        );
        assert!(corpse.loot_table.entries.is_empty());
        assert!(rewards.reward_boss_corpse("oteryn:creature.rat").is_none());
        assert!(rewards.reward_boss_corpse("fixture:unknown").is_none());
        assert!(rewards.row("oteryn:creature.the_primal_menace").is_ok());
        // Main separates a reward boss's physical body from its private loot
        // budget. The branch's exact native-goal loot closure now qualifies Spite.
        let spite = rewards.row("oteryn:creature.goshnar_s_spite").unwrap();
        assert_eq!(
            spite
                .corpse_item
                .as_ref()
                .expect("source Spite corpse")
                .production_key,
            "oteryn:item.tibia.i33867"
        );
        assert!(!spite.loot_table.entries.is_empty());
        let loot: crate::content::creature_reward::LootTablesSection =
            serde_json::from_slice(&supplied.loot_tables.as_ref().unwrap().bytes).unwrap();
        let body = loot
            .items
            .iter()
            .find(|facts| facts.item.key == "oteryn:item.tibia.i33867")
            .unwrap();
        assert!(body.materializable);
        assert_eq!(body.container_capacity, Some(48));
        let empty = rewards
            .reward_boss_corpse("oteryn:creature.goshnar_s_spite")
            .unwrap();
        assert_eq!(empty.corpse_item, spite.corpse_item);
        assert!(empty.loot_table.entries.is_empty());
    }
    #[test]
    fn a_creature_wears_the_authored_colours_and_addons() {
        let supplied = NativeGameplayInput::from_manifest(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json"),
        )
        .unwrap();
        let creatures: CreatureProfilesDocument =
            serde_json::from_slice(&supplied.creature_profiles.bytes).unwrap();
        let mut presentations: PresentationProfilesDocument =
            serde_json::from_slice(&supplied.presentation_profiles.bytes).unwrap();
        let outfits = creature_outfits(&creatures, &presentations).unwrap();
        // Crystal hunter.lua: lookHead 95, lookBody 116, lookLegs 120, lookFeet 115, no addons.
        assert_eq!(
            outfits["oteryn:creature.hunter"],
            CreatureOutfit {
                colours: [95, 116, 120, 115],
                addons: 0
            }
        );
        assert!(outfits.values().any(|outfit| outfit.addons == 3));
        // A look with one colour set of its own has no entry.
        assert!(!outfits.contains_key("oteryn:creature.rat"));
        for profile in &mut presentations.records {
            if let ProjectV2AuthoringProfileData::Presentation(value) = &mut profile.data {
                for binding in &mut value.palette_bindings {
                    binding.asset_binding = "canary.appearance:palette/red".into();
                }
            }
        }
        assert!(creature_outfits(&creatures, &presentations).is_err());
    }
    #[test]
    fn object_look_uses_the_pinned_item_without_a_gameplay_policy() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let keys = br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i24227","definition-r1"]]}"#;
        let compiled = compile_native_gameplay(baseline.compiled(), &v7_input(Some(keys))).unwrap();
        let state = decode(&compiled.server_artifact).unwrap().state;

        // Animated Sword's Crystal presentation uses lookTypeEx 24227. The
        // exact Item is pinned even when it has no spell-use policy.
        assert!(state.item_policy_for_source_id(24227).is_none());
        assert_eq!(
            state.object_look_item_ref(24227).map(|item| item.get()),
            Some(1)
        );
        assert_eq!(state.object_look_item_ref(0), None);
        assert_eq!(state.object_look_item_ref(24228), None);
    }

    #[test]
    fn item_key_set_section_is_pinned_digest_bound_and_absent_or_empty_offers_no_index() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let keys: &[u8] =
            include_bytes!("../../../../../tools/content-schema/native-gameplay/item-keys.json");
        let v6 = compile_native_gameplay(baseline.compiled(), &v7_input(None)).unwrap();
        assert!(v6.server_artifact.starts_with(MAGIC_V6));
        assert!(
            decode(&v6.server_artifact)
                .unwrap()
                .state
                .item_index()
                .is_none()
        );
        let compiled = compile_native_gameplay(baseline.compiled(), &v7_input(Some(keys))).unwrap();
        // V7 is the unchanged V6 layout plus exactly one framed eleventh section.
        let mut framed = (keys.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(&sha256(keys));
        framed.extend_from_slice(keys);
        let mut expected = MAGIC_V7.to_vec();
        expected.extend_from_slice(&v6.server_artifact[MAGIC.len()..]);
        expected.extend_from_slice(&framed);
        assert_eq!(compiled.server_artifact, expected);
        let state = decode(&compiled.server_artifact).unwrap().state;
        assert_eq!(
            **state.item_index().unwrap(),
            super::super::item_ref::ItemDefinitionIndex::decode(keys).unwrap()
        );
        assert!(state.progression().is_some());
        // Older decoders' layouts stay closed: the section after a V5 or V6 artifact is
        // trailing bytes, and a V7 artifact without it is truncated.
        let v5 = compile_native_gameplay(baseline.compiled(), &v6_input()).unwrap();
        for older in [&v5.server_artifact, &v6.server_artifact] {
            let mut trailing = older.clone();
            trailing.extend_from_slice(&framed);
            assert!(decode(&trailing).is_err());
        }
        let mut truncated = MAGIC_V7.to_vec();
        truncated.extend_from_slice(&v6.server_artifact[MAGIC.len()..]);
        assert!(decode(&truncated).is_err());
        // A tampered section fails the section digest; a pin of other bytes fails qualification.
        let mut tampered = compiled.server_artifact.clone();
        let last = tampered.len() - 2;
        tampered[last] ^= 1;
        assert!(decode(&tampered).is_err());
        let mut mispinned = v7_input(Some(keys));
        let mut pin = pinned(keys);
        pin.sha256 = hex(sha256(b"other bytes"));
        mispinned.item_keys = Some(pin);
        assert!(compile_native_gameplay(baseline.compiled(), &mispinned).is_err());
        // An empty key set decodes to an empty index (capability 4 stays unoffered).
        let empty = compile_native_gameplay(
            baseline.compiled(),
            &v7_input(Some(
                br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[]}"#,
            )),
        )
        .unwrap();
        assert!(
            decode(&empty.server_artifact)
                .unwrap()
                .state
                .item_index()
                .unwrap()
                .is_empty()
        );
        // The key set requires progression, and an invalid set is refused.
        for mut without_progression in [input(), v6_input()] {
            without_progression.item_keys = Some(pinned(keys));
            assert!(compile_native_gameplay(baseline.compiled(), &without_progression).is_err());
        }
        assert!(
            compile_native_gameplay(
                baseline.compiled(),
                &v7_input(Some(
                    br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.b","definition-r1"],["oteryn:item.a","definition-r1"]]}"#,
                )),
            )
            .is_err()
        );
    }
    /// A loot section binding the sample rat to a gold-only table and the familiar to no loot.
    const SAMPLE_LOOT_TABLES: &[u8] = br#"{"schema":"OTERYN_NATIVE_LOOT_TABLES/v1","creature_loot":[{"creature":{"family":"Creature","key":"canary:creature/knight_familiar","revision":"canary-47dfd51f"},"loot":null},{"creature":{"family":"Creature","key":"canary:creature/rat","revision":"canary-47dfd51f"},"loot":{"family":"Loot","key":"oteryn:loot/rat","revision":"r1"}}],"tables":[{"identity":{"family":"Loot","key":"oteryn:loot/rat","revision":"r1"},"algorithm":"IndependentBernoulliPpm","entries":[{"item":{"family":"Item","key":"oteryn:item/i3031","revision":"r1"},"min_count":1,"max_count":3,"probability_ppm":500000}]}],"items":[{"item":{"family":"Item","key":"canary:item/5964","revision":"canary-47dfd51f"},"materializable":true,"container_capacity":16},{"item":{"family":"Item","key":"oteryn:item/i3031","revision":"r1"},"materializable":true,"container_capacity":null}]}"#;
    /// RAW SYNTHETIC facts only, with real pinned source bytes. This is never production
    /// population, accepted Wiki/sex/starter evidence or permission to activate a catalogue.
    mod grant_mappings_tests;

    use super::test_support::cosmetics_fixture::cosmetics_test_packet;
    fn cosmetics_test_input() -> NativeGameplayInput {
        let mut supplied = v7_input(Some(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/item-keys.json"
        )));
        supplied.loot_tables = Some(pinned(SAMPLE_LOOT_TABLES));
        supplied.cosmetics = pinned(&serde_json::to_vec(&cosmetics_test_packet()).unwrap());
        supplied
    }
    #[test]
    fn cosmetics_legacy_unavailable_preserves_bytes_and_refuses_bad_pin() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let mut expected = MAGIC.to_vec();
        for section in [
            &baseline.compiled().server_artifact[..],
            &supplied.catalog.bytes,
            &supplied.source_selection.bytes,
            &supplied.creature_profiles.bytes,
            &supplied.presentation_profiles.bytes,
        ] {
            expected.extend_from_slice(&(section.len() as u32).to_be_bytes());
            expected.extend_from_slice(&sha256(section));
            expected.extend_from_slice(section);
        }
        assert_eq!(artifact.server_artifact, expected);
        assert!(decode(&expected).unwrap().state.cosmetics().is_none());
        supplied.cosmetics.bytes.push(b' ');
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
        supplied.cosmetics = pinned(
            br#"{"schema":"OTERYN_NATIVE_COSMETICS/v1","availability":"unavailable","fallback":0}"#,
        );
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
    }
    #[test]
    fn cosmetics_v9_decodes_exact_view_and_legacy_framing_cannot_hide_section() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let supplied = cosmetics_test_input();
        let mut old = supplied.clone();
        old.cosmetics = NativeGameplayInput::unavailable_cosmetics();
        let v8 = compile_native_gameplay(baseline.compiled(), &old).unwrap();
        let compiled = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let mut framed = (supplied.cosmetics.bytes.len() as u32)
            .to_be_bytes()
            .to_vec();
        framed.extend_from_slice(&sha256(&supplied.cosmetics.bytes));
        framed.extend_from_slice(&supplied.cosmetics.bytes);
        let mut expected = MAGIC_V9.to_vec();
        expected.extend_from_slice(&v8.server_artifact[MAGIC.len()..]);
        expected.extend_from_slice(&framed);
        assert_eq!(compiled.server_artifact, expected);
        let decoded = decode(&expected).unwrap();
        assert_eq!(decoded.state.source_digest(), compiled.server_digest());
        let cosmetics = decoded.state.cosmetics().unwrap();
        assert_eq!(cosmetics.source_digest(), compiled.server_digest());
        assert_eq!(
            cosmetics.outfit_keys().collect::<Vec<_>>(),
            vec!["oteryn:outfit.proposed"]
        );
        assert_eq!(
            cosmetics.mount_keys().collect::<Vec<_>>(),
            vec!["oteryn:mount.proposed"]
        );
        assert_eq!(cosmetics.content_revision(), "proposal-content-r1");
        assert_eq!(
            cosmetics.look_type(
                "oteryn:outfit.proposed",
                crate::domain::appearance::Sex::Female
            ),
            Some(136)
        );
        assert_eq!(
            cosmetics.look_type(
                "oteryn:outfit.proposed",
                crate::domain::appearance::Sex::Male
            ),
            Some(128)
        );
        assert_eq!(cosmetics.palette().len(), 133);
        assert_eq!(
            cosmetics
                .fallback(crate::domain::appearance::Sex::Female)
                .mount_key,
            None
        );
        let mut trailing = v8.server_artifact.clone();
        trailing.extend_from_slice(&framed);
        assert!(decode(&trailing).is_err());
        let mut truncated = MAGIC_V9.to_vec();
        truncated.extend_from_slice(&v8.server_artifact[MAGIC.len()..]);
        assert!(decode(&truncated).is_err());
        let unavailable = NativeGameplayInput::unavailable_cosmetics();
        truncated.extend_from_slice(&(unavailable.bytes.len() as u32).to_be_bytes());
        truncated.extend_from_slice(&sha256(&unavailable.bytes));
        truncated.extend_from_slice(&unavailable.bytes);
        assert!(decode(&truncated).is_err());
        expected.pop();
        assert!(decode(&expected).is_err());
        let mut incomplete = supplied;
        incomplete.loot_tables = None;
        assert!(compile_native_gameplay(baseline.compiled(), &incomplete).is_err());
    }
    #[test]
    fn cosmetics_unknown_missing_and_mismatched_promotions_fail_closed() {
        let original = cosmetics_test_packet();
        for (field, value) in [
            ("state", "UNKNOWN"),
            ("source_kind", "OtsHypothesisOnly"),
            ("source_kind", "SOURCE_OBSERVATIONS_ONLY"),
        ] {
            let mut changed = original.clone();
            changed["authoring"]["promotions"][0][field] = value.into();
            assert!(native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()).is_err());
        }
        let mut changed = original.clone();
        changed["authoring"]["promotions"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert!(native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()).is_err());
        let mut changed = original.clone();
        changed["authoring"]["document"]["outfits"][0]["starter_female"] = false.into();
        assert!(native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()).is_err());
        let mut changed = original.clone();
        let manifest = changed["source_manifest"].as_str().unwrap().to_owned() + " ";
        changed["source_manifest"] = manifest.into();
        assert!(native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()).is_err());
        let mut changed = original.clone();
        changed["authoring"]["profile"]["mount_speed_bonus"] = 11.into();
        assert!(native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()).is_err());
        let duplicate = serde_json::to_string(&original).unwrap().replace(
            "\"starter_female\":true",
            "\"starter_female\":true,\"starter_female\":true",
        );
        assert!(native_cosmetics::decode(duplicate.as_bytes()).is_err());
    }
    #[test]
    fn cosmetics_definition_source_citations_require_their_own_promotion() {
        let original = cosmetics_test_packet();
        assert!(native_cosmetics::decode(&serde_json::to_vec(&original).unwrap()).is_ok());
        for path in ["/outfits/0/source", "/mounts/0/source"] {
            let mut changed = original.clone();
            changed["authoring"]["promotions"]
                .as_array_mut()
                .unwrap()
                .retain(|promotion| promotion["path"] != path);
            assert!(
                native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()).is_err(),
                "{path}"
            );
        }
    }
    #[test]
    fn v6_manifest_with_cosmetics_requires_the_loot_tables_closure() {
        let committed = Path::new(if env!("CARGO_PKG_NAME") == "oteryn-game-server" {
            env!("CARGO_MANIFEST_DIR")
        } else {
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../../apps/game-server")
        })
        .join("../../content/spells.manifest.json");
        let directory = committed.parent().unwrap();
        let mut manifest: Value =
            serde_json::from_slice(&std::fs::read(&committed).unwrap()).unwrap();
        for pin in manifest.as_object_mut().unwrap().values_mut() {
            if let Some(path) = pin.get("path").and_then(Value::as_str).map(str::to_owned) {
                pin["path"] = directory.join(path).to_str().unwrap().into();
            }
        }
        let scratch =
            std::env::temp_dir().join(format!("oteryn-v6-cosmetics-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let packet = serde_json::to_vec(&cosmetics_test_packet()).unwrap();
        std::fs::write(scratch.join("cosmetics.json"), &packet).unwrap();
        manifest["schema"] = "OTERYN_NATIVE_GAMEPLAY_MANIFEST/v6".into();
        manifest["cosmetics"] = serde_json::json!({
            "path": scratch.join("cosmetics.json").to_str().unwrap(),
            "sha256": hex(sha256(&packet)),
        });
        let write = |name: &str, value: &Value| {
            let path = scratch.join(name);
            std::fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
            path
        };
        let complete = NativeGameplayInput::from_manifest(&write("complete.json", &manifest));
        manifest.as_object_mut().unwrap().remove("loot_tables");
        let without = NativeGameplayInput::from_manifest(&write("without.json", &manifest));
        std::fs::remove_dir_all(&scratch).unwrap();
        assert!(complete.is_ok());
        assert!(without.is_err());
    }
    #[test]
    fn cosmetics_canonical_bounds_ascii_and_zero_citations_match_materializer() {
        let original = cosmetics_test_packet();
        let mut changed = original.clone();
        changed["authoring"]["document"]["outfits"][0]["key"] =
            ("oteryn:".to_owned() + &"a".repeat(154)).into();
        assert!(matches!(
            native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()),
            Err(ContentError::InvalidArtifact(
                "cosmetics canonical record bounds/keys"
            ))
        ));
        let mut changed = original.clone();
        changed["authoring"]["document"]["outfits"][0]["source"]["reference"] =
            "non-ASCII-é".into();
        assert!(matches!(
            native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()),
            Err(ContentError::InvalidArtifact(
                "cosmetics canonical text/key profile"
            ))
        ));
        let mut changed = original.clone();
        changed["authoring"]["document"]["outfits"][0]["source"]["sha256"] = "0".repeat(64).into();
        for promotion in changed["authoring"]["promotions"].as_array_mut().unwrap() {
            if promotion["path"] == "/outfits/0/source" {
                promotion["value"]["sha256"] = "0".repeat(64).into();
            }
        }
        assert!(matches!(
            native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()),
            Err(ContentError::InvalidArtifact(
                "cosmetics source-bound content"
            ))
        ));
        for family in ["outfits", "mounts"] {
            let mut changed = original.clone();
            let row = changed["authoring"]["document"][family][0].clone();
            changed["authoring"]["document"][family] = vec![row; 4097].into();
            assert!(matches!(
                native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()),
                Err(ContentError::InvalidArtifact(
                    "cosmetics canonical record bounds/keys"
                ))
            ));
        }
        let mut changed = original;
        changed["authoring"]["promotions"][0]["decision"] = "UNKNOWN".into();
        assert!(native_cosmetics::decode(&serde_json::to_vec(&changed).unwrap()).is_err());
    }
    #[test]
    fn cosmetics_activation_uses_independent_outer_issuance_and_keeps_previous_generation() {
        let world = test_source(1).unwrap().world_id;
        let supplied = cosmetics_test_input();
        let room = super::super::qualify_selected_native_gameplay_room(world, &supplied).unwrap();
        let issuance = NativeEntryActivationIssuance {
            world_id: world,
            activation_sequence: 1,
            server_artifact_digest: room.compiled().server_digest(),
            client_artifact_digest: room.compiled().client_digest(),
            frame_binding_digest: room.frame_binding().digest(),
        };
        let mut controller = ContentActivationController::new();
        activate_native_entry_room_with_gameplay(
            &mut controller,
            &NodeBootQuiescence::before_channel_runtime(),
            world,
            &issuance,
            &supplied,
        )
        .unwrap();
        let old_digest = controller
            .active()
            .unwrap()
            .native_gameplay()
            .unwrap()
            .source_digest();
        assert!(
            controller
                .active()
                .unwrap()
                .native_gameplay()
                .unwrap()
                .cosmetics()
                .is_some()
        );
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "proposal-content-r2".into();
        let mut changed = supplied;
        changed.cosmetics = pinned(&serde_json::to_vec(&packet).unwrap());
        assert!(matches!(
            activate_native_entry_room_with_gameplay(
                &mut controller,
                &NodeBootQuiescence::before_channel_runtime(),
                world,
                &issuance,
                &changed
            ),
            Err(crate::content::NativeEntryActivationError::DigestMismatch)
        ));
        let native = controller.active().unwrap().native_gameplay().unwrap();
        assert_eq!(native.source_digest(), old_digest);
        assert_eq!(
            native.cosmetics().unwrap().content_revision(),
            "proposal-content-r1"
        );
    }
    #[test]
    fn reaudit_market_population_admission_is_bound_to_the_active_artifact() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let keys =
            include_bytes!("../../../../../tools/content-schema/native-gameplay/item-keys.json");
        let supplied = v7_input(Some(keys));
        let compiled = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        let state = decode(&compiled.server_artifact).unwrap().state;
        assert!(
            state
                .item_policy("oteryn:item.tibia.i10219", "definition-r1")
                .is_none()
        );
        assert!(state.marketable_definition("oteryn:item.tibia.i10219", "definition-r1"));
        assert!(!state.marketable_definition("oteryn:item.tibia.i10219", "definition-r2"));
        assert!(!state.marketable_definition("oteryn:item.tibia.i3031", "definition-r1"));
        fn replace_admission(bytes: &[u8], pin: Option<&str>) -> Vec<u8> {
            let mut output = bytes[..8].to_vec();
            let mut cursor = 8;
            let mut section = 0;
            while cursor < bytes.len() {
                let length =
                    u32::from_be_bytes(bytes[cursor..cursor + 4].try_into().unwrap()) as usize;
                cursor += 36;
                let mut payload = bytes[cursor..cursor + length].to_vec();
                if section == 8 {
                    let mut value: Value = serde_json::from_slice(&payload).unwrap();
                    if let Some(pin) = pin {
                        value["market_admission_sha256"] = pin.into();
                    } else {
                        value
                            .as_object_mut()
                            .unwrap()
                            .remove("market_admission_sha256");
                    }
                    payload = serde_json::to_vec(&value).unwrap();
                }
                output.extend_from_slice(&(payload.len() as u32).to_be_bytes());
                output.extend_from_slice(&sha256(&payload));
                output.extend_from_slice(&payload);
                cursor += length;
                section += 1;
            }
            output
        }
        let historical = replace_admission(&compiled.server_artifact, None);
        let historical_state = decode(&historical).unwrap().state;
        assert!(
            !historical_state.marketable_definition("oteryn:item.tibia.i10219", "definition-r1")
        );
        assert!(
            StagedGeneration::stage(
                &historical,
                &compiled.client_artifact,
                compiled.expectation()
            )
            .is_err()
        );
        let wrong_pin = replace_admission(&compiled.server_artifact, Some(&"0".repeat(64)));
        assert!(decode(&wrong_pin).is_err());
    }

    #[test]
    fn summer_corpse_capacity_reward_admission_accepts_forty_eight_and_refuses_forty_nine() {
        use super::super::creature_reward::NoSettlementReason;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let keys: &[u8] =
            include_bytes!("../../../../../tools/content-schema/native-gameplay/item-keys.json");
        // CORPSE48 (owner 2026-11-17): the admitted corpse bound is 48.
        for (capacity, materializable) in [(48, true), (49, true), (48, false)] {
            let mut section: serde_json::Value =
                serde_json::from_slice(SAMPLE_LOOT_TABLES).unwrap();
            section["items"][0]["container_capacity"] = capacity.into();
            section["items"][0]["materializable"] = materializable.into();
            let bytes = serde_json::to_vec(&section).unwrap();
            let mut supplied = v7_input(Some(keys));
            supplied.loot_tables = Some(pinned(&bytes));
            let compiled = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
            let state = decode(&compiled.server_artifact).unwrap().state;
            let reward = state.reward_table().row("canary:creature/rat");
            if capacity == 48 && materializable {
                assert_eq!(
                    reward.unwrap().xp_amount,
                    oteryn_simulation_determinism::ExactI64::new(5)
                );
            } else {
                assert_eq!(
                    reward.unwrap_err(),
                    NoSettlementReason::CorpseItemInadmissible
                );
            }
        }
    }

    #[test]
    fn loot_section_selects_v8_and_builds_the_reward_table() {
        use super::super::creature_reward::NoSettlementReason;
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let keys: &[u8] =
            include_bytes!("../../../../../tools/content-schema/native-gameplay/item-keys.json");
        let v7 = compile_native_gameplay(baseline.compiled(), &v7_input(Some(keys))).unwrap();
        let v7_state = decode(&v7.server_artifact).unwrap().state;
        assert_eq!(
            v7_state
                .reward_table()
                .row("canary:creature/rat")
                .unwrap_err(),
            NoSettlementReason::NoLootBinding
        );
        let mut supplied = v7_input(Some(keys));
        supplied.loot_tables = Some(pinned(SAMPLE_LOOT_TABLES));
        let compiled = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        // V8 is the unchanged V7 layout plus exactly one framed twelfth section.
        let mut framed = (SAMPLE_LOOT_TABLES.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(&sha256(SAMPLE_LOOT_TABLES));
        framed.extend_from_slice(SAMPLE_LOOT_TABLES);
        let mut expected = MAGIC_V8.to_vec();
        expected.extend_from_slice(&v7.server_artifact[MAGIC.len()..]);
        expected.extend_from_slice(&framed);
        assert_eq!(compiled.server_artifact, expected);
        let state = decode(&compiled.server_artifact).unwrap().state;
        assert!(state.item_index().is_some());
        let rat = state.reward_table().row("canary:creature/rat").unwrap();
        assert_eq!(
            rat.xp_amount,
            oteryn_simulation_determinism::ExactI64::new(5)
        );
        assert_eq!(rat.loot_table.entries.len(), 1);
        assert_eq!(
            state
                .reward_table()
                .row("canary:creature/knight_familiar")
                .unwrap_err(),
            NoSettlementReason::CorpseItemMissing
        );
        // The section after a V7 artifact is trailing bytes; a V8 artifact without it is
        // truncated.
        let mut trailing = v7.server_artifact.clone();
        trailing.extend_from_slice(&framed);
        assert!(decode(&trailing).is_err());
        let mut truncated = MAGIC_V8.to_vec();
        truncated.extend_from_slice(&v7.server_artifact[MAGIC.len()..]);
        assert!(decode(&truncated).is_err());
        // The section requires the Item key set, and a section that omits a pinned creature is
        // refused at qualification.
        let mut without_keys = v6_input();
        without_keys.loot_tables = Some(pinned(SAMPLE_LOOT_TABLES));
        assert!(compile_native_gameplay(baseline.compiled(), &without_keys).is_err());
        let unbound = String::from_utf8(SAMPLE_LOOT_TABLES.to_vec()).unwrap().replace(
            r#"{"creature":{"family":"Creature","key":"canary:creature/knight_familiar","revision":"canary-47dfd51f"},"loot":null},"#,
            "",
        );
        let mut refused = v7_input(Some(keys));
        refused.loot_tables = Some(pinned(unbound.as_bytes()));
        assert!(compile_native_gameplay(baseline.compiled(), &refused).is_err());
    }
    #[test]
    fn explicit_v5_familiar_config_is_qualified_and_every_table_binds_outer_digest() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut supplied = input();
        supplied.item_profiles = Some(pinned(
            br#"{"schema":"OTERYN_NATIVE_ITEM_PROFILES/v1","records":[]}"#,
        ));
        supplied.spell_appearances = Some(pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/spell_appearances.json"
        )));
        supplied.build_training = Some(NativeTrainingInput {
            profile: pinned(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/build-training.json"
            )),
            content_revision: "build-content-r1".into(),
            magnitude_policy:
                oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy::Strict,
        });
        supplied.familiar_config = Some(pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/familiar-config.json"
        )));
        supplied.wheel_profile = Some(pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/wheel-profile.json"
        )));
        let artifact = compile_native_gameplay(baseline.compiled(), &supplied).unwrap();
        assert!(artifact.server_artifact.starts_with(MAGIC_V5));
        let mut state = decode(&artifact.server_artifact).unwrap().state;
        assert_eq!(
            state.familiar_config().unwrap().source_digest(),
            artifact.server_digest()
        );
        assert_eq!(state.familiar_config().unwrap().familiar_minutes(), 30);
        assert!(state.bind_qualified_outer_artifact([0; 32]).is_err());
        state.bind_qualified_outer_artifact([9; 32]).unwrap();
        assert_eq!(state.source_digest(), [9; 32]);
        assert_eq!(state.wheel_profile().unwrap().source_digest(), [9; 32]);
        assert_eq!(state.familiar_config().unwrap().source_digest(), [9; 32]);
        assert_eq!(state.spell_appearances().unwrap().source_digest(), [9; 32]);
        let mut changed: Value =
            serde_json::from_slice(&supplied.familiar_config.as_ref().unwrap().bytes).unwrap();
        changed["familiar_minutes"] = 31.into();
        supplied.familiar_config = Some(pinned(&serde_json::to_vec(&changed).unwrap()));
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
        supplied = input();
        supplied.source_world = Some(pinned(b"source-qualified-world"));
        supplied.source_world.as_mut().unwrap().sha256 = "0".repeat(64);
        assert!(compile_native_gameplay(baseline.compiled(), &supplied).is_err());
    }
    #[test]
    fn substituted_source_revision_and_incomplete_creature_data_are_rejected() {
        let world = test_source(1).unwrap().world_id;
        let baseline = qualify_native_entry_room(world).unwrap();
        let mut changed = input();
        let mut selection: Value = serde_json::from_slice(&changed.source_selection.bytes).unwrap();
        selection["selections"][0]["source_proofs"][0]["revision"] =
            Value::String("0000000000000000000000000000000000000000".into());
        changed.source_selection = pinned(&serde_json::to_vec(&selection).unwrap());
        assert!(compile_native_gameplay(baseline.compiled(), &changed).is_err());
        for field in ["health", "speed", "details"] {
            let mut changed = input();
            let mut document: Value =
                serde_json::from_slice(&changed.creature_profiles.bytes).unwrap();
            document["records"][0]["profile"]["data"]["profile"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            changed.creature_profiles = pinned(&serde_json::to_vec(&document).unwrap());
            assert!(
                compile_native_gameplay(baseline.compiled(), &changed).is_err(),
                "missing {field}"
            );
        }
        let mut changed = input();
        let mut presentations: Value =
            serde_json::from_slice(&changed.presentation_profiles.bytes).unwrap();
        presentations["records"][0]["target"]["revision"] =
            Value::String("canary-other-revision".into());
        changed.presentation_profiles = pinned(&serde_json::to_vec(&presentations).unwrap());
        assert!(compile_native_gameplay(baseline.compiled(), &changed).is_err());
    }
    #[test]
    fn provisioning_reads_caller_files_and_rejects_partial_or_stale_pins() {
        let directory = Path::new(if env!("CARGO_PKG_NAME") == "oteryn-game-server" {
            env!("CARGO_MANIFEST_DIR")
        } else {
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../../apps/game-server")
        })
        .join("../../tools/content-schema/native-gameplay");
        let loaded = NativeGameplayInput::from_manifest(&directory.join("manifest.json")).unwrap();
        assert_eq!(loaded.catalog.bytes, input().catalog.bytes);
        let incomplete: Result<ProvisioningManifest, _> = serde_json::from_slice(br#"{"schema":"OTERYN_NATIVE_GAMEPLAY_MANIFEST/v1","catalog":{"path":"catalog.json","sha256":"bad"}}"#);
        assert!(incomplete.is_err());
        let mut wrong_pin = loaded.catalog;
        wrong_pin.sha256 = "0".repeat(64);
        assert!(qualify(&wrong_pin, MAX_CATALOG).is_err());
    }
}

impl oteryn_gameplay_domain::domain::equipment_policy_abi::policy_registration::Registered
    for NativeGameplayState
{
}
impl oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup
    for NativeGameplayState
{
    fn source_digest(&self) -> [u8; 32] {
        self.source_digest
    }
    fn equipment_policy(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy>
    {
        self.project_equipment_policy(key, revision, true)
    }

    fn worn_equipment_policy(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy>
    {
        self.project_equipment_policy(key, revision, false)
    }
}

impl NativeGameplayState {
    fn project_equipment_policy(
        &self,
        key: &str,
        revision: &str,
        require_eligibility: bool,
    ) -> Option<oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy>
    {
        use super::ReferenceItemField;
        let policy = self.item_policy(key, revision)?;
        let semantics = &policy.record().semantics;
        let claims = [1, 2, 3, 4, 5, 6, 7, 8, 10]
            .into_iter()
            .map(|slot| {
                (
                    slot,
                    projected_equipment_claims(semantics, slot, require_eligibility),
                )
            })
            .collect();
        let capacity = match &semantics.container {
            ReferenceItemField::Known(container) => match container.capacity {
                ReferenceItemField::Known(capacity) => Some(capacity),
                _ => None,
            },
            _ => None,
        };
        oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy::from_qualified_content(
            self.source_digest,
            claims,
            capacity,
        )
    }
}

fn projected_equipment_claims(
    semantics: &super::ReferenceItemSemantics,
    slot: u8,
    require_eligibility: bool,
) -> Result<oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentClaims, &'static str> {
    use super::{ReferenceBaseVocation, ReferenceEquipmentSlot, ReferenceItemField};
    use oteryn_gameplay_domain::domain::equipment_policy_abi::{
        EquipmentBaseVocation, EquipmentClaims,
    };
    let rejected = |s| s;
    let ReferenceItemField::Known(equipment) = &semantics.equipment else {
        return Err(rejected("unknown equipment pattern"));
    };
    let ReferenceItemField::Known(patterns) = &equipment.patterns else {
        return Err(rejected("unknown equipment patterns"));
    };
    let expected = match slot {
        1 => ReferenceEquipmentSlot::Head,
        2 => ReferenceEquipmentSlot::Torso,
        3 => ReferenceEquipmentSlot::Legs,
        4 => ReferenceEquipmentSlot::Feet,
        5 => ReferenceEquipmentSlot::Weapon,
        6 => ReferenceEquipmentSlot::Shield,
        7 => ReferenceEquipmentSlot::Amulet,
        8 => ReferenceEquipmentSlot::Ring,
        10 => ReferenceEquipmentSlot::Extra,
        _ => return Err(rejected("equipment slot")),
    };
    let mut matching = patterns
        .iter()
        .filter(|p| p.primary_slot == ReferenceItemField::Known(expected));
    let pattern = matching
        .next()
        .ok_or(rejected("equipment slot incompatible with Content"))?;
    if matching.next().is_some() {
        return Err(rejected("equipment ambiguous source pattern"));
    }
    let ReferenceItemField::Known(additional) = &pattern.additional_reserved_slots else {
        return Err(rejected("unknown equipment reservations"));
    };
    let ReferenceItemField::Known(groups) = &pattern.mutually_exclusive_groups else {
        return Err(rejected("unknown equipment groups"));
    };
    let (level, vocations) = if require_eligibility {
        let ReferenceItemField::Known(level) = pattern.level else {
            return Err(rejected("unknown equipment required level"));
        };
        let ReferenceItemField::Known(vocations) = &pattern.vocations else {
            return Err(rejected("unknown equipment required vocations"));
        };
        (level, vocations.as_slice())
    } else {
        (0, &[][..])
    };
    let mut occupied = vec![slot];
    for value in additional {
        occupied.push(match value {
            ReferenceEquipmentSlot::Head => 1,
            ReferenceEquipmentSlot::Torso => 2,
            ReferenceEquipmentSlot::Legs => 3,
            ReferenceEquipmentSlot::Feet => 4,
            ReferenceEquipmentSlot::Weapon => 5,
            ReferenceEquipmentSlot::Shield => 6,
            ReferenceEquipmentSlot::Amulet => 7,
            ReferenceEquipmentSlot::Ring => 8,
            ReferenceEquipmentSlot::Extra => 10,
            ReferenceEquipmentSlot::Container => {
                return Err(rejected("equipment container reservation"));
            }
        });
    }
    occupied.sort();
    occupied.dedup();
    Ok(EquipmentClaims {
        slots: occupied,
        groups: groups.iter().map(|g| g.as_str().to_owned()).collect(),
        level,
        vocations: vocations
            .iter()
            .map(|v| {
                Ok(match v {
                    ReferenceBaseVocation::Druid => EquipmentBaseVocation::Druid,
                    ReferenceBaseVocation::Knight => EquipmentBaseVocation::Knight,
                    ReferenceBaseVocation::Monk => EquipmentBaseVocation::Monk,
                    ReferenceBaseVocation::Paladin => EquipmentBaseVocation::Paladin,
                    ReferenceBaseVocation::Sorcerer => EquipmentBaseVocation::Sorcerer,
                    ReferenceBaseVocation::None => EquipmentBaseVocation::None,
                })
            })
            .collect::<Result<_, _>>()?,
    })
}

#[cfg(test)]
mod equipment_projection_tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::content::{
        ReferenceBaseVocation, ReferenceEquipmentPattern, ReferenceEquipmentSlot,
        ReferenceItemEquipment, ReferenceItemField, ReferenceItemSemantics,
    };

    #[test]
    fn shipped_crystal_armor_and_necklace_project_slot_requirements() {
        use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentBaseVocation::{
            Knight, Paladin,
        };
        let profiles = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/items/definitions/spell-native-profiles.json");
        let document: ItemProfilesDocument =
            serde_json::from_slice(&std::fs::read(profiles).expect("native item profiles"))
                .expect("native item profile JSON");
        for (key, slot, vocations) in [
            ("oteryn:item.tibia.i10385", 1, &[Knight, Paladin][..]),
            ("oteryn:item.tibia.i10387", 3, &[][..]),
            ("oteryn:item.tibia.i10412", 7, &[][..]),
        ] {
            let record = document
                .records
                .iter()
                .find(|record| record.production_definition.production_key == key)
                .expect("active equipped item");
            let claims = projected_equipment_claims(&record.semantics, slot, true).expect(key);
            assert_eq!(claims.slots, vec![slot], "{key}");
            assert_eq!(claims.level, 0, "{key}");
            assert_eq!(claims.vocations, vocations, "{key}");
        }
    }

    #[test]
    fn crystal_equipment_slice_4_loads_inventory_and_combat_policies()
    -> Result<(), Box<dyn std::error::Error>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| assert_crystal_equipment_slice_4().map_err(|error| error.to_string()))?
            .join()
            .map_err(|_| "Crystal equipment loader thread panicked")?
            .map_err(Into::into)
    }

    fn assert_crystal_equipment_slice_4() -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::item_abilities::{AbilitySkill, ItemAbility, item_ability_profile};
        use crate::content::{
            ReferenceItemField as Field, ReferenceRationalPercent, ReferenceResistanceKind,
            qualify_native_entry_room,
        };
        use oteryn_gameplay_domain::domain::equipment_policy_abi::{
            EquipmentBaseVocation, EquipmentPolicyLookup,
        };

        #[derive(serde::Deserialize)]
        struct Packet {
            records: Vec<ItemProfileRecord>,
            held_ranged: Vec<u32>,
        }

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let world = crate::content::native_gameplay_test_world_id()?;
        let room = qualify_native_entry_room(world)?;
        let artifact = compile_native_gameplay(room.compiled(), &input)?;
        let content = decode(&artifact.server_artifact)?.state;
        let mut packet: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/native-gameplay/crystal-equipment-slice-4.json"
        )))?;
        // Current Global client values supersede the older Crystal ones.
        let global: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/native-gameplay/crystal-equipment-slice-4-global.json"
        )))?;
        for row in global["values"].as_array().ok_or("Global values")? {
            let pointer = row["pointer"].as_str().ok_or("Global pointer")?;
            let field = packet["records"]
                .as_array_mut()
                .ok_or("Crystal records")?
                .iter_mut()
                .find(|record| record["production_binding"]["external_id"] == row["id"])
                .and_then(|record| record.pointer_mut(pointer))
                .ok_or_else(|| format!("missing {} {pointer}", row["id"]))?;
            assert_ne!(*field, row["value"], "{} {pointer}", row["id"]);
            *field = row["value"].clone();
        }
        let packet: Packet = serde_json::from_value(packet)?;
        assert_eq!(packet.records.len(), 177);
        assert_eq!(packet.held_ranged.len(), 4);
        for expected in packet.records {
            let key = &expected.production_definition.production_key;
            let revision = &expected.production_definition.revision_ref;
            if packet
                .held_ranged
                .contains(&expected.production_binding.external_id.parse()?)
            {
                // Not admitted from this slice: storm_arrow_profiles.py admits the area
                // arrows, whose area and element the shot owner settles (train T15).
                let details = content
                    .item_policy(key, revision)
                    .ok_or_else(|| format!("missing storm arrow policy {key}"))?;
                assert!(details.record().authoring.ranged.is_some(), "{key}");
                continue;
            }
            let details = content
                .item_policy(key, revision)
                .ok_or_else(|| format!("missing Crystal item policy {key}"))?;
            let actual = details.record();
            assert_eq!(actual.admission, expected.admission, "{key}");
            assert_eq!(
                actual.semantics.physical, expected.semantics.physical,
                "{key}"
            );
            assert_eq!(actual.semantics.container, Field::NotApplicable, "{key}");
            assert_eq!(actual.semantics.stack, expected.semantics.stack, "{key}");
            assert_eq!(
                actual.semantics.equipment, expected.semantics.equipment,
                "{key}"
            );
            assert_eq!(actual.semantics.weapon, expected.semantics.weapon, "{key}");
            assert_eq!(
                actual.semantics.protection, expected.semantics.protection,
                "{key}"
            );
            assert_eq!(
                actual.semantics.skill_modifiers, expected.semantics.skill_modifiers,
                "{key}"
            );
            assert_eq!(actual.authoring.ranged, expected.authoring.ranged, "{key}");
            assert_eq!(
                actual.attributes.spell_augments, expected.attributes.spell_augments,
                "{key}"
            );
            assert_eq!(
                actual.attributes.speed_bonus, expected.attributes.speed_bonus,
                "{key}"
            );
            assert_eq!(
                actual.attributes.always_on_top_order, expected.attributes.always_on_top_order,
                "{key}"
            );
            item_ability_profile(&actual.semantics).map_err(|error| format!("{key}: {error}"))?;
            let policy = content
                .equipment_policy(key, revision)
                .ok_or("equipment policy")?;
            assert_eq!(
                policy
                    .claims()
                    .iter()
                    .filter(|(_, claim)| claim.is_ok())
                    .count(),
                1,
                "{key}"
            );
        }

        let helmet = content
            .item_policy_for_source_id(40588)
            .ok_or("antler-horn helmet")?;
        let abilities = item_ability_profile(&helmet.record().semantics)?.abilities;
        assert!(abilities.contains(&ItemAbility::SkillBoost {
            skill: AbilitySkill::Axe,
            points: 1
        }));
        assert!(abilities.contains(&ItemAbility::Protection {
            element: ReferenceResistanceKind::Ice,
            percent: ReferenceRationalPercent::new(7, 1)?,
            field_only: false,
        }));
        let boots = content
            .item_policy_for_source_id(52352)
            .ok_or("stag shinguards")?;
        assert!(
            item_ability_profile(&boots.record().semantics)?
                .abilities
                .contains(&ItemAbility::Speed(10))
        );

        for (id, slots, level, vocation, group) in [
            (43877, &[5][..], 600, EquipmentBaseVocation::Paladin, true),
            (
                47368,
                &[5, 6][..],
                330,
                EquipmentBaseVocation::Knight,
                false,
            ),
            (52357, &[6][..], 350, EquipmentBaseVocation::Knight, true),
            (53222, &[5][..], 1000, EquipmentBaseVocation::Druid, false),
        ] {
            let key = format!("oteryn:item.tibia.i{id}");
            let policy = content
                .equipment_policy(&key, "definition-r1")
                .ok_or("equipment policy")?;
            let (slot, claim) = policy
                .claims()
                .iter()
                .find_map(|(slot, claim)| claim.as_ref().ok().map(|claim| (slot, claim)))
                .ok_or("equipment claim")?;
            assert_eq!(*slot, slots[0], "{key}");
            assert_eq!(claim.slots, slots, "{key}");
            assert_eq!(claim.level, level, "{key}");
            assert_eq!(claim.vocations, [vocation], "{key}");
            assert_eq!(
                claim
                    .groups
                    .iter()
                    .any(|key| key == "oteryn:equipment-group.non_quiver_left_hand"),
                group,
                "{key}"
            );
        }

        let loot: crate::content::creature_reward::LootTablesSection = serde_json::from_slice(
            &input
                .loot_tables
                .as_ref()
                .ok_or("native loot section")?
                .bytes,
        )?;
        for id in [50167, 50193, 50257, 50259, 50260] {
            let key = format!("oteryn:item.tibia.i{id}");
            assert!(
                loot.items
                    .iter()
                    .any(|row| row.item.key == key && row.materializable),
                "{key} must qualify in the existing loot section"
            );
        }

        // xdecay admits the enchanted werewolf helmet as a Crystal decay stage.
        let helmet = content
            .item_policy_for_source_id(50192)
            .ok_or("xdecay helmet")?;
        let Field::Known(temporal) = &helmet.record().semantics.temporal else {
            return Err("missing xdecay helmet deadline".into());
        };
        assert_eq!(
            temporal.consumption_mode,
            Field::Known(crate::content::ReferenceTemporalMode::DurableAbsoluteDeadline),
        );
        assert_eq!(
            temporal.duration,
            Field::Known(crate::content::ReferenceMilliseconds(3_600_000))
        );
        assert!(matches!(&temporal.decay_target, Field::Known(target)
            if target.key == "oteryn:item.tibia.i22114" && target.revision == "definition-r1"));
        Ok(())
    }

    #[test]
    fn shipped_crystal_two_handed_weapons_project_claims_with_shield_reserved() {
        use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentBaseVocation::{
            Knight, Paladin,
        };
        let profiles = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/items/definitions/spell-native-profiles.json");
        let document: ItemProfilesDocument =
            serde_json::from_slice(&std::fs::read(profiles).expect("native item profiles"))
                .expect("native item profile JSON");
        for (id, level, vocation) in [
            (3342, 65, Knight),
            (7402, 45, Knight),
            (34083, 400, Knight),
            (34085, 400, Knight),
            (34087, 400, Knight),
            (34088, 400, Paladin),
            (34089, 400, Paladin),
            (43870, 600, Knight),
            (43871, 600, Knight),
            (43872, 600, Knight),
            (43873, 600, Knight),
            (43874, 600, Knight),
            (43875, 600, Knight),
            (43877, 600, Paladin),
            (43878, 600, Paladin),
            (43879, 600, Paladin),
            (43880, 600, Paladin),
        ] {
            let key = format!("oteryn:item.tibia.i{id}");
            let record = document
                .records
                .iter()
                .find(|record| record.production_definition.production_key == key)
                .expect("active equipped item");
            let claims = projected_equipment_claims(&record.semantics, 5, true).expect(&key);
            if vocation == Paladin {
                // Two-handed bows leave the left hand to a quiver only (Crystal
                // player.cpp quiver check), so they claim the non-quiver group.
                assert_eq!(claims.slots, vec![5], "{key}");
                assert_eq!(
                    claims.groups,
                    vec!["oteryn:equipment-group.non_quiver_left_hand".to_owned()],
                    "{key}"
                );
            } else {
                assert_eq!(claims.slots, vec![5, 6], "{key}");
                assert!(claims.groups.is_empty(), "{key}");
            }
            assert_eq!(claims.level, level, "{key}");
            assert_eq!(claims.vocations, vec![vocation], "{key}");
        }
    }

    #[test]
    fn producer_preserves_source_reservations_requirements_and_unknown_ambiguity() {
        use ReferenceItemField::{Known, Unknown};
        let mut semantics: ReferenceItemSemantics =
            serde_json::from_str("{}").expect("unknown semantics");
        assert!(projected_equipment_claims(&semantics, 5, true).is_err());
        let pattern = ReferenceEquipmentPattern {
            pattern_id: 1,
            primary_slot: Known(ReferenceEquipmentSlot::Weapon),
            additional_reserved_slots: Known(vec![ReferenceEquipmentSlot::Shield]),
            mutually_exclusive_groups: Known(vec![]),
            vocations: Known(vec![ReferenceBaseVocation::Paladin]),
            level: Known(20),
            compatibility_rule: Unknown,
        };
        semantics.equipment = Known(ReferenceItemEquipment {
            patterns: Known(vec![pattern.clone()]),
        });
        let claims = projected_equipment_claims(&semantics, 5, true).expect("qualified weapon");
        assert_eq!(claims.slots, vec![5, 6]);
        assert_eq!(claims.level, 20);
        assert_eq!(
            claims.vocations,
            vec![oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentBaseVocation::Paladin]
        );
        assert!(projected_equipment_claims(&semantics, 6, true).is_err());
        let mut incomplete = pattern.clone();
        incomplete.level = Unknown;
        incomplete.vocations = Unknown;
        semantics.equipment = Known(ReferenceItemEquipment {
            patterns: Known(vec![incomplete]),
        });
        assert!(projected_equipment_claims(&semantics, 5, true).is_err());
        let worn = projected_equipment_claims(&semantics, 5, false).expect("worn reservations");
        assert_eq!(worn.slots, vec![5, 6]);
        assert!(projected_equipment_claims(&semantics, 6, false).is_err());
        semantics.equipment = Known(ReferenceItemEquipment {
            patterns: Known(vec![pattern.clone(), pattern]),
        });
        assert_eq!(
            projected_equipment_claims(&semantics, 5, true).err(),
            Some("equipment ambiguous source pattern")
        );
    }

    #[test]
    fn crystal_ranged_loot_projects_two_handed_equipment_claims()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentBaseVocation;

        let world = oteryn_protocol_oteryn::WorldId::decode(&[
            1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1,
        ])
        .map_err(|error| format!("{error:?}"))?;
        let (controller, _) = super::test_support::activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|a| a.native_gameplay())
            .ok_or("native content")?;
        let ids = [8029, 30393, 35518];
        let capture = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"),
        )?;
        let mut levels = BTreeMap::new();
        for line in capture.lines() {
            let row: serde_json::Value = serde_json::from_str(line)?;
            if let Some(id) = row["id"].as_u64().and_then(|id| u32::try_from(id).ok())
                && ids.contains(&id)
            {
                let level: u16 = row["basic"]["Required Level"]
                    .as_str()
                    .ok_or("Global equip level")?
                    .parse()?;
                levels.insert(id, level);
            }
        }
        for id in ids {
            let level = *levels.get(&id).ok_or("Global ranged loot level")?;
            let record = native
                .item_policy_for_source_id(id)
                .ok_or("ranged loot profile")?
                .record();
            let claims = projected_equipment_claims(&record.semantics, 5, true)?;
            assert_eq!((claims.slots, claims.level), (vec![5], level), "Item {id}");
            assert_eq!(
                claims.groups,
                ["oteryn:equipment-group.non_quiver_left_hand"],
                "Item {id}"
            );
            assert_eq!(
                claims.vocations,
                [EquipmentBaseVocation::Paladin],
                "Item {id}"
            );
            assert!(
                projected_equipment_claims(&record.semantics, 6, true).is_err(),
                "Item {id}"
            );
        }
        Ok(())
    }

    /// MP01: hatchet (3276) and axe (3274) carry no Crystal level or vocation, so the shipped
    /// native profile must project level 0 with any vocation instead of an unknown pattern.
    #[test]
    fn shipped_unrestricted_weapons_project_equipment_claims() {
        let document: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../content/items/definitions/spell-native-profiles.json"),
            )
            .expect("native item profiles"),
        )
        .expect("native item profiles json");
        for key in ["oteryn:item.tibia.i3276", "oteryn:item.tibia.i3274"] {
            let record = document["records"]
                .as_array()
                .expect("records")
                .iter()
                .find(|row| row["production_definition"]["production_key"] == key)
                .expect("profile record");
            let semantics: ReferenceItemSemantics =
                serde_json::from_value(record["semantics"].clone()).expect("semantics");
            let claims = projected_equipment_claims(&semantics, 5, true).expect(key);
            assert_eq!((claims.slots, claims.level), (vec![5], 0), "{key}");
            assert!(claims.vocations.is_empty(), "{key}");
        }
    }

    #[test]
    fn shipped_equippable_items_have_known_eligibility() {
        use ReferenceItemField::{Known, Unknown};
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let input = NativeGameplayInput::from_manifest(&manifest).expect("native gameplay input");
        let profiles = input.item_profiles.expect("composed item profiles");
        let document: ItemProfilesDocument =
            serde_json::from_slice(&profiles.bytes).expect("native item profiles json");
        let mut incomplete = Vec::new();
        for record in document.records {
            let Known(equipment) = record.semantics.equipment else {
                continue;
            };
            let Known(patterns) = equipment.patterns else {
                continue;
            };
            for pattern in patterns {
                if let Known(slot) = pattern.primary_slot
                    && (pattern.level == Unknown || pattern.vocations == Unknown)
                {
                    incomplete.push(format!(
                        "{} pattern {} ({slot:?})",
                        record.production_definition.production_key, pattern.pattern_id,
                    ));
                }
            }
        }
        assert!(
            incomplete.is_empty(),
            "{} equipment patterns have unknown eligibility:\n{}",
            incomplete.len(),
            incomplete.join("\n"),
        );
    }
}

/// Return only a compiler-qualified, immutable source Item effect body.
/// This never accepts caller-supplied authoring bytes or a body digest.
impl NativeGameplayState {
    pub fn source_item_ability(
        &self,
        creature: &ProjectV2DefinitionRef,
        ability: &ProjectV2DefinitionRef,
    ) -> Option<&ProjectV2AuthoringProfile> {
        self.creature_records(&creature.key)
            .find(|r| &r.profile.target == creature)?
            .source_item_abilities
            .iter()
            .find(|p| &p.target == ability)
    }
}
fn validate_attack_definitions(record: &CreatureProfileRecord) -> Result<(), ContentError> {
    use super::ProjectReferenceRecord;
    let Some(definitions) = &record.attack_definitions else {
        return Ok(());
    };
    if definitions.records.is_empty()
        || definitions.records.len() > 128
        || definitions.records.len() != definitions.profiles.len()
        || definitions.profiles.is_empty()
        || definitions.profiles.len() > 128
    {
        return Err(invalid("native monster attack closure size"));
    }
    let mut seen = BTreeSet::new();
    for profile in &definitions.profiles {
        super::project::validate_native_gameplay_profile(profile)
            .map_err(|_| invalid("native monster attack closure profile"))?;
        if !seen.insert(profile.target.clone()) {
            return Err(invalid("native monster duplicate attack profile"));
        }
    }
    let mut references = BTreeSet::new();
    for reference in &definitions.records {
        let (identity, family, name) = match reference {
            ProjectReferenceRecord::Ability { identity, .. } => {
                (identity, ProjectV2Family::Ability, "Ability")
            }
            ProjectReferenceRecord::Creature { identity, .. } => {
                (identity, ProjectV2Family::Creature, "Creature")
            }
            ProjectReferenceRecord::Effect { identity, .. } => {
                (identity, ProjectV2Family::Effect, "Effect")
            }
            ProjectReferenceRecord::Formula { identity, .. } => {
                (identity, ProjectV2Family::Formula, "Formula")
            }
            ProjectReferenceRecord::Generic { identity, .. } => {
                (identity, ProjectV2Family::Behavior, "Behavior")
            }
            _ => return Err(invalid("native monster unsupported attack record")),
        };
        if identity.family != name
            || !references.insert((&identity.family, &identity.key, &identity.revision))
            || !definitions.profiles.iter().any(|profile| {
                profile.target.family == family
                    && profile.target.key == identity.key
                    && profile.target.revision == identity.revision
            })
        {
            return Err(invalid("native monster attack record membership"));
        }
    }
    if !definitions.profiles.contains(&record.profile)
        || record
            .behavior
            .as_ref()
            .is_none_or(|behavior| !definitions.profiles.contains(behavior))
        || definitions
            .records
            .iter()
            .filter(|reference| {
                matches!(reference,
                    ProjectReferenceRecord::Creature { identity, behavior, .. }
                        if identity.family == "Creature"
                            && identity.key == record.profile.target.key
                            && identity.revision == record.profile.target.revision
                            && record.behavior.as_ref().is_some_and(|p|
                                behavior.family == "Behavior" && behavior.key == p.target.key
                                    && behavior.revision == p.target.revision)
                )
            })
            .count()
            != 1
    {
        return Err(invalid(
            "native monster attack Creature and Behavior binding",
        ));
    }
    Ok(())
}

fn validate_source_item_abilities(record: &CreatureProfileRecord) -> Result<(), ContentError> {
    use super::project::{ProjectV2AbilityEffect, ProjectV2InlineEffectOperation};
    let ProjectV2AuthoringProfileData::Creature(creature) = &record.profile.data else {
        return Err(invalid("source Item creature kind"));
    };
    if record.source_item_abilities.is_empty() {
        return Ok(());
    }
    let Some(profile) = &record.behavior else {
        return Err(invalid("source Item Behavior absent"));
    };
    let ProjectV2AuthoringProfileData::Behavior(behavior) = &profile.data else {
        return Err(invalid("source Item Behavior kind"));
    };
    let mut seen = BTreeSet::new();
    for profile in &record.source_item_abilities {
        super::project::validate_native_gameplay_profile(profile)
            .map_err(|_| invalid("source Item Ability invalid"))?;
        exact(&profile.target, ProjectV2Family::Ability)?;
        if !seen.insert(profile.target.clone())
            || !creature.abilities.contains(&profile.target)
            || !behavior
                .attacks
                .iter()
                .chain(&behavior.defenses)
                .any(|s| s.ability == profile.target)
        {
            return Err(invalid("source Item exact Creature schedule membership"));
        }
        let ProjectV2AuthoringProfileData::Ability(ability) = &profile.data else {
            return Err(invalid("source Item Ability kind"));
        };
        let Some(details) = &ability.details else {
            return Err(invalid("source Item details absent"));
        };
        // Unsupported multi-owner or variant semantics remain explicitly refused.
        if !details.variants.is_empty() || details.encounter.is_some() || details.chain.is_some()
            || details.effects.is_empty() || !details.effects.iter().any(|e|matches!(e,
                ProjectV2AbilityEffect::Inline(effect) if matches!(effect.operation,
                    ProjectV2InlineEffectOperation::CreateItem{..}|ProjectV2InlineEffectOperation::RemoveItems{..}))) {
            return Err(invalid("source Item supported body shape"));
        }
    }
    Ok(())
}
#[cfg(test)]
mod source_item_closure_tests {
    use super::*;
    fn actual() -> Result<CreatureProfilesDocument, serde_json::Error> {
        serde_json::from_slice(include_bytes!(
            "../../../../../content/creatures/definitions/spell-native-profiles.json"
        ))
    }
    #[test]
    fn production_native_creature_attack_closures_validate() -> Result<(), String> {
        let document = actual().map_err(|error| error.to_string())?;
        for record in &document.records {
            if let Some(definitions) = &record.attack_definitions {
                for profile in &definitions.profiles {
                    crate::content::project::validate_native_gameplay_profile(profile).map_err(
                        |error| {
                            format!(
                                "{}: {}: {error}",
                                record.profile.target.key, profile.target.key
                            )
                        },
                    )?;
                }
                validate_attack_definitions(record)
                    .map_err(|error| format!("{}: {error}", record.profile.target.key))?;
            }
        }
        Ok(())
    }
    #[test]
    fn summer_attack_closure_requires_exact_creature_and_behavior()
    -> Result<(), Box<dyn std::error::Error>> {
        let doc = actual()?;
        let original = doc
            .records
            .iter()
            .find(|record| record.profile.target.key == "oteryn:creature.radiant_acolyte")
            .ok_or("Acolyte profile")?;
        validate_attack_definitions(original).map_err(|_| "actual attack closure")?;
        let mut changed = original.clone();
        let definitions = changed
            .attack_definitions
            .as_mut()
            .ok_or("attack closure")?;
        definitions.profiles.push(definitions.profiles[0].clone());
        assert!(validate_attack_definitions(&changed).is_err());
        let mut changed = original.clone();
        let definitions = changed
            .attack_definitions
            .as_mut()
            .ok_or("attack closure")?;
        definitions.records[0] = definitions.records[1].clone();
        assert!(validate_attack_definitions(&changed).is_err());
        let mut changed = original.clone();
        changed.profile.target.revision = "definition-r2".into();
        assert!(validate_attack_definitions(&changed).is_err());
        let mut changed = original.clone();
        changed.behavior = None;
        assert!(validate_attack_definitions(&changed).is_err());
        let mut changed = original.clone();
        changed
            .attack_definitions
            .as_mut()
            .ok_or("attack closure")?
            .records
            .clear();
        assert!(validate_attack_definitions(&changed).is_err());
        Ok(())
    }
    #[test]
    fn source_item_closure_actual82_requires_exact_creature_schedule_membership()
    -> Result<(), Box<dyn std::error::Error>> {
        let doc = actual()?;
        let mut create = 0;
        let mut remove = 0;
        for row in &doc.records {
            validate_source_item_abilities(row).map_err(|_| "source Item member qualification")?;
            for profile in &row.source_item_abilities {
                let ProjectV2AuthoringProfileData::Ability(ability) = &profile.data else {
                    return Err("source Ability kind".into());
                };
                for effect in &ability.details.as_ref().ok_or("actual body")?.effects {
                    if let super::super::project::ProjectV2AbilityEffect::Inline(effect) = effect {
                        match effect.operation {
                            super::super::project::ProjectV2InlineEffectOperation::CreateItem{..}=>create+=1,
                            super::super::project::ProjectV2InlineEffectOperation::RemoveItems{..}=>remove+=1,
                            _=>{}
                        }
                    }
                }
            }
        }
        assert_eq!((create, remove), (64, 26));
        Ok(())
    }
    #[test]
    fn source_item_closure_foreign_exact_ability_and_removed_schedule_refuse()
    -> Result<(), Box<dyn std::error::Error>> {
        let doc = actual()?;
        let source = doc
            .records
            .iter()
            .find(|r| !r.source_item_abilities.is_empty())
            .ok_or("real source member")?;
        let mut changed = source.clone();
        changed.source_item_abilities[0]
            .target
            .key
            .push_str(".foreign");
        assert!(validate_source_item_abilities(&changed).is_err());
        let mut changed = source.clone();
        let target = changed.source_item_abilities[0].target.clone();
        let ProjectV2AuthoringProfileData::Behavior(behavior) =
            &mut changed.behavior.as_mut().ok_or("actual Behavior")?.data
        else {
            return Err("Behavior kind".into());
        };
        behavior.attacks.retain(|s| s.ability != target);
        behavior.defenses.retain(|s| s.ability != target);
        assert!(validate_source_item_abilities(&changed).is_err());
        Ok(())
    }
    #[test]
    fn source_item_closure_presentation_only_cannot_become_ground_item_writer()
    -> Result<(), Box<dyn std::error::Error>> {
        let doc = actual()?;
        let mut row = doc
            .records
            .into_iter()
            .find(|r| !r.source_item_abilities.is_empty())
            .ok_or("real source member")?;
        let ProjectV2AuthoringProfileData::Ability(ability) =
            &mut row.source_item_abilities[0].data
        else {
            return Err("Ability kind".into());
        };
        let details = ability.details.as_mut().ok_or("actual body")?;
        let super::super::project::ProjectV2AbilityEffect::Inline(effect) = &mut details.effects[0]
        else {
            return Err("inline body".into());
        };
        effect.operation = super::super::project::ProjectV2InlineEffectOperation::PresentationOnly;
        assert!(validate_source_item_abilities(&row).is_err());
        Ok(())
    }
}
/// Test-only use of the actual active native policy decoder, not manually forged stats/appearance.
#[cfg(any(test, feature = "test-support"))]
pub fn callback_source_native_test_policies(
    creature_bytes: &[u8],
    presentation_bytes: &[u8],
    digest: [u8; 32],
) -> Result<CompiledCreaturePolicies, ContentError> {
    let creatures: CreatureProfilesDocument = serde_json::from_slice(creature_bytes)
        .map_err(|_| invalid("callback source Creature fixture"))?;
    let presentations: PresentationProfilesDocument = serde_json::from_slice(presentation_bytes)
        .map_err(|_| invalid("callback source Presentation fixture"))?;
    let mut policies = CompiledCreaturePolicies::from_active_artifact(
        digest,
        creature_policies(&creatures, &presentations)?,
    )
    .map_err(|_| invalid("callback native source fixture policy pin"))?;
    policies.bind_registration_names(&creatures);
    Ok(policies)
}

/// Actual manifest-pinned policy data for tests which do not exercise World,
/// Item, spell execution or artifact activation. This projection is not a native
/// generation and cannot supply their authority. The complete source documents
/// retain name ambiguity and every callback witness's required source cohort.
#[cfg(any(test, feature = "test-support"))]
pub struct CallbackNativePolicyFixture {
    policies: CompiledCreaturePolicies,
    catalog_digest: [u8; 32],
    soul_war_callbacks: bool,
}
#[cfg(any(test, feature = "test-support"))]
impl CallbackNativePolicyFixture {
    pub fn policies(&self) -> &CompiledCreaturePolicies {
        &self.policies
    }

    pub fn source_digest(&self) -> [u8; 32] {
        self.policies.source_digest()
    }
    pub fn catalog_digest(&self) -> [u8; 32] {
        self.catalog_digest
    }
    pub fn qualifies_soul_war_callbacks(&self, digest: [u8; 32]) -> bool {
        digest == self.source_digest() && self.soul_war_callbacks
    }
}

/// Load authentic source policy and event data without compiling/staging an
/// unrelated server/client World generation. All manifest input validation is
/// retained; the ordinary policy decoder and witness binders are shared with
/// native artifact decoding. Its digest identifies only this test projection.
#[cfg(any(test, feature = "test-support"))]
pub fn callback_native_policy_fixture_at(
    path: &Path,
) -> Result<CallbackNativePolicyFixture, ContentError> {
    let input = NativeGameplayInput::from_manifest(path)?;
    let creatures: CreatureProfilesDocument =
        serde_json::from_slice(&input.creature_profiles.bytes)
            .map_err(|_| invalid("callback source Creature fixture"))?;
    let presentations: PresentationProfilesDocument =
        serde_json::from_slice(&input.presentation_profiles.bytes)
            .map_err(|_| invalid("callback source Presentation fixture"))?;
    if creatures.schema != "OTERYN_NATIVE_CREATURE_PROFILES/v1"
        || presentations.schema != "OTERYN_NATIVE_PRESENTATION_PROFILES/v1"
        || creatures.records.len() > MAX_RECORDS
        || presentations.records.len() > MAX_RECORDS
    {
        return Err(invalid("native gameplay profile discriminator or bounds"));
    }
    let catalog = executable_catalog::compile(&input.catalog.bytes, &input.catalog.sha256)
        .map_err(|_| invalid("callback source catalogue fixture"))?;
    let catalog_digest = sha256(&input.catalog.bytes);
    if catalog.artifact_digest() != hex(catalog_digest) {
        return Err(invalid("callback source catalogue digest"));
    }
    let mut binding = b"OTERYN_CALLBACK_NATIVE_POLICY_TEST_PROJECTION/v1\0".to_vec();
    for bytes in [
        input.creature_profiles.bytes.as_slice(),
        input.presentation_profiles.bytes.as_slice(),
        input.catalog.bytes.as_slice(),
    ] {
        binding.extend_from_slice(&sha256(bytes));
    }
    let mut policies = CompiledCreaturePolicies::from_active_artifact(
        sha256(&binding),
        creature_policies(&creatures, &presentations)?,
    )
    .map_err(|_| invalid("callback native source fixture policy pin"))?;
    policies.bind_registration_names(&creatures);
    policies.bind_soul_war_health_callbacks(&creatures);
    Ok(CallbackNativePolicyFixture {
        policies,
        catalog_digest,
        soul_war_callbacks: super::native_soul_war_callbacks::qualifies_document(&creatures),
    })
}

#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used)]
pub fn retained_callback_native_fixture(
    world: oteryn_protocol_oteryn::WorldId,
) -> NativeGameplayState {
    let path = std::env::var_os("OTERYN_FULL_SPELL_TEST_MANIFEST")
        .expect("explicit actual native manifest required for callback authority test");
    retained_callback_native_fixture_at(world, Path::new(&path))
}

#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used)]
pub fn retained_callback_native_fixture_at(
    world: oteryn_protocol_oteryn::WorldId,
    path: &Path,
) -> NativeGameplayState {
    let input =
        NativeGameplayInput::from_manifest(path).expect("qualified native callback test fixture");
    let room = super::qualify_selected_native_gameplay_room(world, &input)
        .expect("qualified native callback test fixture");
    let staged = super::production::StagedGeneration::stage(
        &room.compiled().server_artifact,
        &room.compiled().client_artifact,
        room.compiled().expectation(),
    )
    .expect("qualified native callback test fixture");
    staged
        .runtime_state()
        .native_gameplay()
        .expect("qualified native callback test fixture")
        .clone()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod callback_membership_tests {
    use super::*;
    #[test]
    fn callback_membership_requires_current_digest_and_exact_loaded_profile() {
        let input = super::test_support::input();
        let world = oteryn_protocol_oteryn::WorldId::decode(&[
            1, 144, 0, 0, 0, 8, 112, 0, 128, 0, 0, 0, 0, 0, 0, 8,
        ])
        .expect("qualified native callback test fixture");
        let room = super::super::qualify_selected_native_gameplay_room(world, &input)
            .expect("qualified native callback test fixture");
        let native = decode(&room.compiled().server_artifact)
            .expect("qualified native callback test fixture")
            .state;
        let profile = &native.creature_profiles().records[0].profile;
        let digest = native.source_digest();
        assert!(native.qualifies_current_creature_profile(digest, profile));
        assert!(!native.qualifies_current_creature_profile([0; 32], profile));
        let mut altered = profile.clone();
        if let ProjectV2AuthoringProfileData::Creature(c) = &mut altered.data {
            c.health = Some(999_999);
        }
        assert!(!native.qualifies_current_creature_profile(digest, &altered));
        let mut missing = profile.clone();
        missing.target.key = "oteryn:creature.absent_source_actor".into();
        assert!(!native.qualifies_current_creature_profile(digest, &missing));
    }
}
