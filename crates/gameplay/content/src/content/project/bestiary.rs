//! Bestiary facts projected from the canonical Creature admission source. This decoder grants
//! no generation or activation authority; owning Content qualification binds runtime consumption.

use super::{
    ProjectError, ProjectEvidenceLimits, ProjectReferenceRecord, ProjectV2AuthoringProfileData,
    ProjectV2SourceIdentityBinding, parse_strict,
};
use crate::domain::bestiary::BestiaryRace;
use crate::domain::bosstiary::BosstiaryBoss;
use crate::domain::charm::BestiaryRaceKey;
use serde::Deserialize;

const INDEX: &[u8] = include_bytes!("../../../../../../content/creatures/definitions/index.json");
// The compiler still needs literal include paths. The index owns their order.
const SHARD_BYTES: [&[u8]; 5] = [
    include_bytes!("../../../../../../content/creatures/definitions/creatures-00000-00499.json"),
    include_bytes!("../../../../../../content/creatures/definitions/creatures-00500-00999.json"),
    include_bytes!("../../../../../../content/creatures/definitions/creatures-01000-01499.json"),
    include_bytes!("../../../../../../content/creatures/definitions/creatures-01500-01999.json"),
    include_bytes!("../../../../../../content/creatures/definitions/creatures-02000-02137.json"),
];
// Invalid embedded shard names are a build defect.
#[allow(clippy::expect_used)]
static SHARDS: std::sync::LazyLock<[(&str, &[u8]); 5]> = std::sync::LazyLock::new(|| {
    static NAMES: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        serde_json::from_slice::<Index>(INDEX)
            .expect("creature index")
            .shards
    });
    assert_eq!(NAMES.len(), SHARD_BYTES.len());
    std::array::from_fn(|i| (NAMES[i].as_str(), SHARD_BYTES[i]))
});
#[test]
fn shard_paths_are_sorted_and_unique() {
    assert!(SHARDS.windows(2).all(|w| w[0].0 < w[1].0));
}

const CREATURE_COUNT: usize = 2_138;
const CREATURE_BINDING_COUNT: usize = 2_155;
const BESTIARY_COUNT: usize = 834;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    schema: String,
    family: String,
    record_count: usize,
    attached_authoring_profiles: usize,
    attached_source_bindings: usize,
    shard_size: usize,
    shards: Vec<String>,
    legacy_source: LegacySource,
    /// Native profile overlay descriptors; they create no canonical identity or Bestiary row.
    #[serde(default, rename = "spell_imports")]
    _spell_imports: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacySource {
    schema: String,
    path: String,
    #[serde(rename = "git_blob_sha")]
    _git_blob_sha: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shard {
    schema: String,
    family: String,
    shard: ShardRange,
    source_legacy_role: String,
    records: Vec<Record>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShardRange {
    index: usize,
    start: usize,
    end: usize,
    count: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    definition: ProjectReferenceRecord,
    authoring: ProjectV2AuthoringProfileData,
    source_bindings: Vec<ProjectV2SourceIdentityBinding>,
}

/// Decode all canonical source records within caller-selected evidence limits, returning the
/// existing race type and its Charm points. Source revisions are retained verbatim.
#[allow(
    dead_code,
    reason = "native Charm generation binding is the separately owned consumer"
)]
pub fn canonical_bestiary_rows(
    limits: ProjectEvidenceLimits,
) -> Result<Vec<(BestiaryRace, u32)>, ProjectError> {
    decode_sources(INDEX, &*SHARDS, limits)
}

/// The canonical races with their Bestiary difficulty (`harmless` to `challenging`), as the
/// Bestiary achievements count fully unlocked entries by difficulty.
pub fn canonical_bestiary_difficulties(
    limits: ProjectEvidenceLimits,
) -> Result<Vec<(BestiaryRace, String)>, ProjectError> {
    Ok(decode_sources_with_difficulty(INDEX, &*SHARDS, limits)?
        .into_iter()
        .map(|(race, _, difficulty)| (race, difficulty))
        .collect())
}

/// Canonical identity/class and identity/category input for completion titles. This projects
/// the same validated Creature source cut as Bestiary/Charm; it grants no activation authority.
#[derive(Debug, Clone)]
pub struct CanonicalTitleCatalogue {
    pub bestiary: Vec<(BestiaryRace, String)>,
    pub bosstiary: Vec<BosstiaryBoss>,
}

pub fn canonical_title_catalogue(
    limits: ProjectEvidenceLimits,
) -> Result<CanonicalTitleCatalogue, ProjectError> {
    let decoded = decode_catalogue(INDEX, &*SHARDS, limits)?;
    let bestiary = decoded
        .classes
        .into_iter()
        .map(|(race, class)| {
            let class =
                class
                    .filter(|class| !class.is_empty())
                    .ok_or(ProjectError::InvalidProject(
                        "missing Bestiary class for completion title",
                    ))?;
            Ok((race, class))
        })
        .collect::<Result<Vec<_>, ProjectError>>()?;
    if decoded
        .bosses
        .iter()
        .any(|boss| crate::domain::bosstiary::kill_thresholds(&boss.category).is_none())
    {
        return Err(ProjectError::InvalidProject(
            "unknown Bosstiary category for completion title",
        ));
    }
    Ok(CanonicalTitleCatalogue {
        bestiary,
        bosstiary: decoded.bosses,
    })
}

fn decode_sources(
    index_bytes: &[u8],
    shards: &[(&str, &[u8])],
    limits: ProjectEvidenceLimits,
) -> Result<Vec<(BestiaryRace, u32)>, ProjectError> {
    Ok(decode_sources_with_difficulty(index_bytes, shards, limits)?
        .into_iter()
        .map(|(race, charm_points, _)| (race, charm_points))
        .collect())
}

fn decode_sources_with_difficulty(
    index_bytes: &[u8],
    shards: &[(&str, &[u8])],
    limits: ProjectEvidenceLimits,
) -> Result<Vec<(BestiaryRace, u32, String)>, ProjectError> {
    Ok(decode_catalogue(index_bytes, shards, limits)?.rows)
}

struct DecodedCatalogue {
    rows: Vec<(BestiaryRace, u32, String)>,
    classes: Vec<(BestiaryRace, Option<String>)>,
    bosses: Vec<BosstiaryBoss>,
}

fn decode_catalogue(
    index_bytes: &[u8],
    shards: &[(&str, &[u8])],
    limits: ProjectEvidenceLimits,
) -> Result<DecodedCatalogue, ProjectError> {
    let limits = limits.validate()?;
    limits.check(
        "Bestiary source documents",
        shards.len() + 1,
        limits.max_documents,
    )?;
    let mut total_bytes = 0;
    for bytes in std::iter::once(index_bytes).chain(shards.iter().map(|(_, bytes)| *bytes)) {
        limits.check(
            "Bestiary source document bytes",
            bytes.len(),
            limits.max_document_bytes,
        )?;
        total_bytes = super::checked_limit_sum(
            "Bestiary source bytes",
            total_bytes,
            bytes.len(),
            limits.max_total_bytes,
        )?;
    }
    let index: Index = parse_strict(index_bytes, limits)?;
    if index.schema != "OTERYN_FAMILY_INDEX/v1"
        || index.family != "Creature"
        || index.record_count != CREATURE_COUNT
        || index.attached_authoring_profiles != CREATURE_COUNT
        || index.attached_source_bindings != CREATURE_BINDING_COUNT
        || index.shard_size != 500
        || index
            .shards
            .iter()
            .map(String::as_str)
            .ne(shards.iter().map(|(path, _)| *path))
        || index.legacy_source.schema != super::WORLD_PROJECT_REFERENCE_SCHEMA
    {
        return Err(ProjectError::InvalidProject(
            "Bestiary Creature source index mismatch",
        ));
    }
    limits.check(
        "Bestiary source records",
        index.record_count,
        limits.max_reference_records,
    )?;
    let mut rows = Vec::new();
    let mut classes = Vec::new();
    let mut bosses = Vec::new();
    let mut previous = None;
    let mut seen = 0;
    let mut seen_bindings = 0;
    for (ordinal, (_, bytes)) in shards.iter().enumerate() {
        let shard: Shard = parse_strict(bytes, limits)?;
        if shard.schema != "OTERYN_CREATURE_ADMISSION_SHARD/v1"
            || shard.family != "Creature"
            || shard.source_legacy_role != index.legacy_source.path
            || shard.shard.index != ordinal
            || shard.shard.start != seen
            || shard.shard.count != shard.records.len()
            || shard.shard.count != index.shard_size.min(index.record_count - seen)
            || shard.shard.end.checked_add(1) != seen.checked_add(shard.shard.count)
        {
            return Err(ProjectError::InvalidProject(
                "Bestiary Creature shard mismatch",
            ));
        }
        for record in shard.records {
            let identity = record.definition.identity();
            if !matches!(&record.definition, ProjectReferenceRecord::Creature { .. })
                || identity.family != "Creature"
                || previous
                    .as_ref()
                    .is_some_and(|key: &String| key >= &identity.key)
                || record.source_bindings.is_empty()
                || record.source_bindings.iter().any(|binding| {
                    binding.target.family != super::ProjectV2Family::Creature
                        || binding.target.key != identity.key
                        || binding.target.revision != identity.revision
                })
            {
                return Err(ProjectError::InvalidProject(
                    "Bestiary Creature record binding mismatch",
                ));
            }
            identity.lower()?;
            previous = Some(identity.key.clone());
            let ProjectV2AuthoringProfileData::Creature(profile) = record.authoring else {
                return Err(ProjectError::InvalidProject(
                    "Bestiary authoring is not Creature",
                ));
            };
            // Match the production Creature reward owner's category precedence.
            if let Some(category) = profile
                .details
                .as_ref()
                .and_then(|details| details.bosstiary.as_ref().map(|boss| &boss.category))
                .or_else(|| profile.bosstiary.as_ref().map(|boss| &boss.category))
            {
                bosses.push(BosstiaryBoss {
                    key: identity.key.clone(),
                    category: category.clone(),
                });
            }
            if let Some(bestiary) = profile.bestiary {
                if bestiary.kill_thresholds.len() != 3 {
                    return Err(ProjectError::InvalidProject(
                        "Charm Bestiary requires three thresholds",
                    ));
                }
                BestiaryRaceKey::new(identity.key.clone())
                    .map_err(|_| ProjectError::InvalidProject("invalid Charm Bestiary race key"))?;
                let race = BestiaryRace::new(
                    identity.key.clone(),
                    identity.revision.clone(),
                    bestiary.kill_thresholds,
                )
                .map_err(|_| {
                    ProjectError::InvalidProject("invalid Bestiary identity or thresholds")
                })?;
                let class = profile
                    .details
                    .as_ref()
                    .and_then(|details| details.bestiary.as_ref().map(|entry| entry.class.clone()));
                classes.push((race.clone(), class));
                rows.push((race, u32::from(bestiary.charm_points), bestiary.difficulty));
            }
            seen += 1;
            seen_bindings += record.source_bindings.len();
        }
    }
    if seen != CREATURE_COUNT
        || seen_bindings != CREATURE_BINDING_COUNT
        || rows.len() != BESTIARY_COUNT
    {
        return Err(ProjectError::InvalidProject(
            "canonical Bestiary population mismatch",
        ));
    }
    Ok(DecodedCatalogue {
        rows,
        classes,
        bosses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> ProjectEvidenceLimits {
        ProjectEvidenceLimits {
            max_documents: 6,
            // Final canonical source encoding: max shard2,441,222B; corpus7,874,783B.
            // Bound encoded formatting/provenance independently of unchanged decoded quotas.
            max_document_bytes: 2_500_000,
            max_total_bytes: 8_000_000,
            max_json_depth: 10,
            max_decoded_fields: 65_000,
            max_string_bytes: 1_000_000,
            max_locator_bytes: 128,
            max_locator_segments: 5,
            max_reference_records: CREATURE_COUNT,
            max_import_records: 1,
            max_reimport_states: 1,
        }
    }

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    #[test]
    fn crystal_boss_categories_are_in_the_canonical_catalogue() -> TestResult {
        use crate::content::{
            native_gameplay::NativeGameplayInput, native_gameplay_test_world_id,
            qualified_native_gameplay_test_state, qualify_selected_native_gameplay_room,
        };

        let catalogue = canonical_title_catalogue(limits())?;
        let expected = [
            ("the_horned_fox", "nemesis"),
            ("lethal_lissy", "nemesis"),
            ("ron_the_ripper", "nemesis"),
            ("brutus_bloodbeard", "nemesis"),
            ("deadeye_devious", "nemesis"),
            ("cublarc_the_plunderer", "nemesis"),
            ("enusat_the_onyx_wing", "bane"),
            ("the_primal_menace", "archfoe"),
            ("ayana_the_crimson_curse", "nemesis"),
            ("twisterror", "archfoe"),
            ("gralvalon", "archfoe"),
            ("malvaroth", "archfoe"),
        ];
        for (name, category) in expected {
            let key = format!("oteryn:creature.{name}");
            assert_eq!(
                catalogue
                    .bosstiary
                    .iter()
                    .find(|boss| boss.key == key)
                    .map(|boss| boss.category.as_str()),
                Some(category),
                "{key}",
            );
        }
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let input = NativeGameplayInput::from_manifest(&manifest)?;
        let room = qualify_selected_native_gameplay_room(native_gameplay_test_world_id()?, &input)?;
        let native = qualified_native_gameplay_test_state(room.compiled())?;
        for (name, category) in expected {
            let key = format!("oteryn:creature.{name}");
            assert_eq!(
                native
                    .reward_table()
                    .boss(&key)
                    .map(|boss| boss.category.as_str()),
                Some(category),
                "{key}",
            );
        }
        Ok(())
    }

    #[test]
    fn canonical_title_catalogue_retains_all_classes_and_boss_categories() -> TestResult {
        let catalogue = canonical_title_catalogue(limits())?;
        let rows = canonical_bestiary_rows(limits())?;
        assert_eq!(catalogue.bestiary.len(), 834);
        for ((race, class), (existing, _)) in catalogue.bestiary.iter().zip(&rows) {
            assert_eq!(
                race, existing,
                "title projection preserves the existing race identity and thresholds"
            );
            assert!(
                oteryn_protocol_oteryn::character_info::BestiaryClass::from_name(class).is_some()
            );
        }
        let classes: std::collections::BTreeSet<_> =
            catalogue.bestiary.iter().map(|(_, class)| class).collect();
        assert_eq!(classes.len(), 21);
        assert_eq!(catalogue.bosstiary.len(), 337);
        for (category, expected) in [("bane", 79), ("archfoe", 138), ("nemesis", 120)] {
            assert_eq!(
                catalogue
                    .bosstiary
                    .iter()
                    .filter(|boss| boss.category == category)
                    .count(),
                expected
            );
        }
        assert!(
            catalogue
                .bosstiary
                .iter()
                .any(|boss| boss.key == "oteryn:creature.ahau" && boss.category == "archfoe")
        );
        assert!(
            catalogue
                .bosstiary
                .windows(2)
                .all(|rows| rows[0].key < rows[1].key),
            "source identities are unique and ordered"
        );
        Ok(())
    }

    fn mutate_first_shard(
        mutator: impl FnOnce(&mut serde_json::Value) -> TestResult,
    ) -> TestResult<Vec<(BestiaryRace, u32)>> {
        let mut shard: serde_json::Value = serde_json::from_slice(SHARDS[0].1)?;
        mutator(&mut shard)?;
        let bytes = serde_json::to_vec(&shard)?;
        let mut shards = *SHARDS;
        shards[0].1 = bytes.as_slice();
        Ok(decode_sources(INDEX, &shards, limits())?)
    }

    #[test]
    fn canonical_projection_retains_all_834_admitted_bestiary_blocks() -> TestResult {
        let rows = canonical_bestiary_rows(limits())?;
        assert_eq!(rows.len(), BESTIARY_COUNT);
        assert!(
            rows.windows(2)
                .all(|pair| pair[0].0.key() < pair[1].0.key())
        );
        for (key, thresholds, points) in [
            ("oteryn:creature.rat", [10, 100, 250], 5),
            // Crystal201189f cake_golem.lua:11-20 is an admitted Bestiary,
            // not only a native combat-profile overlay.
            ("oteryn:creature.cake_golem", [2, 3, 5], 30),
            ("oteryn:creature.draptor", [2, 3, 5], 50),
            ("oteryn:creature.bride_of_night", [2, 3, 5], 50),
            ("oteryn:creature.day_night_harpy", [100, 1000, 2500], 50),
            ("oteryn:creature.doomsday_cultist", [2, 3, 5], 30),
            ("oteryn:creature.midnight_warrior", [2, 3, 5], 50),
        ] {
            let (race, actual_points) = rows
                .iter()
                .find(|(race, _)| race.key() == key)
                .ok_or("canonical Bestiary race is absent")?;
            assert_eq!(race.definition_revision(), "definition-r1");
            assert_eq!(race.kill_thresholds(), thresholds);
            assert_eq!(*actual_points, points);
        }
        assert!(
            !rows
                .iter()
                .any(|(race, _)| race.key() == "oteryn:creature.a_carved_stone_tile")
        );
        Ok(())
    }

    #[test]
    fn canonical_population_refuses_a_missing_admitted_bestiary_profile() -> TestResult {
        let result = mutate_first_shard(|shard| {
            let record = shard["records"]
                .as_array_mut()
                .ok_or("source records")?
                .iter_mut()
                .find(|record| record["authoring"]["profile"]["bestiary"].is_object())
                .ok_or("admitted Bestiary source profile")?;
            record["authoring"]["profile"]["bestiary"] = serde_json::Value::Null;
            Ok(())
        });
        let Err(error) = result else {
            return Err("missing admitted Bestiary profile was accepted".into());
        };
        assert!(matches!(
            error.downcast_ref::<ProjectError>(),
            Some(ProjectError::InvalidProject(
                "canonical Bestiary population mismatch"
            ))
        ));
        Ok(())
    }

    #[test]
    fn malformed_thresholds_and_source_alignment_fail_closed() {
        for thresholds in [vec![1, 2], vec![0, 2, 3], vec![1, 1, 3], vec![3, 2, 1]] {
            assert!(
                mutate_first_shard(|shard| {
                    let record = shard["records"]
                        .as_array_mut()
                        .ok_or("canonical records absent")?
                        .iter_mut()
                        .find(|record| record["authoring"]["profile"]["bestiary"].is_object())
                        .ok_or("canonical Bestiary record absent")?;
                    record["authoring"]["profile"]["bestiary"]["kill_thresholds"] =
                        serde_json::json!(thresholds);
                    Ok(())
                })
                .is_err()
            );
        }
        for field in ["schema", "family", "source_legacy_role"] {
            assert!(
                mutate_first_shard(|shard| {
                    shard[field] = serde_json::json!("wrong");
                    Ok(())
                })
                .is_err()
            );
        }
        for field in ["key", "revision", "family"] {
            assert!(
                mutate_first_shard(|shard| {
                    shard["records"][0]["source_bindings"][0]["target"][field] =
                        serde_json::json!("wrong");
                    Ok(())
                })
                .is_err()
            );
        }
        assert!(
            mutate_first_shard(|shard| {
                shard["records"]
                    .as_array_mut()
                    .ok_or("canonical records absent")?
                    .swap(0, 1);
                Ok(())
            })
            .is_err()
        );
        assert!(
            mutate_first_shard(|shard| {
                shard["records"][1] = shard["records"][0].clone();
                Ok(())
            })
            .is_err()
        );
        assert!(
            mutate_first_shard(|shard| {
                shard["shard"]["start"] = serde_json::json!(1);
                Ok(())
            })
            .is_err()
        );
    }

    #[test]
    fn current_canonical_corpus_has_bounded_source_budget() {
        let total = INDEX.len() + SHARDS.iter().map(|(_, bytes)| bytes.len()).sum::<usize>();
        // Native overlay metadata may be re-encoded without changing canonical Creature facts.
        // Check the bounded corpus envelope, not a formatting-dependent index byte count.
        assert!(total > 4_700_000);
        assert!(total <= limits().max_total_bytes);
        assert_eq!(limits().max_total_bytes, 8_000_000);
        assert_eq!(limits().max_document_bytes, 2_500_000);
        // The larger byte encoding grants no deeper/wider/string-richer source budget.
        assert_eq!(limits().max_json_depth, 10);
        assert_eq!(limits().max_decoded_fields, 65_000);
        assert_eq!(limits().max_string_bytes, 1_000_000);
        assert!(
            SHARDS
                .iter()
                .all(|(_, bytes)| bytes.len() <= limits().max_document_bytes)
        );
        assert_eq!(limits().max_reference_records, 2_138);
    }

    #[test]
    fn source_budgets_and_duplicate_members_are_enforced() {
        let mut changed = limits();
        changed.max_documents = 4;
        assert!(matches!(
            canonical_bestiary_rows(changed),
            Err(ProjectError::LimitExceeded { .. })
        ));
        changed = limits();
        changed.max_document_bytes = SHARDS[1].1.len() - 1;
        assert!(matches!(
            canonical_bestiary_rows(changed),
            Err(ProjectError::LimitExceeded { .. })
        ));
        changed = limits();
        changed.max_total_bytes =
            INDEX.len() + SHARDS.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() - 1;
        assert!(matches!(
            canonical_bestiary_rows(changed),
            Err(ProjectError::LimitExceeded { .. })
        ));
        changed = limits();
        changed.max_reference_records = CREATURE_COUNT - 1;
        assert!(matches!(
            canonical_bestiary_rows(changed),
            Err(ProjectError::LimitExceeded { .. })
        ));
        for (depth, fields, strings) in [
            (9, 65_000, 1_000_000),
            (10, 50, 1_000_000),
            (10, 65_000, 100),
        ] {
            changed = limits();
            changed.max_json_depth = depth;
            changed.max_decoded_fields = fields;
            changed.max_string_bytes = strings;
            assert!(canonical_bestiary_rows(changed).is_err());
        }
        changed = limits();
        changed.max_json_depth = 0;
        assert!(matches!(
            canonical_bestiary_rows(changed),
            Err(ProjectError::InvalidLimit(_))
        ));
        let duplicate = br#"{"schema":"OTERYN_FAMILY_INDEX/v1","schema":"duplicate"}"#;
        assert!(matches!(
            decode_sources(duplicate, &*SHARDS, limits()),
            Err(ProjectError::DuplicateJsonMember(_))
        ));
    }
}
