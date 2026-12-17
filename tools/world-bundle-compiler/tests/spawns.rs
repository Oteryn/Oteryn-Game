//! SPAWN-CONTENT-1: the spawn family of the bundle (format v3, CREATURE-AI-0 §6.1): cell
//! admission, boss and encounter routing, bounds at their maximum and one past it, and byte
//! reproducibility.

use std::error::Error as StdError;

use oteryn_world_bundle_compiler::Error;
use oteryn_world_bundle_compiler::bundle::{
    self, BuildClass, Extent, Family, Identity, Terrain, TerrainKind,
};
use oteryn_world_bundle_compiler::compile::{
    Input, KeyResolver, Resolution, SpawnReason, compile, equivalence, realize_spawns,
};
use oteryn_world_bundle_compiler::project::{CreatureFacts, Families, SpawnPoint, SpawnSource};
use oteryn_world_bundle_compiler::sector::{self, Attrs, Item, Tile};
use oteryn_world_bundle_compiler::spawn::{self, Direction, Period};

type TestResult = Result<(), Box<dyn StdError>>;

struct Resolver;

impl KeyResolver for Resolver {
    fn resolve(&self, key: &str) -> Resolution {
        match key {
            "terrain:grass" => Resolution::Resolved(Family::Terrain, 1),
            "terrain:water" => Resolution::Resolved(Family::Terrain, 2),
            "item:stairs" => Resolution::Resolved(Family::Item, 3),
            "item:portal" => Resolution::Resolved(Family::Item, 4),
            _ => Resolution::Unknown,
        }
    }

    fn terrain(&self, key: &str) -> Result<Option<Terrain>, Error> {
        let walkable = match key {
            "terrain:grass" => true,
            "terrain:water" => false,
            _ => return Ok(None),
        };
        Ok(Some(Terrain {
            kind: TerrainKind::Ground,
            walkable: Some(walkable),
            ground_speed: walkable.then_some(150).or(Some(0)),
            blocks_projectile: None,
        }))
    }

    fn floor_change(&self, key: &str) -> bool {
        key == "item:stairs"
    }
}

fn palette() -> Vec<String> {
    [
        "terrain:grass",
        "terrain:water",
        "item:stairs",
        "item:portal",
    ]
    .map(String::from)
    .to_vec()
}

fn item(palette: u32) -> Item {
    Item {
        palette,
        depth: 0,
        attrs: Attrs::default(),
    }
}

fn tile(x: u16, items: Vec<Item>, flags: u32) -> Tile {
    Tile {
        x,
        y: 1,
        flags,
        house: 0,
        zones: Vec::new(),
        items,
    }
}

fn region(z: u8, tiles: &[Tile]) -> Result<Vec<u8>, Box<dyn StdError>> {
    let frame = zstd::bulk::compress(&sector::encode(tiles)?, 3)?;
    let mut out = b"OTRB".to_vec();
    out.extend_from_slice(&[1, z]);
    for value in [0u16, 0, 1] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.push(0);
    out.extend_from_slice(&21u32.to_le_bytes());
    out.extend_from_slice(&(frame.len() as u32).to_le_bytes());
    out.extend_from_slice(&frame);
    Ok(out)
}

/// Row y = 1 of floor 7: x=1 grass, 2 water, 3 grass and stairs, 4 grass in a protection zone,
/// 5 grass and a teleport, 6 stairs without ground, 7 no tile, 8..=12 grass.
fn regions() -> Result<Vec<Vec<u8>>, Box<dyn StdError>> {
    let mut portal = item(3);
    portal.attrs.teleport = Some((300, 40, 6));
    let tiles = vec![
        tile(1, vec![item(0)], 0),
        tile(2, vec![item(1)], 0),
        tile(3, vec![item(0), item(2)], 0),
        tile(4, vec![item(0)], 1),
        tile(5, vec![item(0), portal], 0),
        tile(6, vec![item(2)], 0),
        tile(8, vec![item(0)], 0),
        tile(9, vec![item(0)], 0),
        tile(10, vec![item(0)], 0),
        tile(11, vec![item(0)], 0),
        tile(12, vec![item(0)], 0),
    ];
    Ok(vec![region(7, &tiles)?])
}

fn creature(period: &str, boss: bool, encounter_bound: bool) -> CreatureFacts {
    CreatureFacts {
        period: period.into(),
        boss,
        encounter_bound,
    }
}

fn point(creature: &str, x: u16) -> SpawnPoint {
    SpawnPoint {
        weight: None,
        creature: format!("oteryn:creature.{creature}"),
        cell: (x, 1, 7),
        direction: Direction::South,
        respawn_ms: 60_000,
        boss_policy: None,
        owner: None,
    }
}

fn families() -> Families {
    let mut families = Families::default();
    families.teleports.insert((5, 1, 7), (300, 40, 6));
    for (name, facts) in [
        ("rat", creature("All", false, false)),
        ("bat", creature("Night", false, false)),
        ("dragonlord", creature("All", true, false)),
        ("guard", creature("All", false, true)),
    ] {
        families
            .creatures
            .insert(format!("oteryn:creature.{name}"), facts);
    }
    let source = |key: &str, centre: u16, points: Vec<SpawnPoint>| SpawnSource {
        key: format!("oteryn:spawn.{key}"),
        centre: (centre, 1, 7),
        points,
    };
    // Authored out of key order on purpose: the bundle sorts by key.
    families.spawns = vec![
        source(
            "b",
            9,
            vec![
                SpawnPoint {
                    respawn_ms: 0,
                    boss_policy: Some(spawn::BossPolicy::Respawn { min_s: 1, max_s: 2 }),
                    ..point("dragonlord", 8)
                },
                point("guard", 9),
                point("ghost", 10),
                point("bat", 11),
                point("rat", 12),
            ],
        ),
        source("c", 2, vec![point("rat", 2), point("rat", 7)]),
        source("a", 3, (1..=7).map(|x| point("rat", x)).collect::<Vec<_>>()),
    ];
    families
}

fn world() -> Extent {
    Extent {
        min_x: 0,
        min_y: 0,
        max_x: 512,
        max_y: 256,
        floors: vec![-7, -6],
    }
}

fn input<'a>(regions: &'a [Vec<u8>], palette: &'a [String], families: &'a Families) -> Input<'a> {
    Input {
        regions,
        palette,
        identity: Identity::default(),
        world: world(),
        build_class: BuildClass::NonProduction,
        draft_areas: Vec::new(),
        families,
    }
}

#[test]
fn points_are_admitted_dropped_or_routed_by_their_cell_and_creature() -> TestResult {
    let (regions, palette, families) = (regions()?, palette(), families());
    let (table, report) = realize_spawns(&input(&regions, &palette, &families), &Resolver)?;
    let dropped: Vec<_> = report
        .dropped
        .iter()
        .map(|d| (d.source.as_str(), d.cell.0, d.reason))
        .collect();
    assert_eq!(
        dropped,
        [
            ("oteryn:spawn.b", 9, SpawnReason::EncounterBound),
            ("oteryn:spawn.b", 10, SpawnReason::UnboundCreature),
            ("oteryn:spawn.c", 2, SpawnReason::NotWalkable),
            ("oteryn:spawn.c", 7, SpawnReason::NoTile),
            ("oteryn:spawn.a", 2, SpawnReason::NotWalkable),
            ("oteryn:spawn.a", 3, SpawnReason::FloorChange),
            ("oteryn:spawn.a", 4, SpawnReason::ProtectionZone),
            ("oteryn:spawn.a", 5, SpawnReason::Teleport),
            ("oteryn:spawn.a", 6, SpawnReason::NoGround),
            ("oteryn:spawn.a", 7, SpawnReason::NoTile),
        ]
    );
    assert_eq!((report.sources, report.points), (3, 14));
    // Source c has no point left and is not written; the rest is sorted by key.
    assert_eq!((report.realized_sources, report.realized_points), (2, 4));
    assert_eq!(report.inactive_points, 1);
    let keys: Vec<_> = table.sources.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, ["oteryn:spawn.a", "oteryn:spawn.b"]);
    let creatures: Vec<_> = table
        .creatures
        .iter()
        .map(|c| (&c.key[..], c.period))
        .collect();
    assert_eq!(
        creatures,
        [
            ("oteryn:creature.bat", Period::Night),
            ("oteryn:creature.dragonlord", Period::All),
            ("oteryn:creature.rat", Period::All)
        ]
    );
    // Source a keeps one rat; source b keeps its qualified boss, bat and rat in authored order.
    let b = &table.sources[1];
    assert_eq!(b.floor, -7);
    assert_eq!(
        b.points
            .iter()
            .map(|p| (p.creature, p.x))
            .collect::<Vec<_>>(),
        [(1, 8), (0, 11), (2, 12)]
    );
    let mut unqualified = families.clone();
    unqualified.spawns[0].points[0] = point("dragonlord", 8);
    assert!(
        realize_spawns(&input(&regions, &palette, &unqualified), &Resolver).is_err(),
        "a boss without policy is invalid"
    );
    Ok(())
}

#[test]
fn excluded_weighted_points_leave_admitted_world_spawns_fixed() -> TestResult {
    let mut families = families();
    let weighted = |name| SpawnPoint {
        weight: std::num::NonZeroU32::new(3),
        ..point(name, 1)
    };
    families.spawns.truncate(1);
    families.spawns[0].points = vec![
        point("rat", 1),
        weighted("guard"),
        point("bat", 1),
        weighted("ghost"),
    ];
    let (regions, palette) = (regions()?, palette());
    let compiled = compile(&input(&regions, &palette, &families), &Resolver)?;
    let bundle = bundle::read(&compiled.bytes)?;
    let admitted = &bundle.spawns.sources[0].points;
    assert_eq!(admitted.len(), 2);
    assert!(admitted.iter().all(|point| point.weight.is_none()));
    assert_eq!(compiled.spawns.dropped.len(), 2);
    Ok(())
}

#[test]
fn admitted_spawn_alternatives_default_an_omitted_weight_to_one() -> TestResult {
    let mut families = families();
    families.spawns.truncate(1);
    families.spawns[0].points = vec![
        point("rat", 1),
        SpawnPoint {
            weight: std::num::NonZeroU32::new(3),
            ..point("bat", 1)
        },
    ];
    let (regions, palette) = (regions()?, palette());
    let compiled = compile(&input(&regions, &palette, &families), &Resolver)?;
    let bundle = bundle::read(&compiled.bytes)?;
    let [source] = bundle.spawns.sources.as_slice() else {
        return Err("one weighted source".into());
    };
    assert_eq!(
        source
            .points
            .iter()
            .map(|point| point.weight.map(std::num::NonZeroU32::get))
            .collect::<Vec<_>>(),
        vec![Some(1), Some(3)]
    );
    Ok(())
}

#[test]
fn the_bundle_holds_the_family_byte_reproducibly_and_proves_equivalent() -> TestResult {
    let (regions, palette, families) = (regions()?, palette(), families());
    let input = input(&regions, &palette, &families);
    let first = compile(&input, &Resolver)?;
    assert_eq!(first.bytes, compile(&input, &Resolver)?.bytes);
    assert_eq!(first.spawns.realized_points, 4);
    let read = bundle::read(&first.bytes)?;
    assert_eq!(
        (read.manifest.spawns.sources, read.manifest.spawns.points),
        (2, 4)
    );
    assert_eq!(read.spawns.point_count(), 4);
    equivalence(&input, &Resolver, &first.bytes)?;
    // Another family gives another bundle and no longer proves equivalent.
    let mut other = families.clone();
    other.spawns.pop();
    let changed = compile(&self::input(&regions, &palette, &other), &Resolver)?;
    assert_ne!(changed.bytes, first.bytes);
    assert!(equivalence(&input, &Resolver, &changed.bytes).is_err());
    let mut downgraded = read.manifest.clone();
    downgraded.identity.min_runtime_version = "2".into();
    assert!(
        bundle::write(&downgraded, &read.sectors, &read.spawns).is_err(),
        "boss policies cannot be published under an older runtime requirement"
    );
    // The writer refuses counts that are not the table's.
    let mut manifest = read.manifest.clone();
    manifest.spawns.points += 1;
    assert!(bundle::write(&manifest, &read.sectors, &read.spawns).is_err());
    Ok(())
}

#[test]
fn a_duplicate_source_key_fails_compilation() -> TestResult {
    let (regions, palette, mut families) = (regions()?, palette(), families());
    families.spawns.push(families.spawns[0].clone());
    let result = realize_spawns(&input(&regions, &palette, &families), &Resolver);
    assert!(matches!(result, Err(Error::Format(_))));
    Ok(())
}

fn table(sources: usize, points: usize) -> spawn::Table {
    spawn::Table {
        creatures: vec![spawn::Creature {
            key: "oteryn:creature.rat".into(),
            period: Period::All,
        }],
        sources: (0..sources)
            .map(|i| spawn::Source {
                key: format!("s{i:06}"),
                floor: -7,
                x: 10,
                y: 10,
                points: (0..points)
                    .map(|j| spawn::Point {
                        weight: None,
                        creature: 0,
                        x: 10 + (j % 8) as u16,
                        y: 10,
                        direction: Direction::North,
                        respawn_ms: spawn::MIN_RESPAWN_MS,
                        boss_policy: None,
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn limit(table: &spawn::Table) -> bool {
    matches!(spawn::validate(table, &world()), Err(Error::Limit(_)))
}

#[test]
fn bounds_hold_at_their_maximum_and_refuse_one_more() -> TestResult {
    // CREATUREAI0-RL-03: points per source.
    assert!(spawn::validate(&table(1, spawn::MAX_POINTS_PER_SOURCE), &world()).is_ok());
    assert!(limit(&table(1, spawn::MAX_POINTS_PER_SOURCE + 1)));
    // CREATUREAI0-RL-02: sources.
    let at_max = table(spawn::MAX_SOURCES, 1);
    assert!(spawn::validate(&at_max, &world()).is_ok());
    let mut over = at_max.clone();
    over.sources.push(spawn::Source {
        key: "z".into(),
        ..at_max.sources[0].clone()
    });
    assert!(limit(&over));
    // CREATUREAI0-RL-01: points, with the full-size table round-tripping inside the raw cap.
    let full = table(
        spawn::MAX_POINTS / spawn::MAX_POINTS_PER_SOURCE,
        spawn::MAX_POINTS_PER_SOURCE,
    );
    assert_eq!(full.point_count(), spawn::MAX_POINTS);
    assert!(spawn::validate(&full, &world()).is_ok());
    let raw = spawn::encode(&full);
    assert!(raw.len() <= spawn::MAX_RAW_BYTES);
    assert_eq!(spawn::decode(&raw, &world())?, full);
    let mut over = full.clone();
    over.sources.push(spawn::Source {
        key: "z".into(),
        points: full.sources[0].points[..1].to_vec(),
        ..full.sources[0].clone()
    });
    assert!(limit(&over));
    assert!(matches!(
        spawn::decode(&spawn::encode(&over), &world()),
        Err(Error::Limit(_))
    ));
    // CREATUREAI0-RL-13: respawn delay.
    for (ms, ok) in [
        (spawn::MIN_RESPAWN_MS - 1, false),
        (spawn::MIN_RESPAWN_MS, true),
        (spawn::MAX_RESPAWN_MS, true),
        (spawn::MAX_RESPAWN_MS + 1, false),
    ] {
        let mut t = table(1, 1);
        t.sources[0].points[0].respawn_ms = ms;
        assert_eq!(spawn::validate(&t, &world()).is_ok(), ok, "{ms}");
    }
    Ok(())
}

fn shard(points: usize, respawn_ms: u32) -> Vec<u8> {
    let points: Vec<_> = (0..points)
        .map(|_| {
            serde_json::json!({
                "cell": {"floor": 7, "x": 1, "y": 1},
                "creature": "oteryn:creature.rat",
                "direction": "north",
                "respawn_ms": respawn_ms,
            })
        })
        .collect();
    serde_json::json!({
        "coordinate_frame": "global-target-2026-09-27",
        "family": "Spawn.Source",
        "records": [{"declaration": {
            "centre": {"floor": 7, "x": 1, "y": 1},
            "identity": {"key": "oteryn:spawn.x"},
            "points": points,
        }}],
    })
    .to_string()
    .into_bytes()
}

const COBRA_SCOUT: &str = "oteryn:creature.cobra_scout";

fn cobra_scout_families() -> Result<Families, Error> {
    let mut families = Families::default();
    families.teleports.insert((5, 1, 7), (300, 40, 6));
    families.add_creatures(
        serde_json::json!({
            "family": "Creature",
            "records": [{
                "definition": {"identity": {"key": COBRA_SCOUT}},
                "authoring": {"profile": {
                    "details": {
                        "spawn_eligibility": {"period": "All"},
                        "system_eligibility": {"reward_boss": false}
                    },
                    "encounters": [{
                        "family": "Encounter",
                        "key": "oteryn:encounter.cobra_bastion",
                        "revision": "definition-r1"
                    }]
                }}
            }]
        })
        .to_string()
        .as_bytes(),
    )?;
    Ok(families)
}

#[test]
fn spawn_placement_ownership_allows_world_spawn_for_encounter_creature() -> TestResult {
    let mut families = cobra_scout_families()?;
    let mut spawns: serde_json::Value = serde_json::from_slice(&shard(1, 60_000))?;
    spawns["records"][0]["declaration"]["points"][0]["creature"] = COBRA_SCOUT.into();
    spawns["records"][0]["declaration"]["points"][0]["owner"] = "World".into();
    families.add_spawns(&serde_json::to_vec(&spawns)?)?;

    let (regions, palette) = (regions()?, palette());
    let compiled = compile(&input(&regions, &palette, &families), &Resolver)?;
    let bundle = bundle::read(&compiled.bytes)?;
    assert!(
        compiled.spawns.dropped.is_empty(),
        "{:?}",
        compiled.spawns.dropped
    );
    assert_eq!(bundle.spawns.point_count(), 1);
    let point = &bundle.spawns.sources[0].points[0];
    assert_eq!(
        bundle.spawns.creatures[point.creature as usize].key,
        COBRA_SCOUT
    );
    assert_eq!((point.x, point.y, point.respawn_ms), (1, 1, 60_000));
    Ok(())
}

#[test]
fn spawn_placement_ownership_keeps_encounter_points_out_of_world_bundle() -> TestResult {
    let mut families = cobra_scout_families()?;
    let mut spawns: serde_json::Value = serde_json::from_slice(&shard(2, 60_000))?;
    let points = &mut spawns["records"][0]["declaration"]["points"];
    points[0]["creature"] = COBRA_SCOUT.into();
    points[1]["creature"] = COBRA_SCOUT.into();
    points[1]["cell"]["x"] = 8.into();
    points[1]["owner"] = "Encounter".into();
    spawns["records"][0]["declaration"]["points"][0]["owner"] = "World".into();
    families.add_spawns(&serde_json::to_vec(&spawns)?)?;

    let (regions, palette) = (regions()?, palette());
    let compiled = compile(&input(&regions, &palette, &families), &Resolver)?;
    let bundle = bundle::read(&compiled.bytes)?;
    assert_eq!(bundle.spawns.point_count(), 1);
    assert_eq!(bundle.spawns.sources[0].points[0].x, 1);
    assert_eq!(compiled.spawns.dropped.len(), 1);
    let dropped = &compiled.spawns.dropped[0];
    assert_eq!(dropped.cell, (8, 1, 7));
    assert_eq!(dropped.reason, SpawnReason::EncounterBound);
    Ok(())
}

#[test]
fn the_source_shard_checks_its_bounds_before_it_holds_anything() {
    let add = |points, ms| Families::default().add_spawns(&shard(points, ms));
    assert!(add(spawn::MAX_POINTS_PER_SOURCE, 1_000).is_ok());
    assert!(matches!(
        add(spawn::MAX_POINTS_PER_SOURCE + 1, 1_000),
        Err(Error::Limit(_))
    ));
    assert!(add(1, spawn::MAX_RESPAWN_MS).is_ok());
    assert!(matches!(
        add(1, spawn::MAX_RESPAWN_MS + 1),
        Err(Error::Limit(_))
    ));
    assert!(matches!(add(1, 999), Err(Error::Limit(_))));
    assert!(add(0, 1_000).is_err());
}

#[test]
fn boss_spawn1_policy_loader_rejects_invalid_and_ambiguous_policies() -> TestResult {
    use serde_json::json;
    for policy in [
        json!({"respawn":{"min_s":0,"max_s":1}}),
        json!({"respawn":{"min_s":2,"max_s":1}}),
        json!({"respawn":{"min_s":1,"max_s":0}}),
        json!({"at_reset":{"chance":{"numerator":2,"denominator":1}}}),
        json!({"at_reset":{"chance":{"numerator":1,"denominator":0}}}),
        json!({"at_reset":{"chance":0.5}}),
        json!({"respawn":{"min_s":1,"max_s":2},"at_reset":{"chance":{"numerator":1,"denominator":2}}}),
        json!({"respawn":{"min_s":1,"max_s":2,"chance":1}}),
    ] {
        let mut value: serde_json::Value = serde_json::from_slice(&shard(1, 0))?;
        value["records"][0]["declaration"]["points"][0]["boss_policy"] = policy.clone();
        assert!(
            Families::default()
                .add_spawns(&serde_json::to_vec(&value)?)
                .is_err(),
            "{policy}"
        );
    }
    for policy in [
        json!({"respawn":{"min_s":1,"max_s":2}}),
        json!({"at_reset":{"chance":{"numerator":1,"denominator":2}}}),
        json!({"at_reset":{"chance":{"numerator":0,"denominator":1}}}),
    ] {
        let mut value: serde_json::Value = serde_json::from_slice(&shard(1, 0))?;
        value["records"][0]["declaration"]["points"][0]["boss_policy"] = policy;
        let mut families = Families::default();
        families.add_spawns(&serde_json::to_vec(&value)?)?;
        families
            .creatures
            .insert("oteryn:creature.rat".into(), creature("All", false, false));
        let (regions, palette) = (regions()?, palette());
        assert!(
            realize_spawns(&input(&regions, &palette, &families), &Resolver).is_err(),
            "ordinary creature with boss policy"
        );
        families
            .creatures
            .insert("oteryn:creature.rat".into(), creature("All", true, false));
        let (table, report) = realize_spawns(&input(&regions, &palette, &families), &Resolver)?;
        assert_eq!(report.realized_points, 1);
        let bytes = spawn::encode(&table);
        assert_eq!(spawn::decode(&bytes, &world())?, table);
        let mut malformed = table.clone();
        malformed.sources[0].points[0].respawn_ms = 1000;
        assert!(spawn::validate(&malformed, &world()).is_err());
        families
            .creatures
            .insert("oteryn:creature.rat".into(), creature("All", true, true));
        assert!(
            realize_spawns(&input(&regions, &palette, &families), &Resolver).is_err(),
            "an explicit policy cannot admit an encounter-bound boss"
        );
    }
    Ok(())
}

#[test]
fn boss_spawn_world_points_reach_bundle_at_fixed_cells() -> TestResult {
    use oteryn_world_bundle_compiler::source;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut families = Families::default();
    for shard in source::shards(&root.join("content/world/spawns"), "spawns-")? {
        families.add_spawns(&shard)?;
    }
    let regions: std::collections::BTreeSet<_> = families
        .spawns
        .iter()
        .flat_map(|source| &source.points)
        .filter(|point| point.boss_policy.is_some())
        .map(|point| (point.cell.0 / 256, point.cell.1 / 256))
        .collect();
    let regions: Vec<_> = regions.into_iter().collect();
    let project = source::project_regions(&root, &regions)?;
    let (registry, palette) = source::registry(&root, &project)?;
    let (table, _) = realize_spawns(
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
    let mut checked = 0;
    for source in &project.families.spawns {
        for point in source
            .points
            .iter()
            .filter(|point| point.boss_policy.is_some())
        {
            let compiled = table
                .sources
                .iter()
                .find(|row| row.key == source.key)
                .ok_or("boss source dropped")?;
            assert!(
                compiled.points.iter().any(|row| row.x == point.cell.0
                    && row.y == point.cell.1
                    && i16::from(compiled.floor) == -i16::from(point.cell.2)
                    && table.creatures[row.creature as usize].key == point.creature
                    && row.boss_policy == point.boss_policy),
                "boss point dropped: {}",
                point.creature
            );
            checked += 1;
        }
    }
    // Includes Shard of Corruption from world-monster.xml:190614–190616 and the
    // Crystal 201189f8 Gorga, Clavius, Adlerauge, and Michael the Stalwart points.
    // Includes the fixed Renegade Orc at (33059, 31299, 7) and the seven
    // Inquisition seal bosses.
    assert_eq!(checked, 56);
    Ok(())
}

#[test]
fn crystal_revision_monsters_reach_the_bundle_at_donor_cells() -> TestResult {
    use oteryn_world_bundle_compiler::source;
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let regions = [
        (127, 125),
        (128, 128),
        (130, 127),
        (130, 128),
        (132, 124),
        (132, 125),
    ];
    let project = source::project_regions(root, &regions)?;
    let (registry, palette) = source::registry(root, &project)?;
    let (table, report) = realize_spawns(
        &Input {
            regions: &project.regions,
            palette: &palette,
            identity: Identity::default(),
            world: source::world_extent(root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &project.families,
        },
        &registry,
    )?;
    let sources = table
        .sources
        .iter()
        .filter(|source| source.key.starts_with("oteryn:spawn.crystal_201189f8."))
        .collect::<Vec<_>>();
    assert_eq!(sources.len(), 386, "Crystal revision source groups");
    assert_eq!(
        sources
            .iter()
            .map(|source| source.points.len())
            .sum::<usize>(),
        674,
        "Crystal revision map-bound points"
    );
    for declared in project
        .families
        .spawns
        .iter()
        .filter(|row| row.key.starts_with("oteryn:spawn.crystal_201189f8."))
    {
        let compiled = sources
            .iter()
            .find(|row| row.key == declared.key)
            .ok_or("Crystal spawn source dropped")?;
        assert_eq!(compiled.points.len(), declared.points.len());
        for (point, expected) in compiled.points.iter().zip(&declared.points) {
            assert_eq!(
                (point.x, point.y, compiled.floor),
                (
                    expected.cell.0,
                    expected.cell.1,
                    -i8::try_from(expected.cell.2)?
                )
            );
            assert_eq!(
                table.creatures[point.creature as usize].key,
                expected.creature
            );
            assert_eq!(point.direction, expected.direction);
            assert_eq!(point.respawn_ms, expected.respawn_ms);
            assert_eq!(point.boss_policy, expected.boss_policy);
        }
    }
    for (name, count) in [
        ("common_beetle", 17),
        ("gorga", 1),
        ("grove_guardian", 3),
        ("herd_weevil", 23),
        ("rootthing_cocoon", 28),
    ] {
        let key = format!("oteryn:creature.{name}");
        assert_eq!(
            sources
                .iter()
                .flat_map(|source| &source.points)
                .filter(|point| table.creatures[point.creature as usize].key == key)
                .count(),
            count,
            "{key}"
        );
    }
    let dropped = report
        .dropped
        .iter()
        .filter(|point| point.source.starts_with("oteryn:spawn.crystal_201189f8."))
        .collect::<Vec<_>>();
    assert!(dropped.is_empty(), "{dropped:?}");
    Ok(())
}

#[test]
fn ancient_tombs_pharaohs_are_realized_at_their_source_spawn_points() -> TestResult {
    use oteryn_world_bundle_compiler::source;
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let pharaohs = [
        ("dipthrah", 33097, 32589, 15),
        ("mahrdis", 33191, 32957, 15),
        ("morguthis", 33172, 32694, 14),
        ("omruc", 33201, 33001, 14),
        ("rahemos", 33076, 32780, 14),
        ("thalas", 33396, 32839, 14),
        ("vashresamun", 33121, 32655, 15),
    ];
    let regions = pharaohs
        .iter()
        .map(|&(_, x, y, _)| (x / 256, y / 256))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let project = source::project_regions(root, &regions)?;
    let (resolver, palette) = source::registry(root, &project)?;
    let input = Input {
        regions: &project.regions,
        palette: &palette,
        identity: Identity::default(),
        world: source::world_extent(root)?,
        build_class: BuildClass::NonProduction,
        draft_areas: Vec::new(),
        families: &project.families,
    };
    let (table, report) = realize_spawns(&input, &resolver)?;
    for (name, x, y, floor) in pharaohs {
        let key = format!("oteryn:creature.{name}");
        let expected = spawn::BossPolicy::Respawn {
            min_s: 90,
            max_s: 90,
        };
        assert!(
            table.sources.iter().any(|s| s.floor == -floor
                && s.points.iter().any(|p| p.x == x
                    && p.y == y
                    && p.boss_policy == Some(expected)
                    && table.creatures[p.creature as usize].key == key)),
            "source spawn {key} was refused: {:?}",
            report
                .dropped
                .iter()
                .filter(|p| p.creature == key)
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}

#[test]
fn crystal_public_quest_bosses_keep_their_fixed_spawn_clocks() -> TestResult {
    use oteryn_world_bundle_compiler::source;

    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let bosses = [
        ("ashmunrah", 33179, 32888, 11, 90),
        ("black_knight", 32874, 31946, 11, 80),
        ("boogey", 32749, 31457, 3, 90),
        ("dirtbeard", 32747, 31460, 5, 90),
        ("doctor_perhaps", 32749, 31452, 6, 90),
        ("enusat_the_onyx_wing", 33801, 31548, 8, 60),
        ("evil_mastermind", 32752, 31458, 1, 90),
        ("mephiles", 32760, 31458, 4, 90),
        ("monstor", 32754, 31459, 2, 90),
    ];
    let regions = bosses
        .iter()
        .map(|&(_, x, y, _, _)| (x / 256, y / 256))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let project = source::project_regions(root, &regions)?;
    let (resolver, palette) = source::registry(root, &project)?;
    let input = Input {
        regions: &project.regions,
        palette: &palette,
        identity: Identity::default(),
        world: source::world_extent(root)?,
        build_class: BuildClass::NonProduction,
        draft_areas: Vec::new(),
        families: &project.families,
    };
    let (table, _) = realize_spawns(&input, &resolver)?;
    for (name, x, y, floor, seconds) in bosses {
        let key = format!("oteryn:creature.{name}");
        let policy = spawn::BossPolicy::Respawn {
            min_s: seconds,
            max_s: seconds,
        };
        let clocks = table
            .sources
            .iter()
            .flat_map(|source| {
                source
                    .points
                    .iter()
                    .filter(|p| table.creatures[p.creature as usize].key == key)
                    .map(|point| (point.x, point.y, source.floor, point.boss_policy))
            })
            .collect::<Vec<_>>();
        assert_eq!(clocks, [(x, y, -floor, Some(policy))], "{key}");
    }
    Ok(())
}
