#![cfg(target_os = "linux")]
#![allow(clippy::expect_used, clippy::panic)]

use oteryn_game_server::content::*;
use oteryn_gameplay_content_promotion::content::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

const DOCUMENTS: [(&str, usize, &str); 11] = [
    (
        "assets/catalog.json",
        56,
        "fa61df1076ef66e8c69b6182db1b13fe2ccb92653ab16a148d1fbaf773adb344",
    ),
    (
        "content.lock.json",
        433,
        "48be3195a5c451ca8ad224b2226e89a16f81187b4b643739989e8d80b358bde4",
    ),
    (
        "definitions/declarations.json",
        29_129_667,
        "39e054c259160f6d755429c970dd1eb20f3d8a1e6206b21f4d7d3f4cb7ce2a30",
    ),
    (
        "definitions/reference.json",
        27_977_193,
        "0f5796d653f9711364babaf7534dca0b377766399fcd92c16fdfa412a92bebb3",
    ),
    (
        "editor/author.json",
        120_554,
        "4e859aa6ce4e1e60aaadc78d101a2fe1a5e8ea8c59a4678a1cd6111cf45b5c40",
    ),
    (
        "manifest.json",
        1962,
        "492a1df3ae5b7b2c3ecfea7f45668481d6b209f772f492d920792990c972d606",
    ),
    (
        "presentations/bindings.json",
        73,
        "b7d27b2d7fde6370b7ae56c2c60412f2b213a4a5e92e7db82dd4b59a64359cd7",
    ),
    (
        "project.json",
        413,
        "3c768332d40a7f61fc079d192b6391fca3eeaf351a05c14479a30003a932d9b1",
    ),
    (
        "provenance/imports.json",
        6_777_747,
        "65984acb59cc5737b7d8a8ecc3c0fbe180b05c1829a7b891139f6c34e90676aa",
    ),
    (
        "provenance/sources.json",
        1_759_710,
        "53ef1fa661a42d23bdf25d19ea8f92b9b33e5c33997b87c45b98a26f1486f090",
    ),
    (
        "worlds/world.json",
        72,
        "0dcc223c4a904834a58b3ad2b1c7882636cc66c9123aafdb25bb69a1d4670dfa",
    ),
];
/// Successor authoring-tree directory markers that coexist under the legacy package root.
///
/// They are not WorldProject manifest locators: capture opens only control and manifest-listed
/// documents, so these files never enter the legacy package, its digests or runtime content.
const SUCCESSOR_TREE_MARKERS: [&str; 10] = [
    "areas/cities/index.json",
    "areas/hunting-places/index.json",
    "areas/islands/index.json",
    "areas/regions/index.json",
    "areas/streets/index.json",
    "objects/index.json",
    "placements/index.json",
    "terrain/index.json",
    "transitions/index.json",
    "worlds/index.json",
];
/// The one successor shard that sits beside a legacy locator: the `World` family record in
/// `worlds/`. Legacy lookups of `worlds/world.json` scan that directory, so this exception is
/// bounded to exactly one shard and is counted in the scan budget of `filesystem_limits`.
const SHARED_DIRECTORY_SUCCESSOR_SHARDS: [&str; 1] = ["worlds/worlds-00000-00000.json"];
const CRYSTAL_ITEM_COLLISION: &str = "terrain/crystal-item-collision.bin";
/// Successor family shards (written by `tools/content-schema/world-authoring`) are likewise
/// never WorldProject locators. They sit only in a successor directory that holds no legacy
/// locator, so legacy locator lookups scan no additional directory entries, except for the
/// single explicit `SHARED_DIRECTORY_SUCCESSOR_SHARDS` entry.
fn is_successor_shard(locator: &str) -> bool {
    // Native Activity definitions and Crystal collision are inputs to the compiled World.
    locator == "source-static-definitions.json"
        || locator == CRYSTAL_ITEM_COLLISION
        || SHARED_DIRECTORY_SUCCESSOR_SHARDS.contains(&locator)
        || is_unshared_successor_shard(locator)
        || is_spawn_family_file(locator)
        || is_npc_placement_family_file(locator)
}
/// The `Npc.Placement` family (NPC-PLACE-1a): its index, held list and shards sit in
/// `npc-placements/`, a successor directory that holds no legacy locator.
/// `convert_placements.py --check` pins their bytes and `validate_materialized_game_tree.py`
/// pins the index against the files on disk.
fn is_npc_placement_family_file(locator: &str) -> bool {
    locator.strip_prefix("npc-placements/").is_some_and(|name| {
        name == "index.json"
            || name == "held.json"
            || (name.starts_with("placements-") && name.ends_with(".json"))
    })
}
/// The `Spawn.Source` family (SPAWN-CONTENT-1; CREATURE-AI-0 section 6.1): its index, held
/// point and group reports and shards sit in `spawns/`, a successor directory that is not a contract
/// tree node and holds no legacy locator. `convert_spawns.py --check` pins their bytes and
/// `validate_materialized_game_tree.py` pins the index against the files on disk.
fn is_spawn_family_file(locator: &str) -> bool {
    locator.strip_prefix("spawns/").is_some_and(|name| {
        name == "index.json"
            || name == "held-bosses.json"
            || name == "held-groups.json"
            || name == "unsupported-crystal-201189f8.json"
            || (name.starts_with("spawns-") && name.ends_with(".json"))
    })
}
fn is_unshared_successor_shard(locator: &str) -> bool {
    SUCCESSOR_TREE_MARKERS.iter().any(|marker| {
        let directory = marker.trim_end_matches("index.json");
        locator.strip_prefix(directory).is_some_and(|name| {
            !name.contains('/') && (name.ends_with(".json") || name.ends_with(".b3"))
        }) && !DOCUMENTS
            .iter()
            .any(|(document, _, _)| document.starts_with(directory))
    })
}
/// WO-2 and Area catalogue shards beside the legacy package: `(directory, shard prefix)`.
/// Their bytes are pinned by `build_catalogue.py --check` and `build_areas.py build --check`,
/// not by this package inventory.
const WORLD_CATALOGUE_SHARDS: [(&str, &str); 4] = [
    ("terrain/", "terrain-"),
    ("objects/", "objects-"),
    ("areas/cities/", "areas-"),
    ("areas/regions/", "areas-"),
];
const TREE_CONTRACT: &str =
    "docs/agents/evidence/OTV2-20260925-full-game-content-ruleset-tree-v1.json";
const TREE_DIRECTORY_NODES: usize = 97;
const TREE_SHA256: &str = "858597e21d112d2b949e95a6947fac81919156499b1eedfb731195ee5c331072";
/// A12 (ITEM-ID-1b): the protected Item family less the 4,590 D149 records, on Tibia keys,
/// plus the 404 donor epoch-2 records and the 62 appearance-only records (ITEM-ADD-1, Snowball 53855, r25 40450),
/// plus the 68 client-only Crystal market Items minted by E06.
const ITEMS: usize = 34_111;
/// Actual canonical package: 2,286,109 JSON values; retain a bounded 2.4M budget.
const FULL_FAMILY_MAX_DECODED_FIELDS: usize = 2_400_000;
const FULL_FAMILY_MAX_STRING_BYTES: usize = 43_000_000;
/// Canary creature admission pilot (OTERYN_WORLD_PROJECT_V2_CREATURE_ADMISSION_V1 §7 slice 3).
/// Full generated population, including qualified source proxies and Wiki metadata.
const CREATURES: usize = 2_138;
// Shared Creature definitions retain every distinct source receipt.
const CREATURE_SOURCE_BINDINGS: usize = CREATURES + 17;
const CTGAP_CREATURE_BATCH: &str = "ctgap-wiki-creatures-2026-12-02";
const CREATURE_RECORDS: usize = 28_255;
const CREATURE_PROFILES: usize = 27_044;
/// NPC admission wave A (OTERYN_WORLD_PROJECT_V2_NPC_ADMISSION_V1 §7 slice 4).
const NPCS: usize = 1296;
const NPC_RECORDS: usize = 2_589;
// Includes BANK-3's Henricus blessing Service.
// S10 adds one bank, three promotion and six blessing Service declarations.
// N3 adds Buddel’s travel Service.
// q115 train 2 adds the Battlemart, Cael and The Lootmonger trade Services (2559 before).
// The Cyclopedia trade capture adds thirteen trade Services (2562 before).
// Three further trade Services complete the shop set (2575 before).
// Cillia sells the exhibition weapon replicas: oteryn:service.trade.cillia (2578 before).
const NPC_DECLARATIONS: usize = 2579;
const NPC_DIALOGUES: usize = 859;
const NPC_BINDINGS: usize = 2747;
/// Encounter admission (OTERYN_WORLD_PROJECT_V2_ENCOUNTER_ADMISSION_V1 §5 slice 4).
const ENCOUNTERS: usize = 108;
/// Source-bound encyclopedia Documents, referenced by exactly the same number of creatures.
const ENCYCLOPEDIA_DOCUMENTS: usize = 1_609;

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn project_root() -> PathBuf {
    repository_root().join("content/world")
}

fn limits() -> ProjectEvidenceLimits {
    ProjectEvidenceLimits {
        max_documents: DOCUMENTS.len(),
        max_document_bytes: 96_000_000,
        max_total_bytes: 160_000_000,
        max_json_depth: 24,
        max_decoded_fields: FULL_FAMILY_MAX_DECODED_FIELDS,
        max_string_bytes: FULL_FAMILY_MAX_STRING_BYTES,
        max_locator_bytes: 160,
        max_locator_segments: 8,
        max_reference_records: CW2_B1_FULL_ITEM_FAMILY_COUNT + CREATURE_RECORDS + NPC_RECORDS,
        max_import_records: 36,
        max_reimport_states: 404,
    }
}

fn filesystem_limits() -> ProjectFilesystemLimits {
    ProjectFilesystemLimits {
        project: limits(),
        max_entries_per_directory_scan: 32,
        // The successor authoring tree adds 16 legitimate siblings under content/
        // (22 entries versus the 6-entry legacy baseline). Root lookup scans that
        // ambient parent, so retain the original 128-entry evidence budget plus
        // exactly that bounded sibling delta without relaxing the per-scan limit.
        // The 10 successor world markers add 5 siblings to the package root (seen by
        // each of the 11 locator lookups) plus 1 entry in worlds/: exactly 56 more. The
        // World family adds one shard beside worlds/world.json, which the single
        // `worlds/world.json` lookup scans once: exactly 1 more (144 + 56 + 1). The `spawns/`
        // family directory adds one more sibling to the package root, which the capture
        // scans: 4 more entries scanned in total, measured (144 + 56 + 1 + 4). Beside this
        // branch's spell imports the capture scans that sibling twice more: 2 more, measured.
        // The reviewed World pins (`pins/`, WORLD-BUNDLE-CI-1) add one sibling to the package root, seen by
        // each of the 11 locator lookups: 11 more, measured.
        // The `npc-placements/` family directory (NPC-PLACE-1a) adds one more sibling to the package
        // root, seen by each of the 11 locator lookups: 11 more, measured.
        // LOOP-MAP-1 (#2152) adds the `content/cyclopedia/` sibling of `world` under `content/`: +1 (measured, 230).
        // WEATHER-1 adds the `content/weather/` sibling of `world` under `content/`: +1 (measured, 231).
        // CRAFT-CONTENT-1 adds content/craft/: +1 (measured, 232).
        // Native Activity registry adds one root entry to each of 11 locator scans.
        max_total_directory_entries_scanned: 144 + 56 + 1 + 4 + 2 + 11 + 11 + 1 + 1 + 1 + 11,
    }
}

fn collect_files(root: &Path, directory: &Path, files: &mut Vec<String>) {
    for entry in fs::read_dir(directory).expect("read canonical package directory") {
        let entry = entry.expect("canonical package directory entry");
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).expect("canonical package metadata");
        assert!(!metadata.file_type().is_symlink(), "{}", path.display());
        if metadata.is_dir() {
            collect_files(root, &path, files);
        } else {
            assert!(metadata.is_file(), "{}", path.display());
            files.push(
                path.strip_prefix(root)
                    .expect("file remains below package root")
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

fn tree_digest(root: &Path) -> String {
    let mut tree = Sha256::new();
    for (locator, _, _) in DOCUMENTS {
        let bytes = fs::read(root.join(locator)).expect("read canonical package document");
        tree.update((locator.len() as u64).to_be_bytes());
        tree.update(locator.as_bytes());
        tree.update((bytes.len() as u64).to_be_bytes());
        tree.update(bytes);
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(64);
    for byte in tree.finalize() {
        encoded.push(char::from(HEX[usize::from(byte >> 4)]));
        encoded.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    encoded
}

fn promoted_atom_count(semantics: &ReferenceItemSemantics) -> usize {
    use ReferenceItemField::Known;

    let mut count = 0_usize;
    if let Known(value) = &semantics.presentation {
        count += usize::from(matches!(&value.name, Known(_)));
    }
    if let Known(value) = &semantics.weapon {
        count += usize::from(matches!(&value.attack, Known(_)));
        count += usize::from(matches!(&value.defense, Known(_)));
        count += usize::from(matches!(&value.extra_defense, Known(_)));
        count += usize::from(matches!(&value.range, Known(_)));
        count += usize::from(matches!(&value.hit_chance, Known(_)));
    }
    if let Known(value) = &semantics.protection {
        count += usize::from(matches!(&value.armor, Known(_)));
    }
    if let Known(value) = &semantics.charges {
        count += usize::from(matches!(&value.count, Known(_)));
    }
    if let Known(value) = &semantics.container {
        count += usize::from(matches!(&value.capacity, Known(_)));
    }
    count
}

/// Typed Item facts promoted by Item enrichment Wave 1.
fn wave1_atom_count(semantics: &ReferenceItemSemantics) -> usize {
    use ReferenceItemField::Known;

    let mut count = 0_usize;
    if let Known(value) = &semantics.weapon {
        count += usize::from(matches!(&value.weapon_type, Known(_)));
    }
    if let Known(value) = &semantics.imbuement {
        count += usize::from(matches!(&value.slot_count, Known(_)));
    }
    if let Known(value) = &semantics.stack {
        count += usize::from(matches!(&value.stackable, Known(false)));
        if matches!(value.stackable, Known(true)) {
            assert_eq!(value.stack_max, Known(100));
        } else {
            assert!(matches!(&value.stack_max, ReferenceItemField::Unknown));
        }
    }
    if let Known(value) = &semantics.trade_restrictions {
        count += usize::from(matches!(&value.marketable, Known(_)));
    }
    count
}

#[test]
fn tracked_package_has_exact_inventory_digests_and_no_runtime_identity_layer()
-> Result<(), Box<dyn std::error::Error>> {
    let root = project_root();
    let mut files = Vec::new();
    collect_files(&root, &root, &mut files);
    // The reviewed World pins (`pins/`, WORLD-BUNDLE-CI-1) are CI inputs, not package documents.
    files.retain(|locator| !locator.starts_with("pins/"));
    let files_seen = files.clone();
    assert!(
        files_seen
            .iter()
            .any(|path| path == "source-static-definitions.json")
    );
    assert!(files_seen.iter().any(|path| path == CRYSTAL_ITEM_COLLISION));
    assert_eq!(
        world_project_sha256(&fs::read(root.join(CRYSTAL_ITEM_COLLISION))?),
        "eb1df914bdb45a89332448c6bb969d8a3b06bfc419d930599b09bb4754d6fff7"
    );
    let (successors, mut actual): (Vec<_>, Vec<_>) = files.into_iter().partition(|locator| {
        SUCCESSOR_TREE_MARKERS.contains(&locator.as_str()) || is_successor_shard(locator)
    });
    let mut markers: Vec<_> = successors
        .into_iter()
        .filter(|locator| SUCCESSOR_TREE_MARKERS.contains(&locator.as_str()))
        .collect();
    for (directory, prefix) in WORLD_CATALOGUE_SHARDS {
        assert!(
            files_seen
                .iter()
                .any(|locator| locator.starts_with(&format!("{directory}{prefix}"))),
            "{directory} catalogue is populated"
        );
    }
    markers.sort();
    actual.sort();
    assert_eq!(markers, SUCCESSOR_TREE_MARKERS);
    assert_eq!(
        actual,
        DOCUMENTS
            .iter()
            .map(|(locator, _, _)| (*locator).to_owned())
            .collect::<Vec<_>>()
    );

    let forbidden_keys = [
        "\"runtime_id\"",
        "\"runtime_ids\"",
        "\"wire_id\"",
        "\"wire_ids\"",
        "\"client_id\"",
        "\"client_ids\"",
        "\"legacy_id\"",
        "\"crystal_id\"",
    ];
    for (locator, byte_length, sha256) in DOCUMENTS {
        let bytes = fs::read(root.join(locator)).expect("read canonical package document");
        assert_eq!(bytes.len(), byte_length, "{locator}");
        assert_eq!(world_project_sha256(&bytes), sha256, "{locator}");
        let text = std::str::from_utf8(&bytes).expect("canonical JSON is UTF-8");
        for forbidden in forbidden_keys {
            assert!(!text.contains(forbidden), "{locator}: {forbidden}");
        }
    }
    assert_eq!(tree_digest(&root), TREE_SHA256);
    Ok(())
}

#[test]
fn bed_promotion_is_idempotent_on_the_committed_world() {
    let root = project_root();
    let mut draft = capture_world_project(
        root.parent().expect("package has content parent"),
        OsStr::new("world"),
        filesystem_limits(),
    )
    .expect("capture tracked canonical package")
    .migrate_to_v2();
    let before = CanonicalProjectDocuments::from_v2_draft(draft.clone(), limits())
        .expect("committed world documents");
    item_bed_promotion::apply_item_bed_promotion_v1(&mut draft)
        .expect("bed promotion re-applies to promoted world");
    let after = CanonicalProjectDocuments::from_v2_draft(draft, limits())
        .expect("re-promoted world documents");
    assert!(
        before == after,
        "re-applying the bed promotion changed the committed world"
    );
}

#[test]
fn repository_package_recaptures_and_rewrites_without_identity_or_layer_drift() {
    let root = project_root();
    let project = capture_world_project(
        root.parent().expect("package has content parent"),
        OsStr::new("world"),
        filesystem_limits(),
    )
    .expect("capture tracked canonical package");
    assert_eq!(
        project.project_revision(),
        "cyclopedia-creatures-crystal-201189f-r1"
    );
    // Both Crystal admissions preserve the historical cohort.
    assert_eq!(project.imports().len(), 42);
    let legacy_imports: Vec<_> = project
        .imports()
        .iter()
        .filter(|b| {
            !b.batch_id.starts_with("monster-full-mechanics-")
                && b.batch_id != "cyclopedia-creatures-crystal-201189f-r1"
                && b.batch_id != "g4-item-forge289-br-r1"
                && b.batch_id != CTGAP_CREATURE_BATCH
                && b.batch_id != "g4-item-fx-audio295-raw-evidence-r1"
                && b.batch_id != "official-creature-balance-8918-8935-9024-9039"
                && b.batch_id != "item-drown-protection-5460-13995"
                && b.batch_id != "item-market-crystal-parity-201189f"
                && b.batch_id != "item-client-market-mint-2dfa943b"
                && b.batch_id != "seasonal-cake-creature-crystal-201189f-r1"
                && b.batch_id != "questpc7-thaian-wiki-chosen-r1"
                && b.batch_id != "crystal-spawn-creatures-201189f-r1"
                && b.batch_id != "creature-parity-crystal-201189f-r1"
                && b.batch_id != "crystal-spawn-delta-creatures-201189f8-r1"
        })
        .collect();
    assert_eq!(legacy_imports.len(), 25);
    let raw = project
        .imports()
        .iter()
        .find(|b| b.batch_id == "g4-item-fx-audio295-raw-evidence-r1")
        .expect("raw evidence batch");
    assert!(raw.candidates.is_empty());
    assert_eq!(raw.reimport_states.len(), 296);
    let sealed_raw: ImportBatch = serde_json::from_slice(include_bytes!(
        "../../../imports/ots-source-evidence/item-fx-audio295/import-batch.json"
    ))
    .expect("sealed raw evidence");
    assert_eq!(raw, &sealed_raw);
    assert_eq!(
        project
            .imports()
            .iter()
            .map(|b| b.reimport_states.len())
            .sum::<usize>(),
        ENCOUNTERS + 296
    );
    let import_for = |batch: &str| {
        project
            .imports()
            .iter()
            .find(|i| i.batch_id == batch)
            .expect("exact import batch")
    };
    let crystal = import_for("crystal-spawn-delta-creatures-201189f8-r1");
    assert_eq!(crystal.source_repository, "zimbadev/crystalserver");
    assert_eq!(
        crystal.source_revision,
        "crystal-spawn-creatures:201189f871d23597b82caf88fd611454a2ddefb8"
    );
    assert_eq!(crystal.importer, "OTERYN_CRYSTAL_SPAWN_CREATURES/v1");
    assert!(crystal.candidates.is_empty());
    assert!(crystal.reimport_states.is_empty());
    let thaian = import_for("questpc7-thaian-wiki-chosen-r1");
    assert_eq!(thaian.source_repository, "tibiawiki.com.br");
    assert_eq!(
        thaian.source_revision,
        "questpc7-thaian-wiki-445240-chosen-r1"
    );
    assert_eq!(thaian.importer, "OTERYN_QUESTPC7_THAIAN_AUTHORING/v1");
    assert_eq!(thaian.mapper, "OTERYN_CREATURE_ADMISSION_STAGE/v1");
    assert_eq!(thaian.mapper_revision, "creature-admission-r1");
    for (actual, source) in [
        (
            &thaian.source_artifact_sha256,
            include_bytes!(
                "../../../tools/content-schema/quest-authoring/questpc7-thaian-authoring.json"
            )
            .as_slice(),
        ),
        (
            &thaian.mapper_sha256,
            include_bytes!("../../../tools/content-migration/creature_admission_stage.py")
                .as_slice(),
        ),
    ] {
        let expected = Sha256::digest(source)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(actual, &expected);
    }
    assert!(thaian.candidates.is_empty());
    assert!(thaian.reimport_states.is_empty());
    let thaian = import_for("questpc7-thaian-wiki-chosen-r1");
    assert_eq!(thaian.source_repository, "tibiawiki.com.br");
    assert_eq!(
        thaian.source_revision,
        "questpc7-thaian-wiki-445240-chosen-r1"
    );
    assert_eq!(
        thaian.source_artifact_sha256,
        "8add67b2bc718ad04f4e6ebbeceabf4ed375d48d38f80f530a68e1bd3356799a"
    );
    assert_eq!(
        thaian.source_generation_profile,
        "OTERYN_QUESTPC7_THAIAN_AUTHORING/v1"
    );
    assert_eq!(thaian.importer, "OTERYN_QUESTPC7_THAIAN_AUTHORING/v1");
    assert_eq!(thaian.mapper, "OTERYN_CREATURE_ADMISSION_STAGE/v1");
    assert_eq!(thaian.mapper_revision, "creature-admission-r1");
    assert!(thaian.candidates.is_empty());
    assert!(thaian.reimport_states.is_empty());
    let raid_spawn = import_for("crystal-spawn-creatures-201189f-r1");
    assert_eq!(raid_spawn.source_repository, "zimbadev/crystalserver");
    assert_eq!(
        raid_spawn.source_revision,
        "crystal-raid-spawn-creatures:201189f871d23597b82caf88fd611454a2ddefb8"
    );
    let crystal_bytes =
        include_bytes!("../../../imports/crystalserver/spawn-delta-creatures-201189f.json");
    assert_eq!(
        raid_spawn.source_artifact_sha256,
        Sha256::digest(crystal_bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let provenance = import_for("cw2-b1-full-item-family-registry-r1");
    assert_eq!(provenance.batch_id, "cw2-b1-full-item-family-registry-r1");
    assert_eq!(provenance.source_repository, "zimbadev/crystalserver");
    assert_eq!(
        provenance.source_revision,
        "ff7ede593c69d4c658b382c97443e8155926924a"
    );
    assert_eq!(
        provenance.source_artifact_sha256,
        "7836c78cad130a5c404f648e76e0823f53ae6a34c6952b9b88c8bed2e50d96a7"
    );
    assert!(provenance.candidates.is_empty());
    assert!(provenance.reimport_states.is_empty());
    // ITEM-ADD-1: the donor identity epoch 2 batch, from its pinned donor items.xml.
    let donor_provenance = import_for("cw2-b1-donor-identity-epoch-2-r1");
    assert_eq!(
        donor_provenance.batch_id,
        "cw2-b1-donor-identity-epoch-2-r1"
    );
    assert_eq!(donor_provenance.source_repository, "zimbadev/crystalserver");
    assert_eq!(
        donor_provenance.source_revision,
        CW2_B1_DONOR_EPOCH2_SOURCE_REVISION
    );
    assert_eq!(
        donor_provenance.source_artifact_sha256,
        CW2_B1_DONOR_EPOCH2_ITEMS_XML_SHA256
    );
    assert_eq!(
        donor_provenance.mapper_sha256,
        CW2_B1_DONOR_EPOCH2_CROSSWALK_SHA256
    );
    assert!(donor_provenance.candidates.is_empty());
    assert!(donor_provenance.reimport_states.is_empty());
    let creature_import = import_for("g4-creature-canary-wave-a-r1");
    assert_eq!(creature_import.batch_id, "g4-creature-canary-wave-a-r1");
    assert_eq!(creature_import.source_repository, "opentibiabr/canary");
    assert_eq!(
        creature_import.source_revision,
        "47dfd51f45280a59a1d3e50ba7edd573d7234446"
    );
    assert!(creature_import.candidates.is_empty());
    // E5: each admitted encounter keeps its manifest digest as an unchanged reimport baseline.
    assert_eq!(creature_import.reimport_states.len(), 104);
    assert!(creature_import.reimport_states.iter().all(|state| {
        state.stable_identity.starts_with("oteryn:encounter.")
            && state.field_path == "encounter_manifest_sha256"
            && matches!(&state.baseline, Some(CandidateValue::Text(digest)) if digest.len() == 64)
            && state.upstream == state.baseline
            && state.local == state.baseline
            && state.decision == ReimportDecision::Unchanged
    }));
    let creature_crystal_import = import_for("g4-creature-crystal-1530-r1");
    assert_eq!(
        creature_crystal_import.batch_id,
        "g4-creature-crystal-1530-r1"
    );
    assert_eq!(
        creature_crystal_import.source_repository,
        "zimbadev/crystalserver"
    );
    assert_eq!(
        creature_crystal_import.source_revision,
        "crystalserver-creature-1530:00ce02a57ca5a12e48f32a3476e37471167e4c3f"
    );
    assert!(creature_crystal_import.candidates.is_empty());
    assert_eq!(creature_crystal_import.reimport_states.len(), 4);
    assert!(creature_crystal_import.reimport_states.iter().all(|state| {
        state
            .stable_identity
            .starts_with("oteryn:encounter.crystal_")
            && state.field_path == "encounter_manifest_sha256"
            && matches!(&state.baseline, Some(CandidateValue::Text(digest)) if digest.len() == 64)
            && state.upstream == state.baseline
            && state.local == state.baseline
            && state.decision == ReimportDecision::Unchanged
    }));
    let wiki = import_for("g4-item-exact-165-tibiawiki-r1");
    assert_eq!(wiki.batch_id, "g4-item-exact-165-tibiawiki-r1");
    assert_eq!(
        wiki.source_artifact_sha256,
        "583a0b0080f3e08633c8d6cde11d9fd073b47088d84774bfdf851382569dd675"
    );
    assert!(wiki.candidates.is_empty());
    let wave1_import = import_for("g4-item-wave1-tibiawiki-r1");
    assert_eq!(wave1_import.batch_id, "g4-item-wave1-tibiawiki-r1");
    assert_eq!(
        wave1_import.source_artifact_sha256,
        "5d8b84eee85e226e99d516beb7b40b8dc201c923e9b63b5ef18313085c3cbdf5"
    );
    assert_eq!(
        wave1_import.source_revision,
        "tibiawiki-item-wave1-snapshot:5d8b84eee85e226e99d516beb7b40b8dc201c923e9b63b5ef18313085c3cbdf5"
    );
    assert!(wave1_import.candidates.is_empty());
    let mount_import = import_for("g4-mount-252-tibiawiki-r1");
    assert_eq!(mount_import.batch_id, "g4-mount-252-tibiawiki-r1");
    assert_eq!(
        mount_import.source_revision,
        "tibiawiki-nonitem-g1-snapshot:0b7caf98940305a91c5384dfb828c0afcf016f087f71572ec71d7c936c6387df"
    );
    assert_eq!(
        mount_import.source_artifact_sha256,
        "f47dbe5832e7b1accd652852303d638a4f19367bab3951f260cc39a0d93b7713"
    );
    assert!(mount_import.candidates.is_empty());
    assert!(mount_import.reimport_states.is_empty());

    let v2 = project.v2().expect("WorldProject/v2 state");
    assert_eq!(
        v2.declarations.len(),
        385 + NPC_DECLARATIONS + ENCOUNTERS + ENCYCLOPEDIA_DOCUMENTS
    );
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(declaration, ProjectV2Declaration::Document { .. }))
            .count(),
        ENCYCLOPEDIA_DOCUMENTS
    );
    assert_eq!(
        v2.authoring_profiles
            .iter()
            .filter(|profile| matches!(
                &profile.data,
                ProjectV2AuthoringProfileData::Creature(creature)
                    if creature.details.as_ref().is_some_and(|details| details.encyclopedia_document.is_some())
            ))
            .count(),
        ENCYCLOPEDIA_DOCUMENTS
    );
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(declaration, ProjectV2Declaration::Encounter { .. }))
            .count(),
        ENCOUNTERS
    );
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(declaration, ProjectV2Declaration::Npc { .. }))
            .count(),
        NPCS
    );
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(declaration, ProjectV2Declaration::Outfit { .. }))
            .count(),
        133
    );
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(declaration, ProjectV2Declaration::Dialogue { .. }))
            .count(),
        NPC_DIALOGUES
    );
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(
                declaration,
                ProjectV2Declaration::Npc {
                    dialogue: Some(_),
                    ..
                }
            ))
            .count(),
        NPC_DIALOGUES
    );
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(declaration, ProjectV2Declaration::Mount { .. }))
            .count(),
        252
    );
    let provisional_packet: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-npc-bulk-first45/native-additions.json"
    ))
    .expect("provisional packet");
    let remaining_packet: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-npc-bulk-remaining88/native-additions.json"
    ))
    .expect("remaining provisional packet");
    let provisional_dialogues = provisional_packet["native_additions"]["declarations"]
        .as_array()
        .expect("closed declarations")
        .iter()
        .chain(
            remaining_packet["native_additions"]["declarations"]
                .as_array()
                .expect("remaining declarations")
                .iter(),
        )
        .filter(|row| row["kind"] == "Dialogue")
        .map(|row| row["identity"]["key"].as_str().expect("dialogue key"))
        .collect::<BTreeSet<_>>();
    assert_eq!(provisional_dialogues.len(), 133);
    let enrichment: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-npc-enrichment-r21/native-enrichment.json"
    ))
    .expect("closed enrichment packet");
    let mut expected_provisional_dialogues = provisional_packet["native_additions"]["declarations"]
        .as_array()
        .expect("closed enrichment value")
        .iter()
        .chain(
            remaining_packet["native_additions"]["declarations"]
                .as_array()
                .expect("closed enrichment value"),
        )
        .filter(|r| r["kind"] == "Dialogue")
        .map(|r| {
            (
                r["identity"]["key"].as_str().expect("enrichment actor key"),
                r.clone(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let followup: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-npc-enrichment-r22/native-enrichment.json"
    ))
    .expect("closed followup packet");
    let finish: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-npc-enrichment-r23/native-enrichment.json"
    ))
    .expect("closed finish packet");
    let source_upgrade: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-npc-enrichment-r24/native-enrichment.json"
    ))
    .expect("closed source upgrade packet");
    let quest_upgrade: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-npc-enrichment-r28/native-enrichment.json"
    ))
    .expect("closed quest-dialogue upgrade packet");
    for packet in [
        &enrichment,
        &followup,
        &finish,
        &source_upgrade,
        &quest_upgrade,
    ] {
        for repair in packet["repairs"]
            .as_array()
            .expect("closed enrichment array")
        {
            if repair["after"]["kind"] == "Dialogue" {
                let key = repair["before"]["identity"]["key"]
                    .as_str()
                    .expect("enrichment actor key");
                assert_eq!(
                    expected_provisional_dialogues.get(key),
                    Some(&repair["before"])
                );
                expected_provisional_dialogues.insert(key, repair["after"].clone());
            }
        }
    }
    assert_eq!(expected_provisional_dialogues.len(), 133);
    let regional: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../content/dialogues/regional.authoring.json"
    ))
    .expect("regional Crystal dialogue packet");
    let repository = regional["repository"].as_str().expect("donor repository");
    let revision = regional["revision"].as_str().expect("donor revision");
    let regional_path = "oteryn:source.npc.regional_dialogue";
    let mut regional_fields = std::collections::BTreeMap::new();
    for (npc, row) in regional["npcs"].as_object().expect("dialogue overlays") {
        let key = format!("oteryn:dialogue.npc.{npc}");
        let source = row["source"].as_str().expect("donor script");
        let digest = row["sha256"].as_str().expect("donor script digest");
        let field = serde_json::json!({
            "field_path": regional_path,
            "value": {
                "type": "Text",
                "value": format!("{repository}@{revision}:data-global/npc/{source} (sha256 {digest})"),
            },
        });
        if let Some(expected) = expected_provisional_dialogues.get_mut(key.as_str()) {
            for (event, lines) in row["fields"].as_object().expect("focus message overlays") {
                assert!(
                    expected
                        .get(event)
                        .is_none_or(|prior| prior == &serde_json::json!([]))
                );
                expected[event] = lines.clone();
            }
            let keywords = row["keywords"].as_array().expect("keyword overlays");
            if !keywords.is_empty() {
                expected
                    .as_object_mut()
                    .expect("Dialogue declaration")
                    .entry("keywords")
                    .or_insert_with(|| serde_json::json!([]))
                    .as_array_mut()
                    .expect("Dialogue keywords")
                    .extend(keywords.iter().cloned());
            }
            expected["fields"]
                .as_array_mut()
                .expect("Dialogue source fields")
                .push(field.clone());
        }
        regional_fields.insert(key, field);
    }
    let bank_packet_bytes = include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261015-npc-bank-services/native-bank-admission.json"
    );
    assert_eq!(
        world_project_sha256(bank_packet_bytes),
        "228797d08e37486f5021e1e97090959681de89c9b6d3a9a464825423efdbe204"
    );
    let bank_packet: serde_json::Value =
        serde_json::from_slice(bank_packet_bytes).expect("closed source-qualified Bank packet");
    assert_eq!(
        v2.declarations
            .iter()
            .filter(|declaration| matches!(
                declaration,
                ProjectV2Declaration::Service { bank: true, .. }
            ))
            .count(),
        2
    );

    let standard_bank = ProjectV2Declaration::Service {
        identity: ProjectV2Identity {
            key: "oteryn:service.bank.standard".into(),
            revision: "definition-r1".into(),
        },
        bank: true,
        fields: vec![],
        offers: vec![],
        recipes: vec![],
        routes: vec![],
    };
    let standard_reference = ProjectV2DefinitionRef {
        family: ProjectV2Family::Service,
        key: "oteryn:service.bank.standard".into(),
        revision: "definition-r1".into(),
    };
    let s10: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../../content/npcs/s10-nonquest.json"))
            .expect("pinned S10 source bindings");
    let expected_bankers = s10["bankers"]
        .as_array()
        .expect("source bankers")
        .iter()
        .map(|row| row["key"].as_str().expect("source NPC key"))
        .collect::<BTreeSet<_>>();
    assert_eq!(expected_bankers.len(), 27);
    assert!(!expected_bankers.contains("oteryn:npc.plunderpurse"));
    let actual_bankers = v2
        .declarations
        .iter()
        .filter_map(|declaration| {
            let ProjectV2Declaration::Npc {
                identity, services, ..
            } = declaration
            else {
                return None;
            };
            let count = services
                .iter()
                .filter(|reference| *reference == &standard_reference)
                .count();
            if count == 0 {
                return None;
            }
            assert_eq!(count, 1, "duplicate standard Bank reference");
            Some(identity.key.as_str())
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(actual_bankers, expected_bankers);

    assert!(v2.declarations.iter().all(|declaration| {
        match declaration {
            ProjectV2Declaration::Outfit {
                presentations,
                premium: None,
                acquisition_interactions,
                fields,
                ..
            } => {
                presentations.is_empty() && acquisition_interactions.is_empty() && fields.is_empty()
            }
            ProjectV2Declaration::Mount {
                presentation: None,
                speed_bonus: None,
                premium: None,
                taming_item: None,
                acquisition_interactions,
                fields,
                ..
            } => acquisition_interactions.is_empty() && fields.is_empty(),
            ProjectV2Declaration::Npc {
                identity,
                presentation,
                behavior,
                dialogue,
                ..
            } => {
                if matches!(
                    identity.key.as_str(),
                    "oteryn:npc.arden_cole" | "oteryn:npc.mira_sedge" | "oteryn:npc.zella_fenwick"
                ) {
                    behavior.is_none()
                        && presentation.as_ref().is_some_and(|reference| {
                            reference.family == ProjectV2Family::Presentation
                        })
                        && dialogue
                            .as_ref()
                            .is_some_and(|reference| reference.family == ProjectV2Family::Dialogue)
                } else {
                    behavior.is_some()
                        && (presentation.is_some()
                            || matches!(
                                identity.key.as_str(),
                                "oteryn:npc.hagor" | "oteryn:npc.a_sleeping_dragon"
                            ))
                }
            }
            ProjectV2Declaration::Dialogue {
                identity, fields, ..
            } => {
                if provisional_dialogues.contains(identity.key.as_str()) {
                    serde_json::to_value(declaration).ok().as_ref()
                        == expected_provisional_dialogues.get(identity.key.as_str())
                } else {
                    let mut regional = fields
                        .iter()
                        .filter(|field| field.field_path == regional_path);
                    regional
                        .next()
                        .and_then(|field| serde_json::to_value(field).ok())
                        .as_ref()
                        == regional_fields.get(&identity.key)
                        && regional.next().is_none()
                        && fields.iter().all(|field| {
                            field.field_path == "oteryn:source.npc.static_speech_corrections"
                                || field.field_path == regional_path
                        })
                }
            }
            ProjectV2Declaration::Service {
                bank,
                recipes,
                fields,
                ..
            } => {
                if *bank {
                    // Preserve Paulie's exact closed packet; the new standard row is also exact.
                    declaration == &standard_bank
                        || serde_json::to_value(declaration).ok().as_ref()
                            == bank_packet.get("service")
                } else {
                    recipes.is_empty()
                        && fields
                            .iter()
                            .all(|field| field.field_path.starts_with("oteryn:source.npc."))
                }
            }
            ProjectV2Declaration::Encounter { fields, .. } => fields.is_empty(),
            ProjectV2Declaration::Document {
                identity,
                document_type: ProjectV2DocumentType::Report,
                title: Some(title),
                author: Some(author),
                language: Some(language),
                content,
                fields,
            } => {
                identity
                    .key
                    .starts_with("oteryn:document/monster-encyclopedia/")
                    && !title.is_empty()
                    && author == "TibiaWiki BR contributors"
                    && language == "pt-BR"
                    && !content.is_empty()
                    && content.iter().all(|paragraph| !paragraph.is_empty())
                    && fields.is_empty()
            }
            _ => false,
        }
    }));
    let encyclopedia_keys = v2
        .declarations
        .iter()
        .filter_map(|declaration| match declaration {
            ProjectV2Declaration::Document { identity, .. } => Some(identity.key.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    let creature_encyclopedia_keys = v2
        .authoring_profiles
        .iter()
        .filter_map(|profile| match &profile.data {
            ProjectV2AuthoringProfileData::Creature(creature) => creature
                .details
                .as_ref()
                .and_then(|details| details.encyclopedia_document.as_ref())
                .map(|document| document.key.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(encyclopedia_keys.len(), ENCYCLOPEDIA_DOCUMENTS);
    assert_eq!(creature_encyclopedia_keys, encyclopedia_keys);
    let default8_packet: serde_json::Value = serde_json::from_slice(
        item_stack_default_successor8_promotion::ITEM_STACK_DEFAULT_SUCCESSOR8_PACKET,
    )
    .expect("sealed eight successor defaults");
    assert_eq!(
        Sha256::digest(
            item_stack_default_successor8_promotion::ITEM_STACK_DEFAULT_SUCCESSOR8_PACKET
        )
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>(),
        item_stack_default_successor8_promotion::ITEM_STACK_DEFAULT_SUCCESSOR8_PACKET_SHA256
    );
    let default8_rows = default8_packet["promotions"]
        .as_array()
        .expect("eight default rows");
    assert_eq!(default8_rows.len(), 8);
    let use_packet: serde_json::Value =
        serde_json::from_slice(item_use_observation_promotion::ITEM_USE_OBSERVATION_PACKET)
            .expect("sealed source-only use packet");
    assert_eq!(
        Sha256::digest(item_use_observation_promotion::ITEM_USE_OBSERVATION_PACKET)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        item_use_observation_promotion::ITEM_USE_OBSERVATION_PACKET_SHA256
    );
    let use_rows = use_packet["promotions"].as_array().expect("use rows");
    assert_eq!(use_rows.len(), 139);
    let use_keys: BTreeSet<_> = use_rows
        .iter()
        .map(|row| row["target"]["key"].as_str().expect("use key"))
        .collect();
    assert_eq!(use_keys.len(), 139);
    let weapon_packet: serde_json::Value =
        serde_json::from_slice(item_weapon_metadata_promotion::ITEM_WEAPON_METADATA_PACKET)
            .expect("sealed closed103 weapon source packet");
    assert_eq!(
        Sha256::digest(item_weapon_metadata_promotion::ITEM_WEAPON_METADATA_PACKET)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        item_weapon_metadata_promotion::ITEM_WEAPON_METADATA_PACKET_SHA256
    );
    let weapon_rows = weapon_packet["promotions"].as_array().expect("weapon rows");
    assert_eq!(weapon_rows.len(), 103);
    let weapon_keys: BTreeSet<_> = weapon_rows
        .iter()
        .map(|row| row["target"]["key"].as_str().expect("weapon key"))
        .collect();
    assert_eq!(weapon_keys.len(), 103);
    let receipt_bytes = include_bytes!(
        "../../../docs/agents/evidence/OTV2-20261002-item-weapon-metadata-source-qualification-v2.json"
    );
    assert_eq!(
        Sha256::digest(receipt_bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        weapon_packet["sources"]["proof_sha256"]
            .as_str()
            .expect("proof SHA")
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(receipt_bytes).expect("current parent receipt");
    let parent_rows = receipt["current_parent_receipt"]["parent_authoring"]
        .as_array()
        .expect("parent owners");
    let parent_keys: BTreeSet<_> = parent_rows
        .iter()
        .map(|row| row["item"]["key"].as_str().expect("parent key"))
        .collect();
    assert_eq!(parent_keys.len(), 316);
    let weapon_new_keys: BTreeSet<_> = weapon_keys.difference(&parent_keys).copied().collect();
    assert_eq!(weapon_new_keys.len(), 95);
    let forge289_packet: serde_json::Value = serde_json::from_slice(
        oteryn_gameplay_content_promotion::content::item_forge289_promotion::ITEM_FORGE289_PACKET,
    )
    .expect("sealed new Forge source data");
    assert_eq!(
        Sha256::digest(oteryn_gameplay_content_promotion::content::item_forge289_promotion::ITEM_FORGE289_PACKET)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        oteryn_gameplay_content_promotion::content::item_forge289_promotion::ITEM_FORGE289_PACKET_SHA256
    );
    let forge289_rows = forge289_packet["promotions"].as_array().expect("closed289");
    let forge289_keys: BTreeSet<_> = forge289_rows
        .iter()
        .map(|r| r["item"]["key"].as_str().expect("full target"))
        .collect();
    assert_eq!(forge289_rows.len(), 289);
    assert_eq!(forge289_keys.len(), 289);
    let old411: BTreeSet<_> = parent_keys.union(&weapon_keys).copied().collect();
    assert_eq!(old411.len(), 411);
    assert!(old411.is_disjoint(&forge289_keys));
    let expected_keys: BTreeSet<_> = old411.union(&forge289_keys).copied().collect();
    assert_eq!(v2.item_authoring.len(), 700);
    assert_eq!(
        v2.item_authoring
            .iter()
            .map(|o| o.item.key.as_str())
            .collect::<BTreeSet<_>>(),
        expected_keys
    );
    assert_eq!(
        weapon_rows
            .iter()
            .filter(|r| r["facts"]["weapon_attack_modifier_points"].is_number())
            .count(),
        78
    );
    assert_eq!(
        weapon_rows
            .iter()
            .filter(|r| r["facts"]["weapon_absolute_hit_chance_percent"].is_object())
            .count(),
        25
    );
    for owner in &v2.item_authoring {
        let mut stripped = serde_json::to_value(owner).expect("full source owner");
        let mut actual = serde_json::Map::new();
        for property in [
            "weapon_attack_modifier_points",
            "weapon_absolute_hit_chance_percent",
        ] {
            if let Some(value) = stripped
                .as_object_mut()
                .expect("owner object")
                .remove(property)
            {
                actual.insert(property.into(), value);
            }
        }
        if let Some(row) = weapon_rows
            .iter()
            .find(|row| row["target"]["key"] == owner.item.key)
        {
            assert_eq!(
                serde_json::to_value(&owner.item).expect("full target"),
                row["target"]
            );
            assert_eq!(serde_json::Value::Object(actual), row["facts"]);
        } else {
            assert!(
                actual.is_empty(),
                "unexpected intrinsic weapon source property"
            );
        }
        if let Some(row) = forge289_rows
            .iter()
            .find(|r| r["item"]["key"] == owner.item.key)
        {
            assert_eq!(
                serde_json::to_value(&owner.item).expect("new full target"),
                row["item"]
            );
            assert_eq!(
                stripped.as_object_mut().expect("owner").remove("forge"),
                Some(row["forge"].clone())
            );
        }
        let expected = parent_rows
            .iter()
            .find(|row| row["item"]["key"] == owner.item.key)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({"item":owner.item}));
        assert_eq!(stripped, expected, "parent owner siblings changed");
    }
    let forge_packet: serde_json::Value =
        serde_json::from_slice(item_forge3332_promotion::ITEM_FORGE3332_PACKET)
            .expect("sealed Forge singleton");
    assert_eq!(
        Sha256::digest(item_forge3332_promotion::ITEM_FORGE3332_PACKET)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        item_forge3332_promotion::ITEM_FORGE3332_PACKET_SHA256
    );
    let forge_owner = v2
        .item_authoring
        .iter()
        .find(|owner| owner.item.key == "oteryn:item.tibia.i3332")
        .expect("Forge singleton owner");
    assert_eq!(
        serde_json::to_value(forge_owner).expect("complete Forge owner"),
        forge_packet["promotion"]
    );
    assert!(!use_keys.contains(forge_owner.item.key.as_str()));
    assert!(
        v2.item_authoring
            .iter()
            .filter(|entry| entry.required_magic_level.is_none()
                && !use_keys.contains(entry.item.key.as_str())
                && entry.item.key != forge_owner.item.key
                && !weapon_new_keys.contains(entry.item.key.as_str())
                && !forge289_keys.contains(entry.item.key.as_str()))
            .all(|entry| {
                entry.item.family == ProjectV2Family::Item
                    && entry
                        .taxonomy
                        .as_ref()
                        .is_some_and(|taxonomy| !taxonomy.primary.is_empty())
                    && entry
                        .forge
                        .is_none_or(|forge| forge.classification > 0 && forge.max_tier > 0)
                    && entry.proficiency.is_none()
                    && entry.augments.is_empty()
                    && entry.consumable.is_none()
            })
    );
    assert_eq!(
        v2.item_authoring
            .iter()
            .filter(|entry| entry.forge.is_some())
            .count(),
        436
    );
    let hit_magic: serde_json::Value =
        serde_json::from_slice(item_hit_magic_promotion::ITEM_HIT_MAGIC_PACKET)
            .expect("sealed hit/ML packet");
    let hit_magic_rows = hit_magic["promotions"].as_array().expect("hit/ML rows");
    assert_eq!(hit_magic_rows.len(), 67);
    for row in hit_magic_rows
        .iter()
        .filter(|r| r["facts"]["required_magic_level"].is_number())
    {
        let owner = v2
            .item_authoring
            .iter()
            .find(|o| o.item.key == row["target"]["key"].as_str().expect("ML key"))
            .expect("ML owner");
        assert_eq!(
            owner.required_magic_level.map(u64::from),
            row["facts"]["required_magic_level"].as_u64()
        );
        assert!(owner.taxonomy.is_none() && owner.forge.is_none() && owner.presentation.is_none());
    }
    let mut use_overlap = 0;
    for row in use_rows {
        let owner = v2
            .item_authoring
            .iter()
            .find(|owner| owner.item.key == row["target"]["key"].as_str().expect("use key"))
            .expect("use owner");
        let mut expected =
            serde_json::json!({"item": row["target"], "use_observation": row["facts"]});
        if let Some(magic) = hit_magic_rows.iter().find(|magic| {
            magic["target"] == row["target"] && magic["facts"]["required_magic_level"].is_number()
        }) {
            expected["required_magic_level"] = magic["facts"]["required_magic_level"].clone();
            use_overlap += 1;
        }
        assert_eq!(
            serde_json::to_value(owner).expect("full use owner"),
            expected
        );
    }
    assert_eq!(use_overlap, 27);
    assert_eq!(
        v2.item_authoring
            .iter()
            .filter(|owner| owner.use_observation.is_some())
            .count(),
        139
    );
    assert_eq!(
        v2.item_authoring
            .iter()
            .filter(|o| o.required_magic_level == Some(0))
            .count(),
        9
    );
    assert_eq!(v2.authoring_profiles.len(), CREATURE_PROFILES + NPC_RECORDS);
    assert!(v2.authoring_profiles.iter().all(|profile| matches!(
        profile.target.family,
        ProjectV2Family::Creature
            | ProjectV2Family::Presentation
            | ProjectV2Family::Behavior
            | ProjectV2Family::Loot
            | ProjectV2Family::Ability
            | ProjectV2Family::Effect
            | ProjectV2Family::Formula
            | ProjectV2Family::Encounter
    )));
    assert_eq!(
        v2.authoring_profiles
            .iter()
            .filter(|profile| profile.target.family == ProjectV2Family::Encounter)
            .count(),
        ENCOUNTERS
    );
    assert!(v2.worlds.is_empty());
    assert!(v2.placements.is_empty());
    assert!(v2.appearance_bindings.is_empty());
    assert!(v2.assets.is_empty());
    assert_eq!(v2.sources.len(), 36);
    let source_for = |batch: &str| {
        v2.sources
            .iter()
            .find(|s| s.import_batch_id == batch)
            .expect("exact source batch")
    };
    assert_eq!(
        source_for("g4-creature-canary-wave-a-r1").key,
        "oteryn:source.canary"
    );
    assert_eq!(
        source_for("g4-creature-canary-wave-a-r1").import_batch_id,
        creature_import.batch_id
    );
    assert_eq!(
        source_for("g4-creature-canary-wave-a-r1").revision,
        creature_import.source_revision
    );
    assert_eq!(
        source_for("g4-creature-canary-wave-a-r1").sha256,
        creature_import.source_artifact_sha256
    );
    assert_eq!(
        source_for("g4-creature-canary-wave-a-r1").evidence,
        ProjectV2EvidenceClass::OtsHypothesisOnly
    );
    // The creature Crystal batch has its own source revision, which keeps the commit.
    assert_eq!(
        source_for("g4-creature-crystal-1530-r1").key,
        "oteryn:source.crystalserver"
    );
    assert_eq!(
        source_for("g4-creature-crystal-1530-r1").import_batch_id,
        creature_crystal_import.batch_id
    );
    assert_eq!(
        source_for("g4-creature-crystal-1530-r1").revision,
        "crystalserver-creature-1530:00ce02a57ca5a12e48f32a3476e37471167e4c3f"
    );
    assert_eq!(
        source_for("g4-creature-crystal-1530-r1").revision,
        creature_crystal_import.source_revision
    );
    assert_eq!(
        source_for("g4-creature-crystal-1530-r1").sha256,
        creature_crystal_import.source_artifact_sha256
    );
    assert_eq!(
        source_for("g4-creature-crystal-1530-r1").evidence,
        ProjectV2EvidenceClass::OtsHypothesisOnly
    );
    assert_eq!(
        source_for("cw2-b1-full-item-family-registry-r1").key,
        "oteryn:source.crystalserver"
    );
    assert_eq!(
        source_for("cw2-b1-full-item-family-registry-r1").import_batch_id,
        provenance.batch_id
    );
    assert_eq!(
        source_for("cw2-b1-full-item-family-registry-r1").revision,
        provenance.source_revision
    );
    assert_eq!(
        source_for("cw2-b1-full-item-family-registry-r1").sha256,
        provenance.source_artifact_sha256
    );
    assert_eq!(
        source_for("cw2-b1-full-item-family-registry-r1").evidence,
        ProjectV2EvidenceClass::OtsHypothesisOnly
    );
    assert_eq!(
        source_for("g4-item-exact-165-tibiawiki-r1").key,
        "oteryn:source.tibiawiki"
    );
    assert_eq!(
        source_for("g4-item-exact-165-tibiawiki-r1").import_batch_id,
        wiki.batch_id
    );
    assert_eq!(
        source_for("g4-item-exact-165-tibiawiki-r1").revision,
        wiki.source_revision
    );
    assert_eq!(
        source_for("g4-item-exact-165-tibiawiki-r1").sha256,
        wiki.source_artifact_sha256
    );
    assert_eq!(
        source_for("g4-item-exact-165-tibiawiki-r1").evidence,
        ProjectV2EvidenceClass::Derived
    );
    assert_eq!(
        source_for("g4-item-wave1-tibiawiki-r1").key,
        source_for("g4-item-exact-165-tibiawiki-r1").key
    );
    assert_eq!(
        source_for("g4-item-wave1-tibiawiki-r1").import_batch_id,
        wave1_import.batch_id
    );
    assert_eq!(
        source_for("g4-item-wave1-tibiawiki-r1").revision,
        wave1_import.source_revision
    );
    assert_eq!(
        source_for("g4-item-wave1-tibiawiki-r1").sha256,
        wave1_import.source_artifact_sha256
    );
    assert_eq!(
        source_for("g4-item-wave1-tibiawiki-r1").evidence,
        ProjectV2EvidenceClass::Derived
    );
    assert_eq!(
        source_for("g4-mount-252-tibiawiki-r1").key,
        source_for("g4-item-exact-165-tibiawiki-r1").key
    );
    assert_eq!(
        source_for("g4-mount-252-tibiawiki-r1").import_batch_id,
        mount_import.batch_id
    );
    assert_eq!(
        source_for("g4-mount-252-tibiawiki-r1").revision,
        mount_import.source_revision
    );
    assert_eq!(
        source_for("g4-mount-252-tibiawiki-r1").sha256,
        mount_import.source_artifact_sha256
    );
    assert_eq!(
        source_for("g4-mount-252-tibiawiki-r1").evidence,
        ProjectV2EvidenceClass::Derived
    );
    // D12: offer prices both wikis agree on also come from the committed TibiaWiki BR facts.
    let npc_br_import = import_for("g4-npc-prices-tibiawiki-br-r1");
    assert_eq!(npc_br_import.batch_id, "g4-npc-prices-tibiawiki-br-r1");
    assert_eq!(npc_br_import.source_repository, "tibiawiki.com.br");
    assert_eq!(
        npc_br_import.source_artifact_sha256,
        "0773232ddd356be273474be7b3aea645ed5dbbf93e5832a94d565ad9e579657a"
    );
    assert!(npc_br_import.candidates.is_empty());
    assert_eq!(
        source_for("g4-npc-prices-tibiawiki-br-r1").key,
        "oteryn:source.tibiawiki"
    );
    assert_eq!(
        source_for("g4-npc-prices-tibiawiki-br-r1").import_batch_id,
        npc_br_import.batch_id
    );
    assert_eq!(
        source_for("g4-npc-prices-tibiawiki-br-r1").revision,
        npc_br_import.source_revision
    );
    assert_eq!(
        source_for("g4-npc-prices-tibiawiki-br-r1").sha256,
        npc_br_import.source_artifact_sha256
    );
    assert_eq!(
        source_for("g4-npc-prices-tibiawiki-br-r1").evidence,
        ProjectV2EvidenceClass::Derived
    );
    // D14: NPC files Crystal added after its pinned revision come from the pinned summer-update commit.
    let npc_supplement_import = import_for("g4-npc-crystal-summer-supplement-r1");
    assert_eq!(
        npc_supplement_import.batch_id,
        "g4-npc-crystal-summer-supplement-r1"
    );
    assert_eq!(
        npc_supplement_import.source_repository,
        "zimbadev/crystalserver"
    );
    assert_eq!(
        npc_supplement_import.source_revision,
        "00ce02a57ca5a12e48f32a3476e37471167e4c3f"
    );
    assert!(npc_supplement_import.candidates.is_empty());
    assert_eq!(
        source_for("g4-npc-crystal-summer-supplement-r1").key,
        "oteryn:source.crystalserver"
    );
    assert_eq!(
        source_for("g4-npc-crystal-summer-supplement-r1").import_batch_id,
        npc_supplement_import.batch_id
    );
    assert_eq!(
        source_for("g4-npc-crystal-summer-supplement-r1").revision,
        npc_supplement_import.source_revision
    );
    assert_eq!(
        source_for("g4-npc-crystal-summer-supplement-r1").sha256,
        npc_supplement_import.source_artifact_sha256
    );
    // D13: offer prices two of three wikis agree on also come from the committed Tibiopedia facts.
    let npc_tibiopedia_import = import_for("g4-npc-prices-tibiopedia-r1");
    assert_eq!(
        npc_tibiopedia_import.batch_id,
        "g4-npc-prices-tibiopedia-r1"
    );
    assert_eq!(npc_tibiopedia_import.source_repository, "tibiopedia.pl");
    assert_eq!(
        npc_tibiopedia_import.source_generation_profile,
        "OTERYN_NPC_TIBIOPEDIA_FACTS/v1"
    );
    assert!(npc_tibiopedia_import.candidates.is_empty());
    let tibiopedia_source = v2
        .sources
        .iter()
        .find(|source| source.import_batch_id == npc_tibiopedia_import.batch_id)
        .expect("Tibiopedia import must have its own source binding");
    assert_eq!(tibiopedia_source.key, "oteryn:source.tibiawiki");
    assert_eq!(
        tibiopedia_source.import_batch_id,
        npc_tibiopedia_import.batch_id
    );
    assert_eq!(
        tibiopedia_source.revision,
        npc_tibiopedia_import.source_revision
    );
    assert_eq!(
        tibiopedia_source.sha256,
        npc_tibiopedia_import.source_artifact_sha256
    );
    assert_eq!(tibiopedia_source.evidence, ProjectV2EvidenceClass::Derived);
    let npc_import = import_for("g4-npc-wave-a-tibiawiki-r9");
    assert_eq!(npc_import.batch_id, "g4-npc-wave-a-tibiawiki-r9");
    assert!(npc_import.candidates.is_empty());
    assert_eq!(
        source_for("g4-npc-wave-a-tibiawiki-r9").key,
        source_for("g4-item-exact-165-tibiawiki-r1").key
    );
    assert_eq!(
        source_for("g4-npc-wave-a-tibiawiki-r9").import_batch_id,
        npc_import.batch_id
    );
    assert_eq!(
        source_for("g4-npc-wave-a-tibiawiki-r9").revision,
        npc_import.source_revision
    );
    assert_eq!(
        source_for("g4-npc-wave-a-tibiawiki-r9").evidence,
        ProjectV2EvidenceClass::Derived
    );
    // D44: creatures Tibia has at the target and Canary lacks, authored from TibiaWiki.
    let wiki_creature_import = import_for("g4-wiki-authored-creature-d44-r1");
    assert_eq!(
        wiki_creature_import.batch_id,
        "g4-wiki-authored-creature-d44-r1"
    );
    assert_eq!(wiki_creature_import.source_repository, "tibia.fandom.com");
    assert!(wiki_creature_import.candidates.is_empty());
    let wiki_creature_source = v2
        .sources
        .iter()
        .find(|source| source.import_batch_id == wiki_creature_import.batch_id)
        .expect("wiki creature import must have its own source binding");
    assert_eq!(wiki_creature_source.key, "oteryn:source.tibiawiki");
    assert_eq!(
        wiki_creature_source.import_batch_id,
        wiki_creature_import.batch_id
    );
    assert_eq!(
        wiki_creature_source.revision,
        wiki_creature_import.source_revision
    );
    assert_eq!(
        wiki_creature_source.evidence,
        ProjectV2EvidenceClass::Derived
    );
    let ctgap_import = import_for(CTGAP_CREATURE_BATCH);
    let ctgap_source = source_for(CTGAP_CREATURE_BATCH);
    assert_eq!(ctgap_import.source_repository, "tibia.fandom.com");
    assert_eq!(ctgap_source.key, "oteryn:source.tibiawiki");
    assert_eq!(ctgap_source.revision, ctgap_import.source_revision);
    assert_eq!(ctgap_source.sha256, ctgap_import.source_artifact_sha256);
    assert_eq!(ctgap_source.evidence, ProjectV2EvidenceClass::Derived);
    let thaian_source = source_for(&thaian.batch_id);
    assert_eq!(thaian_source.key, "oteryn:source.tibiawiki");
    assert_eq!(thaian_source.import_batch_id, thaian.batch_id);
    assert_eq!(thaian_source.revision, thaian.source_revision);
    assert_eq!(thaian_source.sha256, thaian.source_artifact_sha256);
    assert_eq!(thaian_source.evidence, ProjectV2EvidenceClass::Derived);
    let summer_import = import_for("g4-npc-summer-definition-overlay-fandom-r13");
    assert_eq!(
        summer_import.batch_id,
        "g4-npc-summer-definition-overlay-fandom-r13"
    );
    assert_eq!(summer_import.source_repository, "tibia.fandom.com");
    assert!(summer_import.candidates.is_empty());
    let summer_source = v2
        .sources
        .iter()
        .find(|source| source.import_batch_id == summer_import.batch_id)
        .expect("summer NPC subset import must have its own source binding");
    assert_eq!(summer_source.key, "oteryn:source.tibiawiki");
    assert_eq!(summer_source.revision, summer_import.source_revision);
    assert_eq!(summer_source.sha256, summer_import.source_artifact_sha256);
    assert_eq!(summer_source.evidence, ProjectV2EvidenceClass::Derived);
    assert_eq!(
        v2.source_identity_bindings
            .iter()
            .filter(|binding| binding.source_revision == wiki_creature_import.source_revision)
            .map(|binding| (
                binding.identity_namespace.as_str(),
                binding.external_id.as_str(),
                binding.target.key.as_str(),
                binding.disposition
            ))
            .collect::<Vec<_>>(),
        [(
            "mediawiki/page_id",
            "108320",
            "oteryn:creature.dark_merudri",
            ProjectV2SourceIdentityDisposition::Exact
        )]
    );
    assert_eq!(
        v2.source_identity_bindings.len(),
        550 + 289 + CREATURE_SOURCE_BINDINGS + ENCOUNTERS + NPC_BINDINGS + 22
    );
    assert_eq!(v2.editor.len(), 550);
    let new_source = v2
        .sources
        .iter()
        .filter(|s| s.import_batch_id == "g4-item-forge289-br-r1")
        .collect::<Vec<_>>();
    assert_eq!(new_source.len(), 1);
    assert_eq!(
        serde_json::to_value(new_source[0]).expect("new source"),
        forge289_packet["source"]
    );
    let new_batch = project
        .imports()
        .iter()
        .filter(|b| b.batch_id == "g4-item-forge289-br-r1")
        .collect::<Vec<_>>();
    assert_eq!(new_batch.len(), 1);
    assert_eq!(
        serde_json::to_value(new_batch[0]).expect("new batch"),
        forge289_packet["import_batch"]
    );
    let new_bindings: Vec<_> = v2
        .source_identity_bindings
        .iter()
        .filter(|b| {
            b.source_revision == new_source[0].revision && b.source_key == new_source[0].key
        })
        .collect();
    assert_eq!(new_bindings.len(), 289);
    let actual_bindings: BTreeSet<_> = new_bindings
        .iter()
        .map(|b| serde_json::to_string(b).expect("new binding"))
        .collect();
    let expected_bindings: BTreeSet<_> = forge289_packet["bindings"]
        .as_array()
        .expect("sealedbindings")
        .iter()
        .map(|b| {
            serde_json::to_string(
                &serde_json::from_value::<
                    oteryn_game_server::content::ProjectV2SourceIdentityBinding,
                >(b.clone())
                .expect("typedbinding"),
            )
            .expect("binding")
        })
        .collect();
    assert_eq!(actual_bindings, expected_bindings);
    let mut outfit_ids = BTreeSet::new();
    let mut mount_ids = BTreeSet::new();
    let mut item_ids = BTreeSet::new();
    // Crystal201189f cake_golem.lua:1-108 closure is a separate, source-qualified
    // successor. Historical Crystal1530 bindings retain their original revision.
    let cake_bytes = include_bytes!(
        "../../../tools/content-schema/native-gameplay/cake-creature-admission.json"
    );
    let cake_packet: serde_json::Value =
        serde_json::from_slice(cake_bytes).expect("Cake source capture");
    let cake_bindings: Vec<ProjectV2SourceIdentityBinding> =
        serde_json::from_value(cake_packet["staged"]["source_identity_bindings"].clone())
            .expect("Cake typed binding");
    assert_eq!(cake_bindings.len(), 1);
    assert_eq!(
        cake_packet["staged"]["records"]
            .as_array()
            .expect("Cake records")
            .len(),
        14
    );
    assert_eq!(
        cake_packet["staged"]["authoring_profiles"]
            .as_array()
            .expect("Cake profiles")
            .len(),
        13
    );
    let cake_source = source_for("seasonal-cake-creature-crystal-201189f-r1");
    assert_eq!(cake_source.key, "oteryn:source.crystalserver");
    assert_eq!(
        cake_source.revision,
        "crystalserver-creature-1530:201189f871d23597b82caf88fd611454a2ddefb8"
    );
    assert_eq!(cake_source.sha256, world_project_sha256(cake_bytes));
    let spawn_source = source_for("crystal-spawn-creatures-201189f-r1");
    assert_eq!(spawn_source.key, "oteryn:source.crystalserver");
    assert_eq!(spawn_source.revision, raid_spawn.source_revision);
    assert_eq!(spawn_source.sha256, raid_spawn.source_artifact_sha256);
    let mut spawn_monsters = BTreeMap::from([
        (
            "data-global/monster/bosses/cublarc_the_plunderer.lua",
            "cublarc_the_plunderer",
        ),
        ("data-global/monster/bosses/gorga.lua", "gorga"),
        (
            "data-global/monster/plants/grove_guardian.lua",
            "grove_guardian",
        ),
        (
            "data-global/monster/plants/rootthing_cocoon.lua",
            "rootthing_cocoon",
        ),
        (
            "data-global/monster/vermins/common_beetle.lua",
            "common_beetle",
        ),
        ("data-global/monster/vermins/herd_weevil.lua", "herd_weevil"),
    ]);
    let parity_bytes =
        include_bytes!("../../../imports/crystalserver/creature-parity-201189f.json");
    let parity: serde_json::Value =
        serde_json::from_slice(parity_bytes).expect("Crystal parity source receipt");
    let parity_bindings: Vec<ProjectV2SourceIdentityBinding> = parity["definitions"]
        .as_array()
        .expect("Crystal parity definitions")
        .iter()
        .map(|row| serde_json::from_value(row["binding"].clone()).expect("Crystal bound Creature"))
        .collect();
    let parity_source = source_for("creature-parity-crystal-201189f-r1");
    assert_eq!(parity_source.key, "oteryn:source.crystalserver");
    assert_eq!(parity_source.sha256, world_project_sha256(parity_bytes));
    let mut parity_seen = 0;
    let crystal_spawn_source = source_for(&crystal.batch_id);
    assert_eq!(crystal_spawn_source.key, "oteryn:source.crystalserver");
    assert_eq!(crystal_spawn_source.revision, crystal.source_revision);
    assert_eq!(crystal_spawn_source.sha256, crystal.source_artifact_sha256);
    assert_eq!(
        crystal_spawn_source.sha256,
        world_project_sha256(include_bytes!(
            "../../../imports/crystalserver/spawn-delta-creatures-201189f8.json"
        ))
    );
    let mut crystal_spawn_bindings = BTreeMap::from([
        (
            "data-global/monster/bosses/gorga.lua",
            "oteryn:creature.gorga",
        ),
        (
            "data-global/monster/plants/grove_guardian.lua",
            "oteryn:creature.grove_guardian",
        ),
        (
            "data-global/monster/plants/rootthing_cocoon.lua",
            "oteryn:creature.rootthing_cocoon",
        ),
        (
            "data-global/monster/vermins/common_beetle.lua",
            "oteryn:creature.common_beetle",
        ),
        (
            "data-global/monster/vermins/herd_weevil.lua",
            "oteryn:creature.herd_weevil",
        ),
    ]);
    let cyclopedia_bytes =
        include_bytes!("../../../imports/crystalserver/cyclopedia-creatures-201189f.json");
    let cyclopedia_packet: serde_json::Value =
        serde_json::from_slice(cyclopedia_bytes).expect("Cyclopedia source capture");
    let cyclopedia_bindings: Vec<ProjectV2SourceIdentityBinding> =
        serde_json::from_value(cyclopedia_packet["bindings"].clone())
            .expect("Cyclopedia typed bindings");
    let cyclopedia_import = import_for("cyclopedia-creatures-crystal-201189f-r1");
    let cyclopedia_source = source_for("cyclopedia-creatures-crystal-201189f-r1");
    assert_eq!(
        cyclopedia_import.source_artifact_sha256,
        world_project_sha256(cyclopedia_bytes)
    );
    assert_eq!(
        cyclopedia_source.sha256,
        cyclopedia_import.source_artifact_sha256
    );
    assert_eq!(cyclopedia_source.key, "oteryn:source.crystalserver");
    assert_eq!(
        cyclopedia_source.revision,
        cyclopedia_import.source_revision
    );
    assert_eq!(cyclopedia_bindings.len(), 6);
    assert!(cyclopedia_bindings.iter().all(|binding| {
        binding.source_key == cyclopedia_source.key
            && binding.source_revision == cyclopedia_source.revision
            && binding.target.family == ProjectV2Family::Creature
            && v2.source_identity_bindings.contains(binding)
    }));
    let mut creature_files = BTreeSet::new();
    let mut d44_wiki_bindings = 0;
    let mut thaian_wiki_bindings = 0;
    let mut ctgap_wiki_pages = BTreeSet::new();
    let mut ctgap_wiki_creatures = BTreeSet::new();
    let mut npc_bindings = 0;
    let mut crystal_creatures = 0;
    let mut encounter_bindings = 0;
    let extra_item_bindings: serde_json::Value = serde_json::from_str(r#"[{"source_key":"oteryn:source.canary","source_revision":"portal25051-semantics:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"25051","target":{"family":"Item","key":"oteryn:item.tibia.i25051","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35107","target":{"family":"Item","key":"oteryn:item.tibia.i35107","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35109","target":{"family":"Item","key":"oteryn:item.tibia.i35109","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35110","target":{"family":"Item","key":"oteryn:item.tibia.i35110","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35112","target":{"family":"Item","key":"oteryn:item.tibia.i35112","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35119","target":{"family":"Item","key":"oteryn:item.tibia.i35119","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35120","target":{"family":"Item","key":"oteryn:item.tibia.i35120","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35122","target":{"family":"Item","key":"oteryn:item.tibia.i35122","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35126","target":{"family":"Item","key":"oteryn:item.tibia.i35126","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35510","target":{"family":"Item","key":"oteryn:item.tibia.i35510","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.canary","source_revision":"tentacle-items-dat:47dfd51f45280a59a1d3e50ba7edd573d7234446","identity_namespace":"ots/item_server_id","external_id":"35511","target":{"family":"Item","key":"oteryn:item.tibia.i35511","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"portal25051-semantics:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"25051","target":{"family":"Item","key":"oteryn:item.tibia.i25051","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35107","target":{"family":"Item","key":"oteryn:item.tibia.i35107","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35109","target":{"family":"Item","key":"oteryn:item.tibia.i35109","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35110","target":{"family":"Item","key":"oteryn:item.tibia.i35110","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35112","target":{"family":"Item","key":"oteryn:item.tibia.i35112","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35119","target":{"family":"Item","key":"oteryn:item.tibia.i35119","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35120","target":{"family":"Item","key":"oteryn:item.tibia.i35120","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35122","target":{"family":"Item","key":"oteryn:item.tibia.i35122","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35126","target":{"family":"Item","key":"oteryn:item.tibia.i35126","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35510","target":{"family":"Item","key":"oteryn:item.tibia.i35510","revision":"definition-r1"},"disposition":"EXACT"},{"source_key":"oteryn:source.crystalserver","source_revision":"tentacle-items-dat:00ce02a57ca5a12e48f32a3476e37471167e4c3f","identity_namespace":"ots/item_server_id","external_id":"35511","target":{"family":"Item","key":"oteryn:item.tibia.i35511","revision":"definition-r1"},"disposition":"EXACT"}]"#).expect("qualified source Item witnesses");
    let mut extra_item_count = 0;
    let mut crystal_encounter_count = 0;
    for binding in &v2.source_identity_bindings {
        if binding
            .source_revision
            .starts_with("portal25051-semantics:")
            || binding.source_revision.starts_with("tentacle-items-dat:")
        {
            let encoded = serde_json::to_value(binding).expect("serialize qualified Item witness");
            assert!(
                extra_item_bindings
                    .as_array()
                    .expect("witness list")
                    .contains(&encoded)
            );
            extra_item_count += 1;
            continue;
        }
        if binding.source_key == new_source[0].key
            && binding.source_revision == new_source[0].revision
        {
            assert_eq!(binding.target.family, ProjectV2Family::Item);
            assert!(forge289_keys.contains(binding.target.key.as_str()));
            continue;
        }
        assert_eq!(
            binding.disposition,
            ProjectV2SourceIdentityDisposition::Exact
        );
        if binding.source_key == thaian_source.key
            && binding.source_revision == thaian_source.revision
        {
            assert_eq!(binding.source_key, "oteryn:source.tibiawiki");
            assert_eq!(binding.source_revision, thaian.source_revision);
            assert_eq!(binding.identity_namespace, "mediawiki/page_id");
            assert_eq!(binding.external_id, "48123");
            assert_eq!(binding.target.family, ProjectV2Family::Creature);
            assert_eq!(binding.target.key, "oteryn:creature.thaian");
            assert_eq!(binding.target.revision, "definition-r1");
            assert_eq!(
                binding.disposition,
                ProjectV2SourceIdentityDisposition::Exact
            );
            thaian_wiki_bindings += 1;
            continue;
        }
        if binding.source_key == parity_source.key
            && binding.source_revision == parity_source.revision
        {
            assert!(parity_bindings.contains(binding));
            assert!(creature_files.insert((&binding.source_revision, &binding.external_id)));
            parity_seen += 1;
            continue;
        }
        if cake_bindings.contains(binding) {
            assert_eq!(binding.target.family, ProjectV2Family::Creature);
            assert_eq!(binding.target.key, "oteryn:creature.cake_golem");
            assert!(creature_files.insert((&binding.source_revision, &binding.external_id)));
            continue;
        }
        if binding.source_revision == spawn_source.revision {
            let name = spawn_monsters
                .remove(binding.external_id.as_str())
                .expect("exact Crystal spawn Creature source file");
            assert_eq!(binding.source_key, spawn_source.key);
            assert_eq!(binding.identity_namespace, "crystalserver/monster-file");
            assert_eq!(binding.target.family, ProjectV2Family::Creature);
            assert_eq!(binding.target.key, format!("oteryn:creature.{name}"));
            assert_eq!(binding.target.revision, "definition-r1");
            assert_eq!(
                binding.disposition,
                ProjectV2SourceIdentityDisposition::Exact
            );
            assert!(creature_files.insert((&binding.source_revision, &binding.external_id)));
            continue;
        }
        if binding.source_key == crystal_spawn_source.key
            && binding.source_revision == crystal_spawn_source.revision
        {
            assert_eq!(binding.identity_namespace, "crystalserver/monster-file");
            assert_eq!(binding.target.family, ProjectV2Family::Creature);
            assert_eq!(binding.target.revision, "definition-r1");
            assert_eq!(
                crystal_spawn_bindings.remove(binding.external_id.as_str()),
                Some(binding.target.key.as_str())
            );
            assert!(creature_files.insert((&binding.source_revision, &binding.external_id)));
            continue;
        }
        if cyclopedia_bindings.contains(binding) {
            assert!(creature_files.insert((&binding.source_revision, &binding.external_id)));
            continue;
        }
        if binding.source_revision == ctgap_source.revision {
            assert_eq!(binding.source_key, ctgap_source.key);
            assert_eq!(binding.identity_namespace, "mediawiki/page_id");
            assert!(binding.external_id.parse::<u32>().is_ok());
            assert_eq!(binding.target.family, ProjectV2Family::Creature);
            assert_eq!(binding.target.revision, "definition-r1");
            assert!(ctgap_wiki_pages.insert(&binding.external_id));
            assert!(ctgap_wiki_creatures.insert(binding.target.key.as_str()));
            continue;
        }
        if binding.target.family == ProjectV2Family::Creature {
            if binding.source_key == "oteryn:source.tibiawiki" {
                // D44 wiki-authored creature, checked above.
                assert_eq!(binding.source_revision, wiki_creature_source.revision);
                assert!(binding.target.key.starts_with("oteryn:creature."));
                d44_wiki_bindings += 1;
                continue;
            }
            if binding.source_key == "oteryn:source.crystalserver" {
                assert_eq!(
                    binding.source_revision,
                    source_for("g4-creature-crystal-1530-r1").revision
                );
                assert_eq!(binding.identity_namespace, "crystalserver/monster-file");
                assert!(
                    binding.external_id.starts_with("data-global/monster/")
                        || matches!(
                            binding.external_id.as_str(),
                            "data-crystal/monster/inkborn/crusader_guardian.lua"
                                | "data-crystal/monster/inkborn/vicious_ink_splash.lua"
                                | "data-crystal/monster/trainers/training_monk.lua"
                        )
                );
                assert!(binding.target.key.starts_with("oteryn:creature."));
                assert!(creature_files.insert((&binding.source_revision, &binding.external_id)));
                crystal_creatures += 1;
                continue;
            }
            assert_eq!(binding.source_key, "oteryn:source.canary");
            assert_eq!(
                binding.source_revision,
                source_for("g4-creature-canary-wave-a-r1").revision
            );
            assert_eq!(binding.identity_namespace, "canary/monster-file");
            assert!(binding.target.key.starts_with("oteryn:creature."));
            assert!(creature_files.insert((&binding.source_revision, &binding.external_id)));
            continue;
        }
        if binding.target.family == ProjectV2Family::Encounter {
            if binding.source_key == "oteryn:source.crystalserver" {
                assert_eq!(
                    binding.source_revision,
                    source_for("g4-creature-crystal-1530-r1").revision
                );
                assert_eq!(binding.identity_namespace, "crystalserver/encounter");
                assert_eq!(
                    binding.target.key,
                    format!("oteryn:encounter.{}", binding.external_id)
                );
                assert!(matches!(
                    binding.external_id.as_str(),
                    "crystal_herald_of_fire"
                        | "crystal_lord_retro"
                        | "crystal_smelly_cheese"
                        | "crystal_weak_spot"
                ));
                crystal_encounter_count += 1;
                encounter_bindings += 1;
                continue;
            }
            assert_eq!(binding.source_key, "oteryn:source.canary");
            assert_eq!(
                binding.source_revision,
                source_for("g4-creature-canary-wave-a-r1").revision
            );
            assert_eq!(binding.identity_namespace, "canary/encounter");
            assert!(binding.target.key.starts_with("oteryn:encounter."));
            encounter_bindings += 1;
            continue;
        }
        if binding.target.family == ProjectV2Family::Npc {
            assert!(binding.target.key.starts_with("oteryn:npc."));
            assert!(matches!(
                (
                    binding.source_key.as_str(),
                    binding.identity_namespace.as_str()
                ),
                ("oteryn:source.canary", "canary/npc-file")
                    | ("oteryn:source.crystalserver", "crystalserver/npc-file")
                    | ("oteryn:source.tibiawiki", "mediawiki/page_id")
                    | ("oteryn:source.tibiawiki", "tibiopedia/npc-name")
                    | ("oteryn:source.tibiawiki", "tibiopedia/npc-page-url")
                    | (
                        "oteryn:source.tibia_playerbots_project",
                        "tibia-playerbots-project/npc-xml"
                    )
                    | ("oteryn:source.dakbugs", "dakbugs/npc-source-file")
                    | (
                        "oteryn:source.canary_mixed_tfs",
                        "mixed_tfs/npc-source-file"
                    )
                    | ("oteryn:source.happen", "happen/npc-source-file")
                    | ("oteryn:source.fencore", "fencore/npc-source-file")
                    | (
                        "oteryn:source.tibia_playerbots_project",
                        "tibia_playerbots_project/npc-source-file"
                    )
                    | ("oteryn:source.nexa_map_editor", "rme/npc-name")
                    | (
                        "oteryn:source.otg_br_global_11x",
                        "otg_br_global_11x/npc-source-file"
                    )
                    | ("oteryn:source.valeria_ot", "valeria_ot/npc-source-file")
            ));
            npc_bindings += 1;
            continue;
        }
        assert_eq!(binding.source_key, "oteryn:source.tibiawiki");
        assert_eq!(binding.identity_namespace, "mediawiki/page_id");
        assert_eq!(
            binding.disposition,
            ProjectV2SourceIdentityDisposition::Exact
        );
        match binding.target.family {
            ProjectV2Family::Item => {
                assert_eq!(
                    binding.source_revision,
                    source_for("g4-item-exact-165-tibiawiki-r1").revision
                );
                assert!(item_ids.insert(&binding.external_id));
            }
            ProjectV2Family::Outfit => {
                assert_eq!(
                    binding.source_revision,
                    source_for("g4-mount-252-tibiawiki-r1").revision
                );
                assert!(binding.target.key.starts_with("oteryn:content.outfit."));
                assert!(outfit_ids.insert(&binding.external_id));
            }
            ProjectV2Family::Mount => {
                assert_eq!(
                    binding.source_revision,
                    source_for("g4-mount-252-tibiawiki-r1").revision
                );
                assert!(binding.target.key.starts_with("oteryn:content.mount."));
                assert!(mount_ids.insert(&binding.external_id));
            }
            _ => panic!("only Item, Outfit, Mount and Creature source bindings are populated"),
        }
    }
    assert_eq!(d44_wiki_bindings, 1);
    assert_eq!(thaian_wiki_bindings, 1);
    // q115 train 2 recount: the ctgap TibiaWiki revision binds 246 distinct
    // page ids to 246 distinct creatures (two creatures joined by the train).
    assert_eq!(ctgap_wiki_pages.len(), 246);
    assert_eq!(ctgap_wiki_creatures.len(), 246);
    assert!(ctgap_wiki_creatures.contains("oteryn:creature.chayenne"));
    assert!(spawn_monsters.is_empty());
    assert!(crystal_spawn_bindings.is_empty());
    assert_eq!(
        creature_files.len(),
        CREATURE_SOURCE_BINDINGS
            - d44_wiki_bindings
            - thaian_wiki_bindings
            - ctgap_wiki_pages.len()
    );
    assert_eq!(npc_bindings, NPC_BINDINGS);
    assert_eq!(encounter_bindings, ENCOUNTERS);
    assert_eq!(crystal_encounter_count, 4);
    assert_eq!(extra_item_count, 22);
    assert_eq!(crystal_creatures, 196);
    assert_eq!(parity_seen, parity_bindings.len());
    assert_eq!(item_ids.len(), 165);
    assert_eq!(outfit_ids.len(), 133);
    assert!(outfit_ids.iter().all(|id| id.as_str() != "68724"));
    assert_eq!(mount_ids.len(), 252);
    assert!(item_ids.is_disjoint(&outfit_ids));
    assert!(item_ids.is_disjoint(&mount_ids));
    assert!(outfit_ids.is_disjoint(&mount_ids));
    let outfit_keys = v2
        .declarations
        .iter()
        .filter_map(|declaration| match declaration {
            ProjectV2Declaration::Outfit { identity, .. } => Some(identity.key.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    let mount_keys = v2
        .declarations
        .iter()
        .filter_map(|declaration| match declaration {
            ProjectV2Declaration::Mount { identity, .. } => Some(identity.key.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(outfit_keys.len(), 133);
    assert_eq!(mount_keys.len(), 252);
    assert!(
        v2.source_identity_bindings
            .iter()
            .filter(|binding| binding.target.family == ProjectV2Family::Outfit)
            .all(|binding| outfit_keys.contains(binding.target.key.as_str()))
    );
    assert!(
        v2.source_identity_bindings
            .iter()
            .filter(|binding| binding.target.family == ProjectV2Family::Mount)
            .all(|binding| mount_keys.contains(binding.target.key.as_str()))
    );
    let mut outfit_editor = 0;
    let mut mount_editor = 0;
    let mut item_editor = 0;
    for entry in &v2.editor {
        assert!(!entry.display_name.is_empty());
        assert!(entry.aliases.is_empty());
        match entry.target.family {
            ProjectV2Family::Item => {
                assert_eq!(entry.tags, ["oteryn:editor.item"]);
                item_editor += 1;
            }
            ProjectV2Family::Outfit => {
                assert_eq!(entry.tags, ["oteryn:editor.outfit"]);
                assert!(outfit_keys.contains(entry.target.key.as_str()));
                outfit_editor += 1;
            }
            ProjectV2Family::Mount => {
                assert_eq!(entry.tags, ["oteryn:editor.mount"]);
                assert!(mount_keys.contains(entry.target.key.as_str()));
                mount_editor += 1;
            }
            _ => panic!("only Item, Outfit and Mount editor entries are populated"),
        }
    }
    assert_eq!(item_editor, 165);
    assert_eq!(outfit_editor, 133);
    assert_eq!(mount_editor, 252);

    let rewritten = project
        .canonical_documents(limits())
        .expect("canonical deterministic rewrite");
    assert_eq!(rewritten.documents().len(), DOCUMENTS.len());
    for (locator, _, _) in DOCUMENTS {
        assert_eq!(
            rewritten.documents().get(locator).map(Vec::as_slice),
            Some(
                fs::read(root.join(locator))
                    .expect("read tracked canonical document")
                    .as_slice()
            ),
            "{locator}"
        );
    }

    let linked = project
        .link()
        .expect("link protected Item family and admitted creatures");
    assert_eq!(
        linked.definitions.len(),
        ITEMS + CREATURE_RECORDS + NPC_RECORDS
    );
    for row in default8_rows {
        let key = row["item_key"].as_str().expect("explicit default key");
        let definition = linked
            .definitions
            .iter()
            .find(|d| d.definition.key().as_str() == key)
            .expect("qualified Item present");
        let ReferenceDefinitionKind::Item(item) = &definition.kind else {
            panic!("Item target required")
        };
        assert_eq!(
            item.semantics.stack,
            ReferenceItemField::Known(ReferenceItemStack {
                stackable: ReferenceItemField::Known(false),
                stack_max: ReferenceItemField::Unknown
            })
        );
        assert_eq!(item.stack_class, ReferenceItemStackClass::Unknown);
        assert!(!item.materializable);
    }
    // Each immutable source cohort is checked independently; overlapping targets
    // contribute distinct fields, not a claim of complete Item semantics.
    let mut description_rows = BTreeMap::new();
    for (bytes, digest, expected) in [
        (
            item_description_promotion::ITEM_DESCRIPTION_PACKET,
            item_description_promotion::ITEM_DESCRIPTION_PACKET_SHA256,
            114,
        ),
        (
            item_description_wiki_promotion::ITEM_DESCRIPTION_WIKI_PACKET,
            item_description_wiki_promotion::ITEM_DESCRIPTION_WIKI_PACKET_SHA256,
            1513,
        ),
    ] {
        assert_eq!(
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            digest
        );
        let packet: serde_json::Value =
            serde_json::from_slice(bytes).expect("sealed description cohort");
        let rows = packet["promotions"]
            .as_array()
            .expect("closed descriptions");
        assert_eq!(rows.len(), expected);
        for row in rows {
            let key = row["target"]["key"]
                .as_str()
                .expect("full description target")
                .to_owned();
            assert!(description_rows.insert(key, row.clone()).is_none());
        }
    }
    assert_eq!(description_rows.len(), 1627);
    assert_eq!(
        Sha256::digest(item_numeric_modifier_promotion::ITEM_NUMERIC_MODIFIER_PACKET)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        item_numeric_modifier_promotion::ITEM_NUMERIC_MODIFIER_PACKET_SHA256
    );
    let numeric_packet: serde_json::Value =
        serde_json::from_slice(item_numeric_modifier_promotion::ITEM_NUMERIC_MODIFIER_PACKET)
            .expect("sealed explicit numeric modifiers");
    let numeric_rows = numeric_packet["promotions"]
        .as_array()
        .expect("closed17 vectors");
    assert_eq!(numeric_rows.len(), 17);
    assert_eq!(
        numeric_rows
            .iter()
            .map(|r| r["modifiers"].as_array().expect("atoms").len())
            .sum::<usize>(),
        50
    );
    let mut known_description_keys = BTreeSet::new();
    let mut qualified_portal_description = false;
    let mut numeric_keys = BTreeSet::new();
    for definition in &linked.definitions {
        let ReferenceDefinitionKind::Item(item) = &definition.kind else {
            continue;
        };
        let key = definition.definition.key().as_str();
        if let ReferenceItemField::Known(presentation) = &item.semantics.presentation
            && let ReferenceItemField::Known(text) = &presentation.description
        {
            if key == "oteryn:item.tibia.i25051" {
                assert_eq!(text, "You can see the other side through it.");
                assert_eq!(
                    presentation.name,
                    ReferenceItemField::Known("energy portal".to_owned())
                );
                assert!(!qualified_portal_description);
                qualified_portal_description = true;
            } else {
                let row = description_rows.get(key).expect("only closed descriptions");
                assert_eq!(
                    serde_json::to_value(&presentation.description).expect("exact UTF-8 literal"),
                    serde_json::json!({"state":"KNOWN", "value": row["description"]})
                );
                assert!(text.len() <= 200 && !text.is_empty());
                assert!(known_description_keys.insert(key));
            }
        }
        if let Some(row) = numeric_rows.iter().find(|r| r["target"]["key"] == key) {
            assert_eq!(
                serde_json::to_value(&item.semantics.skill_modifiers)
                    .expect("whole explicit vector"),
                serde_json::json!({"state":"KNOWN", "value":{"modifiers":{"state":"KNOWN", "value":row["modifiers"]}}})
            );
            assert!(numeric_keys.insert(key));
        }
    }
    assert_eq!(known_description_keys.len(), 1627);
    assert!(qualified_portal_description);
    // These exact ten source-qualified Tentacle Item identities carry physical/stack facts only.
    // Unknown presentation and every other semantics group remain Unknown; no wiki fact is invented.
    for source_id in [
        35107, 35109, 35110, 35112, 35119, 35120, 35122, 35126, 35510, 35511,
    ] {
        let source_key = format!("oteryn:item.tibia.i{source_id}");
        let definition = linked
            .definitions
            .iter()
            .find(|d| d.definition.key().as_str() == source_key)
            .expect("exact source-qualified Tentacle Item admitted");
        let ReferenceDefinitionKind::Item(item) = &definition.kind else {
            panic!("source-qualified Item family required")
        };
        assert!(!item.materializable);
        let encoded =
            serde_json::to_value(&item.semantics).expect("source-qualified Item semantics");
        assert_eq!(
            encoded["physical"],
            serde_json::json!({"state":"KNOWN","value":{"weight":{"state":"UNKNOWN"},"movable":{"state":"KNOWN","value":false},"pickupable":{"state":"KNOWN","value":false}}})
        );
        assert_eq!(
            encoded["stack"],
            serde_json::json!({"state":"KNOWN","value":{"stackable":{"state":"KNOWN","value":false},"stack_max":{"state":"UNKNOWN"}}})
        );
        for (group, value) in encoded.as_object().expect("typed Item semantics object") {
            if group != "physical" && group != "stack" {
                assert_eq!(
                    value,
                    &serde_json::json!({"state":"UNKNOWN"}),
                    "{source_key}: {group}"
                );
            }
        }
    }
    assert_eq!(numeric_keys.len(), 17);
    assert_eq!(
        Sha256::digest(item_name15_promotion::ITEM_NAME15_PACKET)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        item_name15_promotion::ITEM_NAME15_PACKET_SHA256
    );
    let name15_packet: serde_json::Value =
        serde_json::from_slice(item_name15_promotion::ITEM_NAME15_PACKET)
            .expect("sealed fifteen Known-name corrections");
    let name15_rows = name15_packet["promotions"]
        .as_array()
        .expect("closed15 names");
    assert_eq!(name15_rows.len(), 15);
    let mut name15_keys = BTreeSet::new();
    for row in name15_rows {
        let key = row["target"]["key"]
            .as_str()
            .expect("full correction target");
        let definition = linked
            .definitions
            .iter()
            .find(|d| d.definition.key().as_str() == key)
            .expect("existing Item correction target");
        let ReferenceDefinitionKind::Item(item) = &definition.kind else {
            panic!("Item correction required")
        };
        let ReferenceItemField::Known(presentation) = &item.semantics.presentation else {
            panic!("existing Known presentation required")
        };
        assert_eq!(
            serde_json::to_value(&presentation.name).expect("actual source name"),
            serde_json::json!({"state":"KNOWN", "value":row["name"]})
        );
        assert!(!item.materializable);
        assert!(name15_keys.insert(key));
    }
    assert_eq!(name15_keys.len(), 15);
    for row in hit_magic_rows
        .iter()
        .filter(|r| r["facts"]["hit_chance"].is_object())
    {
        let definition = linked
            .definitions
            .iter()
            .find(|d| {
                d.definition.key().as_str() == row["target"]["key"].as_str().expect("hit key")
            })
            .expect("hit Item");
        let ReferenceDefinitionKind::Item(item) = &definition.kind else {
            panic!("hit target family")
        };
        let ReferenceItemField::Known(weapon) = &item.semantics.weapon else {
            panic!("hit weapon group")
        };
        let expected: ReferenceRationalPercent =
            serde_json::from_value(row["facts"]["hit_chance"].clone())
                .expect("relative hit fraction");
        assert_eq!(weapon.hit_chance, ReferenceItemField::Known(expected));
    }
    let keys = linked
        .definitions
        .iter()
        .map(|definition| definition.definition.key().as_str())
        .collect::<BTreeSet<_>>();
    assert_eq!(keys.len(), ITEMS + CREATURE_RECORDS + NPC_RECORDS);
    // Both historical gold-coin keys are retired; the Tibia key is the only identity.
    assert!(keys.contains(item_identity::semantic::CURRENCY_GOLD_COIN));
    assert!(!keys.contains(R7_P04_GOLD_COIN_KEY));
    assert!(!keys.contains(R7_P04_GOLD_COIN_OLD_KEY));
    assert!(!keys.contains(R7_P04_UNRELATED_REGISTRY_KEY));
    assert!(keys.contains("oteryn:item.tibia.i3147"));
    // ITEM-ADD-1: a donor epoch-2 id and an appearance-only id are Items; 48296 (no admitted
    // CipSoft appearance) stays out.
    assert!(keys.contains("oteryn:item.tibia.i54335"));
    assert!(keys.contains("oteryn:item.tibia.i21887"));
    assert!(!keys.contains(concat!("oteryn:item.tibia.", "i48296")));
    let gold_coin = linked
        .definitions
        .iter()
        .find(|definition| {
            definition.definition.key().as_str() == item_identity::semantic::CURRENCY_GOLD_COIN
        })
        .expect("repository Gold Coin definition");
    let ReferenceDefinitionKind::Item(gold_coin) = &gold_coin.kind else {
        panic!("Gold Coin is an Item");
    };
    assert!(gold_coin.materializable);
    assert_eq!(gold_coin.stack_class, ReferenceItemStackClass::StackCapable);
    // The #1048 lowering v1 packet admits exactly one typed field for source 3031
    // (`presentation.name`, lowercase per items.xml) once it resolves to the renamed
    // native key; every other semantics group remains Unknown.
    let ReferenceItemField::Known(gold_coin_presentation) = &gold_coin.semantics.presentation
    else {
        panic!("R7 P04 Gold Coin presentation unset by the lowering v1 promotion");
    };
    assert_eq!(
        gold_coin_presentation.name,
        ReferenceItemField::Known("gold coin".to_owned())
    );
    assert!(matches!(
        gold_coin_presentation.description,
        ReferenceItemField::Unknown
    ));
    assert!(matches!(
        gold_coin.semantics.weapon,
        ReferenceItemField::Unknown
    ));
    assert!(matches!(
        gold_coin.semantics.protection,
        ReferenceItemField::Unknown
    ));
    assert!(matches!(
        gold_coin.semantics.charges,
        ReferenceItemField::Unknown
    ));
    assert!(matches!(
        gold_coin.semantics.container,
        ReferenceItemField::Unknown
    ));
    assert!(matches!(
        gold_coin.semantics.stack,
        ReferenceItemField::Unknown
    ));
    assert_eq!(
        linked
            .definitions
            .iter()
            .filter(|definition| matches!(definition.kind, ReferenceDefinitionKind::Creature(_)))
            .count(),
        CREATURES
    );
    let (promoted_items, promoted_fields) = linked
        .definitions
        .iter()
        .filter_map(|definition| match &definition.kind {
            ReferenceDefinitionKind::Item(item) => Some(item),
            _ => None,
        })
        .fold((0_usize, 0_usize), |(items, fields), item| {
            let atoms = promoted_atom_count(&item.semantics);
            (items + usize::from(atoms > 0), fields + atoms)
        });
    // The 201 D149 records carried 204 promoted atoms; they left content with their records
    // (ITEM-ID-1b) and are kept in the tombstone archive.
    // ITEM-ADD-1: 23 donor epoch-2 Items carry 39 TibiaWiki atoms on these paths.
    // Source-qualified portal25051 adds one newly known presentation.name atom.
    // D3-7 admits the rat corpse (i5964) with a container capacity.
    // E06 mints 68 client-only Crystal market Items, each with promoted client atoms.
    assert_eq!(promoted_items, 12_301 - 201 + 23 + 1 + 1 + 68);
    // ITEM-SEM-2b adds 328 TibiaWiki atoms on these v1 paths where v1 had none; it replaces,
    // never removes, the others. Capacity adds 17 unknown atoms; declared charges add one.
    // Explicit relative hit facts add 28 atoms on Items already in this census.
    // TIMED-CONTENT-1 adds one charges atom on these paths where none was promoted.
    // E06 adds one client name atom on each of the 68 minted Items.
    assert_eq!(
        promoted_fields,
        ITEM_SEMANTIC_PROMOTION_LOWERING_V1_FIELD_COUNT + 12 - 204
            + 328
            + 39
            + 17
            + 1
            + 28
            + 1
            + 1
            + 1
            + 68
    );
    let (wave1_items, wave1_fields) = linked
        .definitions
        .iter()
        .filter_map(|definition| match &definition.kind {
            ReferenceDefinitionKind::Item(item) => Some(item),
            _ => None,
        })
        .fold((0_usize, 0_usize), |(items, fields), item| {
            let atoms = wave1_atom_count(&item.semantics);
            (items + usize::from(atoms > 0), fields + atoms)
        });
    // Wave 1 promoted 290 atoms on 164 items; ITEM-SEM-2b adds TibiaWiki weapon types and
    // imbuement slot counts on the same paths for 1,269 more atoms (995 more items), and
    // ITEM-ADD-1 49 more on 27 donor epoch-2 Items. STARTER-CONTENT-1 adds `stackable: false`
    // on the backpack, which already has a slot count.
    // Explicit wiki non-stackability adds 2,345 atoms; 557 Items already had an atom
    // on these paths, so only 1,788 additional Items enter this atom census.
    // Physical fact initialization exposes one additional explicit wiki negative (i20129).
    // Documented-default No adds 1,487 leaves; 500 overlap this older atom census.
    // Seven genuine historical defaults add seven leaves; three overlap this census.
    // Affirmative official marketability adds 4,889 leaves without altering admission
    // (D289 holds i901, which enters this census through no other atom; D310 holds i3450,
    // which keeps other atoms).
    // Eight successor defaults add eight false leaves; all already have Wave 1 atoms.
    // D3-7 adds one explicit `stackable: false` leaf on the corpse, which had no atom here.
    // E06 Crystal market parity adds 134 leaves (135 rows; i3321 only flips false to true) on 72
    // Items that had no atom here.
    // E06 re-seal (owner decision 2026-10-31): i901 and i3450 leave their D289/D310 holds; i901
    // enters this census through its new marketable leaf, i3450 already had atoms; each adds one
    // leaf, and i3321's known false only flips.
    assert_eq!(
        wave1_items,
        // Portal25051 + ten exact Tentacle Item identities add eleven explicit false stackability facts.
        // E06 mints 68 Items whose marketable leaf comes from the Crystal parity packet; 42 of
        // them also carry the client's `stackable: false` (the other 26 are cumulative).
        164 + 995 + 27 + 1_788 + 1 + 11 + 987 + 4 + 2518 + 11 + 1 + 72 + 1 + 68
    );
    assert_eq!(
        wave1_fields,
        290 + 1_269 + 49 + 1 + 2_345 + 1 + 11 + 1_487 + 7 + 4_889 + 8 + 11 + 1 + 134 + 2 + 68 + 42
    );
    // The declared timer has its own census: it is not one of the older v1/Wave 1 atoms.
    let (charge_fields, duration_fields) = linked
        .definitions
        .iter()
        .filter_map(|definition| {
            if let ReferenceDefinitionKind::Item(item) = &definition.kind {
                Some(item)
            } else {
                None
            }
        })
        .fold((0_usize, 0_usize), |(charges, durations), item| {
            let charge = matches!(
                &item.semantics.charges,
                ReferenceItemField::Known(ReferenceItemCharges {
                    count: ReferenceItemField::Known(_)
                })
            );
            let duration = matches!(
                &item.semantics.temporal,
                ReferenceItemField::Known(ReferenceItemTemporal {
                    duration: ReferenceItemField::Known(_),
                    ..
                })
            );
            (
                charges + usize::from(charge),
                durations + usize::from(duration),
            )
        });
    // TIMED-CONTENT-1 adds one evidenced charges count (items-stats had none for it).
    assert_eq!(charge_fields, 125 + 1 + 1);
    // The timed promotion adds 49 durations (its 49 `temporal.duration_ms` rows; TIMED-CONTENT-2
    // omits the one-way i9394) and clears the 21 durations the stats promotion had put on
    // inactive equip forms (TIMED-ITEM-0 §4).
    // D3-7 gives the corpse a 60 s duration.
    assert_eq!(duration_fields, 138 + 49 - 21 + 1);
    // Resistance vectors were entirely unknown in the predecessor. Count their typed
    // percentages as atoms so a missing list member cannot hide behind the vector count.
    let (mut resistance_vectors, mut resistance_atoms, mut equipment_patterns) = (0, 0, 0);
    let (mut pickup_fields, mut positive_stacks, mut weight_fields) = (0, 0, 0);
    let (mut movable_true, mut movable_false) = (0, 0);
    let (mut modifier_vectors, mut modifier_atoms) = (0, 0);
    let (mut consumption_food, mut consumption_potions, mut consumption_requirements) = (0, 0, 0);
    let mantra_packet: serde_json::Value = serde_json::from_slice(
        item_mantra_bond_modifier_promotion::ITEM_MANTRA_BOND_MODIFIER_PACKET,
    )
    .expect("sealed Mantra/Bond packet");
    let mantra_rows = mantra_packet["promotions"]
        .as_array()
        .expect("whole modifier rows");
    assert_eq!(mantra_rows.len(), 49);
    let mut mantra_keys = BTreeSet::new();
    // ITEM-SEM-USE-2 admits consumables from the pinned v3 packet.
    let consumable_packet: serde_json::Value =
        serde_json::from_slice(item_admission::ITEM_ADMISSION_V3_PACKET)
            .expect("sealed consumable admission packet");
    let consumable_stack_capable: BTreeSet<&str> = consumable_packet["admissions"]
        .as_array()
        .expect("admission rows")
        .iter()
        .filter(|row| row["stack_class"] == "STACK_CAPABLE")
        .map(|row| row["item_key"].as_str().expect("item key"))
        .collect();
    assert_eq!(consumable_stack_capable.len(), 144);
    let (mut document_groups, mut readable, mut writeable, mut not_writeable, mut text_lengths) =
        (0, 0, 0, 0, 0);
    for definition in &linked.definitions {
        let ReferenceDefinitionKind::Item(item) = &definition.kind else {
            continue;
        };
        if let ReferenceItemField::Known(document) = &item.semantics.readable_writeable {
            document_groups += 1;
            readable += usize::from(document.readable == ReferenceItemField::Known(true));
            writeable += usize::from(document.writeable == ReferenceItemField::Known(true));
            not_writeable += usize::from(document.writeable == ReferenceItemField::Known(false));
            text_lengths += usize::from(matches!(
                document.max_text_length,
                ReferenceItemField::Known(_)
            ));
            assert_eq!(document.distance_read, ReferenceItemField::Unknown);
            assert_eq!(document.write_once_target, ReferenceItemField::Unknown);
        }
        if let ReferenceItemField::Known(physical) = &item.semantics.physical {
            pickup_fields += usize::from(matches!(
                physical.pickupable,
                ReferenceItemField::Known(true)
            ));
            weight_fields += usize::from(matches!(physical.weight, ReferenceItemField::Known(_)));
            movable_true += usize::from(physical.movable == ReferenceItemField::Known(true));
            movable_false += usize::from(physical.movable == ReferenceItemField::Known(false));
        }
        if let ReferenceItemField::Known(consumption) = &item.semantics.consumption {
            assert!(item.materializable);
            match consumption {
                ReferenceItemConsumption::Food(_) => {
                    consumption_food += 1;
                    assert_eq!(item.semantics.use_requirements, ReferenceItemField::Unknown);
                }
                ReferenceItemConsumption::Potion(_) => {
                    consumption_potions += 1;
                    consumption_requirements += usize::from(matches!(
                        item.semantics.use_requirements,
                        ReferenceItemField::Known(_)
                    ));
                }
            }
        }
        if let ReferenceItemField::Known(stack) = &item.semantics.stack
            && matches!(stack.stackable, ReferenceItemField::Known(true))
        {
            positive_stacks += 1;
            assert_eq!(stack.stack_max, ReferenceItemField::Known(100));
            let admitted = matches!(
                definition.definition.key().as_str(),
                "oteryn:item.tibia.i3155" | "oteryn:item.tibia.i3607"
            ) || consumable_stack_capable
                .contains(definition.definition.key().as_str());
            assert_eq!(item.materializable, admitted);
            assert_eq!(
                (item.physical_class, item.stack_class),
                if admitted {
                    (
                        ReferenceItemPhysicalClass::Physical,
                        ReferenceItemStackClass::StackCapable,
                    )
                } else {
                    (
                        ReferenceItemPhysicalClass::Unknown,
                        ReferenceItemStackClass::Unknown,
                    )
                }
            );
        }
        if definition.definition.key().as_str() == "oteryn:item.tibia.i5801" {
            let ReferenceItemField::Known(physical) = &item.semantics.physical else {
                panic!("5801 physical facts must be known");
            };
            let ReferenceItemField::Known(container) = &item.semantics.container else {
                panic!("5801 container facts must remain known");
            };
            assert_eq!(physical.weight, ReferenceItemField::Known(1700));
            assert_eq!(container.capacity, ReferenceItemField::Known(22));
            assert!(!item.materializable);
            assert!(item.legal_destinations.is_empty());
        }
        if definition.definition.key().as_str() == "oteryn:item.tibia.i50275" {
            assert!(matches!(
                &item.semantics.protection,
                ReferenceItemField::Known(ReferenceItemProtection {
                    armor: ReferenceItemField::Known(ReferenceSignedPoints(8)),
                    resistances: ReferenceItemField::Unknown,
                })
            ));
        }
        if let ReferenceItemField::Known(protection) = &item.semantics.protection
            && let ReferenceItemField::Known(entries) = &protection.resistances
        {
            resistance_vectors += 1;
            resistance_atoms += entries.len();
            assert!(
                entries
                    .iter()
                    .all(|entry| matches!(entry.percent, ReferenceItemField::Known(_)))
            );
        }
        if definition.definition.key().as_str() == "oteryn:item.tibia.i34086" {
            assert_eq!(item.semantics.skill_modifiers, ReferenceItemField::Unknown);
        }
        if let Some(row) = mantra_rows
            .iter()
            .find(|row| row["item_key"].as_str() == Some(definition.definition.key().as_str()))
        {
            let ReferenceItemField::Known(group) = &item.semantics.skill_modifiers else {
                panic!("qualified whole modifier group missing");
            };
            assert_eq!(
                serde_json::to_value(&group.modifiers).expect("complete typed vector"),
                serde_json::json!({"state":"KNOWN", "value":row["typed_value"]["value"]})
            );
            assert!(mantra_keys.insert(definition.definition.key().as_str()));
            assert!(!item.materializable);
        }
        if let ReferenceItemField::Known(group) = &item.semantics.skill_modifiers
            && let ReferenceItemField::Known(entries) = &group.modifiers
        {
            modifier_vectors += 1;
            modifier_atoms += entries.len();
            for entry in entries {
                assert_eq!(entry.target_domain, ReferenceItemField::Unknown);
                assert_eq!(entry.evaluation_phase, ReferenceItemField::Unknown);
                assert_eq!(entry.priority, ReferenceItemField::Unknown);
                assert!(matches!(entry.parameter, ReferenceItemField::Known(_)));
            }
        }
        if let ReferenceItemField::Known(equipment) = &item.semantics.equipment
            && let ReferenceItemField::Known(patterns) = &equipment.patterns
        {
            equipment_patterns += patterns.len();
        }
    }
    // D3-8 admits cheese (i3607) with a Known stack of 100: one more positive stack.
    // ITEM-SEM-USE-2 adds 144 stack-capable consumables, none of them positive before.
    // E06 mints 68 pickupable client Items, 26 of them cumulative (stack 100), weight unknown.
    assert_eq!(
        (pickup_fields, positive_stacks, weight_fields),
        (6755 + 68, 40 + 144 + 26, 6513 + 4)
    );
    // ITEM-SEM-USE-2 lowers 137 edible foods and 12 restore potions, all on materializable
    // Items, and the use requirements only on potions.
    assert_eq!(
        (
            consumption_food,
            consumption_potions,
            consumption_requirements
        ),
        (137, 12, 9)
    );
    // Portal25051 and ten exact Tentacle source Items add eleven immovable facts.
    // E06 mints 68 movable client Items.
    assert_eq!((movable_true, movable_false), (5691 + 68, 11));
    assert_eq!(
        (
            document_groups,
            readable,
            writeable,
            not_writeable,
            text_lengths
        ),
        (97, 82, 54, 16, 55)
    );
    assert_eq!(mantra_keys.len(), 49);
    // EQUIP-CONTENT-1 adds the Canary fallback rows: 21 modifier lists (28 atoms) and 11
    // resistance lists (19 atoms) on Items whose every wiki page is silent on the group.
    // PAR-M10 adds the SUPPRESS_DROWN lists of 5460 and 13995 (2 lists, 2 atoms).
    assert_eq!(
        (modifier_vectors, modifier_atoms),
        (419 + 26 + 49 + 17 + 21 + 2, 619 + 63 + 114 + 50 + 28 + 2)
    );
    assert_eq!(resistance_vectors, 391 + 11);
    assert_eq!(resistance_atoms, 625 + 19);
    // The independent predecessor census includes the separately admitted starter pattern.
    // ITEM-SEM-2b-3 adds 7 `none` patterns and 35 slotless ammunition Extra patterns.
    assert_eq!(equipment_patterns, 1_791 + 42 + 2);
}

#[test]
fn full_game_tree_contract_nodes_are_materialized_without_entering_legacy_package() {
    let repository = repository_root();
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(repository.join(TREE_CONTRACT)).expect("read full game tree contract"),
    )
    .expect("full game tree contract is JSON");
    let nodes = contract["target_tree_nodes"]
        .as_array()
        .expect("contract target tree nodes");
    let directories = nodes
        .iter()
        .filter(|node| {
            node["path"]
                .as_str()
                .is_some_and(|path| path.ends_with('/'))
        })
        .collect::<Vec<_>>();
    assert_eq!(directories.len(), TREE_DIRECTORY_NODES);

    let mut world_markers = Vec::new();
    for node in &directories {
        let path = node["path"].as_str().expect("contract node path");
        assert!(!path.contains("..") && !path.starts_with('/'), "{path}");
        let marker = repository.join(path).join("index.json");
        let metadata = fs::symlink_metadata(&marker).expect("tree node index is materialized");
        assert!(metadata.is_file(), "{path}");
        let Some(locator) = path.strip_prefix("content/world/") else {
            continue;
        };
        let payload: serde_json::Value =
            serde_json::from_slice(&fs::read(&marker).expect("read world tree marker"))
                .expect("world tree marker is JSON");
        world_markers.push(format!("{locator}index.json"));
        if payload["schema"] == "OTERYN_FAMILY_INDEX/v1" {
            // A populated successor family: shards stay in this directory, which holds no
            // legacy locator except `worlds/` (see `is_successor_shard`).
            assert_eq!(payload["population_state"], "POPULATED", "{path}");
            let shards = payload["shards"].as_array().expect("family index shards");
            assert!(!shards.is_empty(), "{path}");
            for shard in shards {
                let shard = shard.as_str().expect("family shard path");
                let shard_locator = shard
                    .strip_prefix("content/world/")
                    .unwrap_or_else(|| panic!("{shard}"));
                assert!(shard_locator.starts_with(locator), "{shard}");
                assert!(is_successor_shard(shard_locator), "{shard}");
            }
            continue;
        }
        assert_eq!(payload["schema"], "OTERYN_GAME_TREE_DIRECTORY/v1", "{path}");
        assert_eq!(payload["path"], path);
        assert_eq!(payload["kind"], node["kind"], "{path}");
        assert_eq!(payload["owner"], node["owner"], "{path}");
        let populated_catalogue = WORLD_CATALOGUE_SHARDS
            .iter()
            .any(|(directory, _)| *directory == locator);
        assert!(
            match payload["population_state"].as_str() {
                Some("READY_UNPOPULATED" | "LEGACY_COMPAT_PRESENT") => true,
                Some("POPULATED") => populated_catalogue,
                _ => false,
            },
            "{path}"
        );
    }
    world_markers.sort();
    assert_eq!(world_markers, SUCCESSOR_TREE_MARKERS);

    let legacy_locators = DOCUMENTS
        .iter()
        .map(|(locator, _, _)| *locator)
        .collect::<BTreeSet<_>>();
    assert!(
        SUCCESSOR_TREE_MARKERS
            .iter()
            .all(|marker| !legacy_locators.contains(marker))
    );

    let root = project_root();
    let project = capture_world_project(
        root.parent().expect("package has content parent"),
        OsStr::new("world"),
        filesystem_limits(),
    )
    .expect("capture tracked canonical package beside successor markers");
    let v2 = project.v2().expect("WorldProject/v2 state");
    assert!(v2.worlds.is_empty());
    assert!(v2.placements.is_empty());
    let rewritten = project
        .canonical_documents(limits())
        .expect("canonical deterministic rewrite");
    assert_eq!(
        rewritten
            .documents()
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        legacy_locators
    );
    assert_eq!(tree_digest(&root), TREE_SHA256);
}

#[test]
fn npc_corrections_preserve_unexecutable_quest_guards_and_bound_source_links() {
    let root = project_root();
    let project = capture_world_project(
        root.parent().expect("content parent"),
        OsStr::new("world"),
        filesystem_limits(),
    )
    .expect("capture corrected NPC content");
    let state = project.v2().expect("native v2 state");
    let find = |key: &str| {
        state
            .declarations
            .iter()
            .find(|declaration| match declaration {
                ProjectV2Declaration::Npc { identity, .. }
                | ProjectV2Declaration::Dialogue { identity, .. }
                | ProjectV2Declaration::Service { identity, .. } => identity.key == key,
                _ => false,
            })
            .expect("existing declaration")
    };
    for key in ["rashid", "haroun", "nah_bob", "alesar", "yaman"] {
        let ProjectV2Declaration::Service { offers, fields, .. } =
            find(&format!("oteryn:service.trade.{key}"))
        else {
            panic!("trade service")
        };
        assert!(offers.is_empty(), "unmapped quest guard: {key}");
        assert!(!fields.is_empty(), "held source tuples must survive: {key}");
    }
    let ProjectV2Declaration::Service { routes, .. } =
        find("oteryn:service.travel.captain_breezelda")
    else {
        panic!("travel service")
    };
    assert_eq!(
        routes
            .iter()
            .find(|route| route.key == "carlin")
            .expect("Carlin")
            .price,
        110
    );
    assert_eq!(
        routes
            .iter()
            .find(|route| route.key == "thais")
            .expect("Thais")
            .price,
        180
    );
    let mut quest_links = 0;
    for declaration in &state.declarations {
        if let ProjectV2Declaration::Npc { fields, .. } = declaration {
            for field in fields
                .iter()
                .filter(|field| field.field_path == "oteryn:source.npc.quest_bindings")
            {
                let ProjectV2CandidateValue::Text(text) = &field.value else {
                    panic!("source locator is text")
                };
                let proof: serde_json::Value =
                    serde_json::from_str(text).expect("source association proof");
                assert_eq!(proof["runtime_eligible"], false);
                assert_eq!(proof["sha256"].as_str().expect("custody hash").len(), 64);
                quest_links += 1;
            }
        }
    }
    assert_eq!(quest_links, 275);
    assert!(
        !state
            .declarations
            .iter()
            .any(|row| matches!(row, ProjectV2Declaration::Quest { .. }))
    );
}
