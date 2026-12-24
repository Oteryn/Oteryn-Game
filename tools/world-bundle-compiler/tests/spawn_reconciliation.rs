//! Check the reconciled Crystal anchors against the normal World source loader.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use oteryn_world_bundle_compiler::bundle::{BuildClass, Identity};
use oteryn_world_bundle_compiler::compile::{Input, SpawnReason, realize_spawns};
use oteryn_world_bundle_compiler::source;
use serde::Deserialize;

#[derive(Deserialize)]
struct Reconciliation {
    last_source_key: String,
    points: Vec<Point>,
}

#[derive(Deserialize)]
struct Point {
    source: String,
    creature: String,
    to: (u16, u16, u8),
}

#[test]
fn slice_one_reconciled_points_realize_from_world_sources() -> Result<(), Box<dyn std::error::Error>>
{
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let changes: Reconciliation =
        serde_json::from_str(include_str!("../spawn-reconciliation-1.json"))?;
    let project = source::project(&root)?;
    let (registry, palette) = source::registry(&root, &project)?;
    let (table, report) = realize_spawns(
        &Input {
            regions: &project.regions,
            palette: &palette,
            identity: Identity::default(),
            world: source::world_extent(&root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &project.families,
        },
        &registry,
    )?;
    let mut realized = BTreeSet::new();
    for source in &table.sources {
        for point in &source.points {
            let creature = &table.creatures[point.creature as usize].key;
            realized.insert((
                source.key.as_str(),
                creature.as_str(),
                (point.x, point.y, source.floor.unsigned_abs()),
            ));
        }
    }
    assert_eq!(changes.points.len(), 419);
    let missing: Vec<_> = changes
        .points
        .iter()
        .filter(|point| {
            !realized.contains(&(point.source.as_str(), point.creature.as_str(), point.to))
        })
        .collect();
    assert!(
        missing.is_empty(),
        "{} expected points absent, first is {} at {:?}",
        missing.len(),
        missing.first().map_or("", |point| point.source.as_str()),
        missing.first().map(|point| point.to)
    );

    // Includes Crystal 201189f8 Shard of Corruption from world-monster.xml:190614–190616.
    // Includes Crystal 201189f8 Koshei from world-monster.xml:155927–155929.
    // Includes the fixed Renegade Orc at (33059, 31299, 7).
    // Both authored Drift Watch Warrens and both Quarry Survey Rat spawns are realized.
    // Includes the q115 Pirate lighthouse Spectral Scum source and its five points.
    // Includes the Yalahar Cemetery Corrupted Ghost and Corrupted Skeleton (Crystal a9d2094).
    assert_eq!((report.sources, report.points), (55_145, 88_904));
    // q115 train 2 adds the Marapur Wedding Venerable Foam Stalker at (33762, 32776, 9).
    // Includes the seven Inquisition seal bosses.
    // Includes the Yalahar Cemetery Corrupted Ghost and Corrupted Skeleton (Crystal a9d2094).
    assert_eq!(report.realized_points, 86_825);
    for (source, cell) in [
        (
            "oteryn:spawn.quarry_survey.x32532_y31026_z10",
            (32_532, 31_026, 10),
        ),
        (
            "oteryn:spawn.quarry_survey.x32533_y31032_z10",
            (32_533, 31_032, 10),
        ),
    ] {
        assert!(
            realized.contains(&(source, "oteryn:creature.rat", cell)),
            "missing Quarry Rat at {cell:?}"
        );
    }
    assert_eq!(report.dropped.len(), 2_079);
    let mut ungrounded_weighted_cells = BTreeMap::new();
    for point in &report.dropped {
        if point.reason == SpawnReason::NoGround && point.source.ends_with(".weighted") {
            *ungrounded_weighted_cells.entry(point.cell).or_insert(0) += 1;
        }
    }
    assert_eq!(
        ungrounded_weighted_cells,
        BTreeMap::from([((32_854, 31_712, 11), 2), ((32_906, 31_735, 11), 2)])
    );
    for (reason, expected) in [
        (SpawnReason::NoGround, 4),
        (SpawnReason::NotWalkable, 0),
        (SpawnReason::ProtectionZone, 0),
    ] {
        assert_eq!(
            report
                .dropped
                .iter()
                .filter(|point| point.source > changes.last_source_key && point.reason == reason)
                .count(),
            expected,
            "later slice changed for {reason:?}"
        );
    }
    Ok(())
}
