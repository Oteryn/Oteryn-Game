//! Core part of `gameplay_transport::charm_progression`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use super::item_ref_admission::pinned_index;
use super::npc_command::bank_coin_definitions;
use crate::content::ProjectEvidenceLimits;
use crate::domain::bestiary::BestiaryRace;
use crate::durability::charm_state::{BestiaryCharmEntry, BestiaryCharmFacts};
use crate::durability::item_fee_burn::FeeChangeFacts;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use std::sync::LazyLock;

pub fn backpack_key() -> &'static str {
    DISCOVERY.backpack
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryContent {
    pub mains: Vec<u32>,
    pub backpack: &'static str,
    pub rookgaard: u32,
    pub floors: [i8; 2],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static DISCOVERY: std::sync::LazyLock<DiscoveryContent> = std::sync::LazyLock::new(|| {
    let content: DiscoveryContent = serde_json::from_str(include_str!(
        "../../../../../content/cyclopedia/discovery-areas.json"
    ))
    .expect("invalid cyclopedia/discovery-areas content");
    assert!(!content.mains.is_empty() && content.mains.windows(2).all(|p| p[0] < p[1]));
    content
});

#[test]
fn load_discovery_content() {
    assert!(!DISCOVERY.mains.is_empty());
}

tokio::task_local! {
    pub static GUARD_STAGE: &'static str;
}

pub(super) fn guard_recovered(error: &crate::durability::DurabilityError, attempts: u32) {
    let (Ok(stage), Some(trace)) = (
        GUARD_STAGE.try_with(|stage| *stage),
        super::connection::diagnostic_connection_trace(),
    ) else {
        return;
    };
    let session = super::format_connection_trace(trace);
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "gameplay_transport",
            "charm_guard_recovered",
        )
        .trace(&session)
        .field("session", oteryn_error_codes::FieldValue::Token(&session))
        .field("stage", oteryn_error_codes::FieldValue::Token(stage))
        .field(
            "error",
            oteryn_error_codes::FieldValue::Token(&format!("{error:?}")),
        )
        .field(
            "attempts",
            oteryn_error_codes::FieldValue::U64(u64::from(attempts)),
        ),
    );
}

/// The canonical Bestiary races and the charm facts over them; `None` when the source does not
/// decode, and the capability is then not offered.
pub struct Bestiary {
    pub maximum_points: u32,
    pub races: Vec<BestiaryRace>,
    pub facts: BestiaryCharmFacts,
    pub bosses: Vec<crate::domain::bosstiary::BosstiaryBoss>,
}

/// W18: the finished Bestiary entry required to select a Tenacity display.
pub fn bestiary_race_completion_threshold(key: &str) -> Option<u32> {
    bestiary()?
        .races
        .iter()
        .find(|race| race.key() == key)
        .map(BestiaryRace::final_kill_threshold)
}

pub fn bestiary() -> Option<&'static Bestiary> {
    static BESTIARY: LazyLock<Option<Bestiary>> = LazyLock::new(|| {
        // The creature reward table's evidence limits for the same source.
        let rows = crate::content::canonical_bestiary_rows(ProjectEvidenceLimits {
            max_documents: 6,
            max_document_bytes: 2_500_000,
            max_total_bytes: 8_000_000,
            max_json_depth: 10,
            max_decoded_fields: 65_000,
            max_string_bytes: 1_000_000,
            max_locator_bytes: 128,
            max_locator_segments: 5,
            max_reference_records: 4096,
            max_import_records: 1,
            max_reimport_states: 1,
        })
        .ok()?;
        let facts =
            BestiaryCharmFacts::new(rows.iter().map(|(race, charm_points)| BestiaryCharmEntry {
                race: race.clone(),
                charm_points: *charm_points,
            }))
            .ok()?;
        let bosses = crate::content::canonical_title_catalogue(ProjectEvidenceLimits {
            max_documents: 6,
            max_document_bytes: 2_500_000,
            max_total_bytes: 8_000_000,
            max_json_depth: 10,
            max_decoded_fields: 65_000,
            max_string_bytes: 1_000_000,
            max_locator_bytes: 128,
            max_locator_segments: 5,
            max_reference_records: 4096,
            max_import_records: 1,
            max_reimport_states: 1,
        })
        .ok()?
        .bosstiary;
        Some(Bestiary {
            maximum_points: rows
                .iter()
                .try_fold(0_u32, |sum, (_, points)| sum.checked_add(*points))?,
            bosses,
            races: rows.into_iter().map(|(race, _)| race).collect(),
            facts,
        })
    });
    BESTIARY.as_ref()
}

/// The canonical Bestiary races in wire index order (index = position + 1).
pub fn canonical_races() -> Option<&'static [BestiaryRace]> {
    bestiary().map(|b| b.races.as_slice())
}

/// The remove's coin facts: the current coin definitions and the main backpack's.
pub fn fee_change(
    admission: &AdmissionOwners<'_, '_, '_>,
    runtime: &crate::foundation::ChannelRuntimeV1,
    backpack: Option<&crate::durability::item_transfer::CharacterBackpack>,
    item_instance_ids: [[u8; 16]; 2],
) -> Option<FeeChangeFacts> {
    let (gold, platinum, crystal) = bank_coin_definitions(admission, runtime)?;
    let index = pinned_index(runtime, admission.active_generation)?;
    let fallback = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: backpack_key().into(),
        revision_ref: index.revision(backpack_key())?.into(),
    };
    let native = admission
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)?;
    let definition = backpack.map_or(&fallback, |b| &b.backpack.definition);
    let backpack = generation_item_facts(native, definition).ok()?;
    Some(FeeChangeFacts {
        item_instance_ids,
        gold,
        platinum,
        crystal,
        backpack,
    })
}

pub fn canonical_bosses() -> Option<&'static [crate::domain::bosstiary::BosstiaryBoss]> {
    bestiary().map(|b| b.bosses.as_slice())
}
