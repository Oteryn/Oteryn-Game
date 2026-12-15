//! World Project to server World Bundle compilation (ADR-0021 §4.2-§4.6).
//!
//! The placements are checked against the Transition.Teleport and House families
//! ([`crate::project`]); [`parity`] reports every teleport and house disagreement at once, and
//! [`equivalence`] proves a compiled bundle tile by tile against its source.

use std::collections::{BTreeMap, BTreeSet};

use crate::Error;
use crate::b3::{self, Region};
use crate::bundle::{
    self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
};
use crate::npc;
use crate::project::{CreatureFacts, Families, LegacyPosition};
use crate::sector::{Item, Tile};
use crate::spawn;

pub mod layers;
pub mod subareas;

/// What a palette key of the World Project resolves to in the pinned content revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Resolved(Family, u32),
    /// One of the provisional donor keys (ADR-0021 §4.5).
    Provisional,
    Unknown,
}

/// `Sync` so that [`compile`] and [`equivalence`] can read the families on their own thread.
pub trait KeyResolver: Sync {
    fn resolve(&self, key: &str) -> Resolution;

    /// The terrain semantics of a resolved key (format v2): `Some` for a route to a Terrain
    /// record, `None` for a WorldObject route or a plain Item. Fails closed when a Terrain
    /// record is not classified well enough to write.
    fn terrain(&self, key: &str) -> Result<Option<Terrain>, Error>;

    /// Whether the key is a floor-change object (stairs, ramps, holes): a catalogue
    /// `floor_change` that is KNOWN and not `none`. UNKNOWN is not a floor change.
    fn floor_change(&self, key: &str) -> bool;

    /// Whether a resolved Item key blocks movement in the game server's bundle collision index
    /// (`map/boot.rs`): an Item without a native profile saying `blocks_movement` false does.
    /// Read only for the NPC and travel cell checks (format v4); a resolver without profiles
    /// blocks every Item.
    fn solid(&self, _key: &str) -> bool {
        true
    }

    /// Whether a native profile states that the Item blocks movement. The game server keeps
    /// that value; it derives walkability from the Terrain only when the profile says nothing.
    fn solid_stated(&self, _key: &str) -> bool {
        false
    }

    /// Whether the key routes to a `border` Terrain record whose catalogue `walkable` fact is
    /// KNOWN true: the game server's `terrain_floor` lets such a border carry no solidity. The
    /// bundle does not carry a border's `walkable`, so the compiler asks the catalogue.
    fn walkable_border(&self, _key: &str) -> bool {
        false
    }
    /// A closed source-qualified static map surface needs the runtime semantics
    /// named by this capability. An arbitrary key or common terrain does not.
    fn source_static_surface(&self, _key: &str) -> bool {
        false
    }
}
fn identity_for_bundle(
    identity: &Identity,
    palette: &[PaletteEntry],
    resolver: &dyn KeyResolver,
    spawns: &spawn::Table,
) -> Identity {
    let mut identity = identity.clone();
    let required = "source-static-surfaces-v1";
    if palette
        .iter()
        .any(|entry| resolver.source_static_surface(&entry.key))
        && !identity
            .required_capabilities
            .iter()
            .any(|value| value == required)
    {
        identity.required_capabilities.push(required.into());
    }
    if spawns
        .sources
        .iter()
        .flat_map(|source| &source.points)
        .any(|point| point.weight.is_some())
    {
        // Tag 3 does not exist in runtime 4. Preserve explicitly newer versions
        // and leave malformed versions for manifest validation to reject.
        if identity
            .min_runtime_version
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            && identity
                .min_runtime_version
                .parse::<u32>()
                .is_ok_and(|version| version < 5)
        {
            identity.min_runtime_version = "5".into();
        }
        if !identity
            .required_capabilities
            .iter()
            .any(|value| value == bundle::WEIGHTED_SPAWN_CAPABILITY)
        {
            identity
                .required_capabilities
                .push(bundle::WEIGHTED_SPAWN_CAPABILITY.into());
        }
    }
    identity.required_capabilities.sort();
    identity
}

pub struct Input<'a> {
    /// B3 region files, in any order.
    pub regions: &'a [Vec<u8>],
    /// The `palette` list of the placements `index.json`.
    pub palette: &'a [String],
    pub identity: Identity,
    pub world: Extent,
    pub build_class: BuildClass,
    pub draft_areas: Vec<String>,
    pub families: &'a Families,
}

/// A provisional entry skipped in a non-production build, at its native position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub x: u16,
    pub y: u16,
    pub floor: i8,
    pub key: String,
}

pub struct Compiled {
    pub bytes: Vec<u8>,
    pub digest: [u8; 32],
    pub diagnostics: Vec<Diagnostic>,
    /// Zero-destination teleport attributes dropped (ADR-0021 §4.5), at native positions.
    pub dropped_teleports: Vec<(u16, u16, i8)>,
    pub spawns: SpawnReport,
    pub npcs: NpcReport,
}

/// How a map `teleport` attribute compares with the Transition.Teleport family (ADR-0021 §4.5,
/// ruling #162 5910173902 Q3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Teleport {
    /// A record from this tile to the same destination.
    Matched,
    /// Destination (0,0,0): not a teleport; the attribute is dropped with a diagnostic.
    ZeroDestination,
    /// A real destination and no record from this tile: compilation fails.
    NoRecord,
    /// A record from this tile to another destination: compilation fails.
    Mismatch,
}

fn teleport(families: &Families, from: LegacyPosition, to: LegacyPosition) -> Teleport {
    // A record from this tile decides first: a (0,0,0) attribute on a Transition tile is a
    // mismatch, never a silent drop.
    match families.teleports.get(&from) {
        Some(record) if *record == to => Teleport::Matched,
        Some(_) => Teleport::Mismatch,
        None if to == (0, 0, 0) => Teleport::ZeroDestination,
        None => Teleport::NoRecord,
    }
}

/// The parity report of a World Project against its families (ADR-0021 §4.5, §4.6): every
/// disagreement at once, where [`compile`] stops at the first failing one. Positions are in
/// the project frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Parity {
    pub tiles: usize,
    pub entries: usize,
    pub teleport_attributes: usize,
    pub teleports_matched: usize,
    /// Dropped with a diagnostic; not a release blocker.
    pub zero_destination: Vec<LegacyPosition>,
    /// `(from, to)` with no record from `from`; each fails compilation.
    pub no_record: Vec<(LegacyPosition, LegacyPosition)>,
    /// `(from, to)` whose record goes elsewhere; each fails compilation.
    pub mismatched: Vec<(LegacyPosition, LegacyPosition)>,
    /// Records whose `from` tile carries no teleport attribute; each fails compilation.
    pub records_without_attribute: Vec<LegacyPosition>,
    /// Tiles per house id that the House family does not have; each fails compilation.
    pub unknown_houses: BTreeMap<u32, usize>,
    pub max_tile_top_level_entries: usize,
    pub max_tile_entries: usize,
    /// Longest `text` or `description`, in bytes.
    pub max_text_bytes: usize,
}

/// Decodes every region and compares it with `families` without resolving keys.
pub fn parity(regions: &[Vec<u8>], families: &Families) -> Result<Parity, Error> {
    let (mut report, mut budget) = (Parity::default(), bundle::BUNDLE_BUDGET);
    let mut seen = BTreeSet::new();
    for data in regions {
        let region = b3::decode_region(data, bundle::TILE_LIMITS, &mut budget)?;
        for tile in region.sectors.iter().flat_map(|(_, _, tiles)| tiles) {
            report.tiles += 1;
            report.entries += tile.items.len();
            let top = tile.items.iter().filter(|item| item.depth == 0).count();
            report.max_tile_top_level_entries = report.max_tile_top_level_entries.max(top);
            report.max_tile_entries = report.max_tile_entries.max(tile.items.len());
            for item in &tile.items {
                for text in [&item.attrs.text, &item.attrs.description]
                    .into_iter()
                    .flatten()
                {
                    report.max_text_bytes = report.max_text_bytes.max(text.len());
                }
            }
            if tile.house != 0 && !families.houses.contains(&tile.house) {
                *report.unknown_houses.entry(tile.house).or_default() += 1;
            }
            let from = (tile.x, tile.y, region.z);
            for to in tile.items.iter().filter_map(|item| item.attrs.teleport) {
                report.teleport_attributes += 1;
                seen.insert(from);
                match teleport(families, from, to) {
                    Teleport::Matched => report.teleports_matched += 1,
                    Teleport::ZeroDestination => report.zero_destination.push(from),
                    Teleport::NoRecord => report.no_record.push((from, to)),
                    Teleport::Mismatch => report.mismatched.push((from, to)),
                }
            }
        }
    }
    report.records_without_attribute = families
        .teleports
        .keys()
        .filter(|from| !seen.contains(*from))
        .copied()
        .collect();
    report.zero_destination.sort_unstable();
    report.no_record.sort_unstable();
    report.mismatched.sort_unstable();
    Ok(report)
}

/// The palette indices that the regions place, contents of containers included.
pub fn placed_palette(regions: &[Vec<u8>]) -> Result<BTreeSet<u32>, Error> {
    let mut budget = bundle::BUNDLE_BUDGET;
    let mut placed = BTreeSet::new();
    for data in regions {
        let region = b3::decode_region(data, bundle::TILE_LIMITS, &mut budget)?;
        for tile in region.sectors.iter().flat_map(|(_, _, tiles)| tiles) {
            placed.extend(tile.items.iter().map(|item| item.palette));
        }
    }
    Ok(placed)
}

/// Why a spawn point is not written to the bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum SpawnReason {
    /// The creature key is not an admitted creature definition.
    UnboundCreature,
    /// A boss or reward boss: BOSS-RAID-0's, never realized by a spawn.
    Boss,
    /// Bound to an Encounter (E3): never realized by a spawn.
    EncounterBound,
    /// The cell is outside the World.
    OutsideWorld,
    /// No tile at the cell.
    NoTile,
    /// A tile without a walkable ground.
    NoGround,
    NotWalkable,
    ProtectionZone,
    FloorChange,
    Teleport,
    /// The ground's terrain record is not classified yet (content lane).
    UnclassifiedTerrain,
}

/// One point that is not written, at its project-frame cell.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DroppedPoint {
    pub source: String,
    pub creature: String,
    pub cell: LegacyPosition,
    pub reason: SpawnReason,
}

/// The spawn part of the parity report (CREATURE-AI-0 §6.1): what the family held, what the
/// bundle realizes, and every point left out with its reason.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct SpawnReport {
    pub sources: usize,
    pub points: usize,
    pub realized_sources: usize,
    pub realized_points: usize,
    /// Realized points of a creature whose period is not `All`: compiled, outside the
    /// activation set.
    pub inactive_points: usize,
    pub dropped: Vec<DroppedPoint>,
}

impl SpawnReport {
    pub fn count(&self, reason: SpawnReason) -> usize {
        self.dropped.iter().filter(|d| d.reason == reason).count()
    }
}

/// What the compiler knows of one cell of a spawn point.
#[derive(Clone, Copy, Debug, Default)]
struct CellFacts {
    tile: bool,
    ground: Option<bool>,
    pz: bool,
    floor_change: bool,
    teleport: bool,
    unclassified: bool,
    /// A top-level entry is a `wall` Terrain (format v4, NPC-PLACE-1 §5 item 2).
    wall: bool,
    /// A top-level entry is an Item the game server's collision index calls solid.
    block_solid: bool,
    /// The tile carries a nonzero house id.
    house: bool,
}

/// OTBM `TILESTATE_PROTECTIONZONE`.
pub(crate) const FLAG_PROTECTION_ZONE: u32 = 1;

/// Cell facts by project-frame position.
type Facts = BTreeMap<LegacyPosition, CellFacts>;

/// Facts of every wanted project-frame cell, from the regions and the key resolver. A terrain
/// record that is not classified yet marks its cell `unclassified` instead of failing, so the
/// parity report can list it; [`compile`] fails on it before this point.
fn cell_facts(
    input: &Input<'_>,
    resolver: &dyn KeyResolver,
    wanted: &BTreeSet<LegacyPosition>,
) -> Result<Facts, Error> {
    let (mut facts, mut budget) = (BTreeMap::new(), bundle::BUNDLE_BUDGET);
    if wanted.is_empty() {
        return Ok(facts);
    }
    let kinds: Vec<_> = input
        .palette
        .iter()
        .map(|key| match resolver.resolve(key) {
            Resolution::Resolved(family, _) => Some((
                resolver.terrain(key),
                resolver.floor_change(key),
                (family == Family::Item || resolver.solid_stated(key)) && resolver.solid(key),
                resolver.solid_stated(key),
                resolver.walkable_border(key),
            )),
            _ => None,
        })
        .collect();
    // The wanted cells as one bit per cell of each sector that holds one. Every region is
    // still decoded and checked; only the tiles of those sectors are looked at.
    let size = crate::sector::SECTOR_SIZE;
    let bit = |x: u16, y: u16| usize::from(y % size) * usize::from(size) + usize::from(x % size);
    let mut sectors = BTreeMap::<(u8, u16, u16), [u64; 16]>::new();
    for &(x, y, z) in wanted {
        let at = bit(x, y);
        sectors.entry((z, x / size, y / size)).or_default()[at / 64] |= 1 << (at % 64);
    }
    for data in input.regions {
        let region = b3::decode_region(data, bundle::TILE_LIMITS, &mut budget)?;
        for (sx, sy, tiles) in &region.sectors {
            let Some(cells) = sectors.get(&(region.z, *sx, *sy)) else {
                continue;
            };
            for tile in tiles {
                let at = bit(tile.x, tile.y);
                if cells[at / 64] & (1 << (at % 64)) == 0 {
                    continue;
                }
                let at = (tile.x, tile.y, region.z);
                let mut cell = CellFacts {
                    tile: true,
                    pz: tile.flags & FLAG_PROTECTION_ZONE != 0,
                    teleport: input.families.teleports.contains_key(&at),
                    house: tile.house != 0,
                    ..CellFacts::default()
                };
                for item in &tile.items {
                    if matches!(item.attrs.teleport, Some(to) if to != (0, 0, 0)) {
                        cell.teleport = true;
                    }
                    let Some(Some((terrain, change, solid, stated, border))) =
                        kinds.get(item.palette as usize)
                    else {
                        continue;
                    };
                    cell.floor_change |= *change;
                    let top = item.depth == 0;
                    // The game server's `terrain_floor`: the World's grounds, and borders the
                    // catalogue proves walkable, are Item entries without a solidity fact that do
                    // not block by themselves (`map/facts.rs`).
                    let floor = matches!(terrain, Ok(Some(t)) if match t.kind {
                        bundle::TerrainKind::Ground => true,
                        bundle::TerrainKind::Border => *border,
                        _ => false,
                    });
                    cell.block_solid |= top && *solid && (*stated || !floor);
                    match terrain {
                        Err(_) => cell.unclassified = true,
                        Ok(Some(terrain)) if terrain.kind == bundle::TerrainKind::Ground => {
                            let walkable = terrain.walkable == Some(true);
                            cell.ground = Some(cell.ground.unwrap_or(false) | walkable);
                        }
                        Ok(Some(terrain)) if terrain.kind == bundle::TerrainKind::Wall => {
                            cell.wall |= top;
                        }
                        Ok(_) => {}
                    }
                }
                facts.insert(at, cell);
            }
        }
    }
    Ok(facts)
}

/// The facts of every cell the spawn, NPC and subarea families read, from one pass over the
/// regions. Each family looks up only its own cells, which hold the facts `cell_facts` gives
/// for that family's cells alone.
fn family_facts(input: &Input<'_>, resolver: &dyn KeyResolver) -> Result<Facts, Error> {
    let mut wanted = spawn_cells(input.families);
    wanted.extend(npc_cells(input.families));
    wanted.extend(subareas::cells(input));
    cell_facts(input, resolver, &wanted)
}

/// Only World placements need cell facts.
fn spawn_cells(families: &Families) -> BTreeSet<LegacyPosition> {
    families
        .spawns
        .iter()
        .flat_map(|source| &source.points)
        .filter(|point| point.owner != Some(crate::project::SpawnOwner::Encounter))
        .map(|point| point.cell)
        .collect()
}

/// The cells of every NPC placement and travel destination.
fn npc_cells(families: &Families) -> BTreeSet<LegacyPosition> {
    families
        .npc_placements
        .iter()
        .map(|p| p.cell)
        .chain(families.routes.iter().map(|r| r.destination))
        .collect()
}

/// Realizes the spawn family against the cells it stands on: the table the bundle holds and
/// the report of every point left out.
pub fn realize_spawns(
    input: &Input<'_>,
    resolver: &dyn KeyResolver,
) -> Result<(spawn::Table, SpawnReport), Error> {
    spawns_with(input, resolver, None)
}

/// [`realize_spawns`], reading the cells from `facts` when given (`family_facts`).
fn spawns_with(
    input: &Input<'_>,
    resolver: &dyn KeyResolver,
    facts: Option<&Facts>,
) -> Result<(spawn::Table, SpawnReport), Error> {
    let families = input.families;
    let owned;
    let facts = match facts {
        Some(facts) => facts,
        None => {
            owned = cell_facts(input, resolver, &spawn_cells(families))?;
            &owned
        }
    };
    let mut report = SpawnReport {
        sources: families.spawns.len(),
        points: families.spawns.iter().map(|s| s.points.len()).sum(),
        ..SpawnReport::default()
    };
    // Kept points per source key, and the creature definitions they use.
    let mut kept: BTreeMap<
        &str,
        (
            &crate::project::SpawnSource,
            Vec<&crate::project::SpawnPoint>,
        ),
    > = BTreeMap::new();
    let mut creatures: BTreeMap<&str, &CreatureFacts> = BTreeMap::new();
    let mut keys = BTreeSet::new();
    for source in &families.spawns {
        if !keys.insert(source.key.as_str()) {
            return Err(Error::Format(format!(
                "spawn source key {} given twice",
                source.key
            )));
        }
        let mut points = Vec::with_capacity(source.points.len());
        for point in &source.points {
            use crate::project::SpawnOwner;
            if point.owner == Some(SpawnOwner::Encounter) {
                report.dropped.push(DroppedPoint {
                    source: source.key.clone(),
                    creature: point.creature.clone(),
                    cell: point.cell,
                    reason: SpawnReason::EncounterBound,
                });
                continue;
            }
            let encounter_bound =
                |creature: &CreatureFacts| point.owner.is_none() && creature.encounter_bound;
            if point.weight.is_some()
                && families
                    .creatures
                    .get(&point.creature)
                    .is_none_or(|creature| creature.boss || encounter_bound(creature))
            {
                return Err(Error::Format(format!(
                    "weighted spawn {} requires an ordinary creature: {}",
                    source.key, point.creature
                )));
            }
            if let Some(creature) = families.creatures.get(&point.creature)
                && point.boss_policy.is_some()
                && (!creature.boss || encounter_bound(creature))
            {
                return Err(Error::Format(
                    "boss policy requires an open-world boss".into(),
                ));
            }
            let (x, y, z) = point.cell;
            // The pinned Crystal mainland Koshei encounter is a repeating
            // quest spawn. Its corpse is the target of the amulet action.
            let koshei_respawn = source.key == "oteryn:spawn.x33271_y32406_z12"
                && source.centre == (33271, 32406, 12)
                && source.points.len() == 1
                && point.creature == "oteryn:creature.koshei_the_deathless"
                && point.cell == (33271, 32406, 12)
                && point.respawn_ms == 15_000;
            let reason = match families.creatures.get(&point.creature) {
                None => Some(SpawnReason::UnboundCreature),
                Some(creature)
                    if creature.boss && point.boss_policy.is_none() && !koshei_respawn =>
                {
                    return Err(Error::Format(
                        "boss spawn requires a scheduling policy".into(),
                    ));
                }
                Some(creature) if encounter_bound(creature) => Some(SpawnReason::EncounterBound),
                Some(creature) => {
                    let cell = facts.get(&point.cell).copied().unwrap_or_default();
                    let reason = if !input.world.contains(x, y, native_floor(z)?) {
                        Some(SpawnReason::OutsideWorld)
                    } else if !cell.tile {
                        Some(SpawnReason::NoTile)
                    } else if cell.unclassified {
                        Some(SpawnReason::UnclassifiedTerrain)
                    } else if cell.ground.is_none() {
                        Some(SpawnReason::NoGround)
                    } else if cell.ground == Some(false) {
                        Some(SpawnReason::NotWalkable)
                    } else if cell.pz {
                        Some(SpawnReason::ProtectionZone)
                    } else if cell.floor_change {
                        Some(SpawnReason::FloorChange)
                    } else if cell.teleport {
                        Some(SpawnReason::Teleport)
                    } else {
                        None
                    };
                    if reason.is_none() {
                        creatures.insert(point.creature.as_str(), creature);
                    }
                    reason
                }
            };
            match reason {
                Some(reason) => report.dropped.push(DroppedPoint {
                    source: source.key.clone(),
                    creature: point.creature.clone(),
                    cell: point.cell,
                    reason,
                }),
                None => points.push(point),
            }
        }
        if !points.is_empty() {
            kept.insert(source.key.as_str(), (source, points));
        }
    }
    let index: BTreeMap<&str, u32> = creatures.keys().copied().zip(0u32..).collect();
    let mut table = spawn::Table {
        creatures: creatures
            .iter()
            .map(|(key, facts)| {
                let period = match facts.period.as_str() {
                    "All" => Ok(spawn::Period::All),
                    "Night" => Ok(spawn::Period::Night),
                    other => Err(Error::Format(format!("spawn period `{other}` of {key}"))),
                };
                Ok(spawn::Creature {
                    key: (*key).to_owned(),
                    period: period?,
                })
            })
            .collect::<Result<_, Error>>()?,
        sources: Vec::with_capacity(kept.len()),
    };
    for (key, (source, points)) in kept {
        let (cx, cy, cz) = source.centre;
        let floor = native_floor(cz)?;
        let mut list = Vec::with_capacity(points.len());
        for point in points {
            if creatures[point.creature.as_str()].period != "All" {
                report.inactive_points += 1;
            }
            list.push(spawn::Point {
                creature: index[point.creature.as_str()],
                x: point.cell.0,
                y: point.cell.1,
                direction: point.direction,
                respawn_ms: point.respawn_ms,
                boss_policy: point.boss_policy,
                weight: point.weight,
            });
        }
        report.realized_points += list.len();
        table.sources.push(spawn::Source {
            key: key.to_owned(),
            floor,
            x: cx,
            y: cy,
            points: list,
        });
    }
    report.realized_sources = table.sources.len();
    spawn::validate(&table, &input.world)?;
    Ok((table, report))
}

/// Why an NPC placement (NPC-PLACE-1 §5) or a travel destination (§6) is held. A placement takes
/// the reasons through `SharedCell`, a destination the cell reasons, `SpawnPoint`,
/// `NpcPlacement` and `HouseTile`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub enum HoldReason {
    /// No NPC definition has the key.
    UnboundNpc,
    /// The NPC's Dialogue reference names no Dialogue definition.
    UnresolvedDialogue,
    /// One of the NPC's Service references names no Service definition.
    UnresolvedService,
    NoTile,
    UnclassifiedTerrain,
    NoGround,
    NotWalkable,
    FloorChange,
    Teleport,
    /// A top-level `wall` Terrain entry.
    Wall,
    /// A top-level Item entry the game server's collision index calls solid.
    BlockSolid,
    /// A realized creature spawn point is on the cell.
    SpawnPoint,
    /// Two placements that pass the reasons above stand on one cell.
    SharedCell,
    /// A written NPC placement is on the cell.
    NpcPlacement,
    /// The tile carries a nonzero house id.
    HouseTile,
}

/// One placement left out, at its project-frame cell.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct HeldPlacement {
    pub key: String,
    pub npc: String,
    pub cell: LegacyPosition,
    pub reason: HoldReason,
}

/// One travel route whose destination is held.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct HeldRoute {
    pub service: String,
    pub route: String,
    pub destination: LegacyPosition,
    pub reason: HoldReason,
}

/// The NPC part of the parity and compile output (NPC-PLACE-1 §5, §6).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct NpcReport {
    pub placements: usize,
    pub written: usize,
    /// In family order.
    pub held: Vec<HeldPlacement>,
    pub routes: usize,
    /// In family order.
    pub routes_held: Vec<HeldRoute>,
}

impl NpcReport {
    /// The manifest member `npcs` of `table`, this report and `families`' catalogue.
    pub fn counts(&self, table: &npc::Table, families: &Families) -> bundle::NpcCounts {
        let held: BTreeSet<&str> = self.held.iter().map(|h| h.key.as_str()).collect();
        let routes: BTreeSet<[String; 2]> = self
            .routes_held
            .iter()
            .map(|r| [r.service.clone(), r.route.clone()])
            .collect();
        let mut counts = bundle::NpcCounts {
            npcs: table.npcs.len() as u32,
            placements: table.placement_count() as u32,
            held: held.into_iter().map(str::to_owned).collect(),
            routes_held: routes.into_iter().collect(),
            ..bundle::NpcCounts::default()
        };
        if let Some(digest) = &families.catalogue_sha256 {
            counts.catalogue_sha256.clone_from(digest);
        }
        counts
    }
}

/// The cell reasons of NPC-PLACE-1 §5 item 2, in order.
fn cell_reason(cell: &CellFacts) -> Option<HoldReason> {
    if !cell.tile {
        Some(HoldReason::NoTile)
    } else if cell.unclassified {
        Some(HoldReason::UnclassifiedTerrain)
    } else if cell.ground.is_none() {
        Some(HoldReason::NoGround)
    } else if cell.ground == Some(false) {
        Some(HoldReason::NotWalkable)
    } else if cell.floor_change {
        Some(HoldReason::FloorChange)
    } else if cell.teleport {
        Some(HoldReason::Teleport)
    } else if cell.wall {
        Some(HoldReason::Wall)
    } else if cell.block_solid {
        Some(HoldReason::BlockSolid)
    } else {
        None
    }
}

// A reviewed source contact may occupy a solid object. This changes NPC admission
// only; the tile remains solid to movement and every other terrain hold still applies.
fn npc_contact_cell_reason(mut cell: CellFacts, solid_contact: bool) -> Option<HoldReason> {
    if solid_contact {
        cell.block_solid = false;
    }
    cell_reason(&cell)
}

#[cfg(test)]
#[path = "compile/npc_contact_tests.rs"]
mod npc_contact_tests;

/// The admission rule of the game server's `NpcServiceModel`: the reason it holds `npc`, if any.
fn admission(families: &Families, npc: &str) -> Option<HoldReason> {
    let Some(facts) = families.npcs.get(npc) else {
        return Some(HoldReason::UnboundNpc);
    };
    if facts
        .dialogue
        .as_ref()
        .is_some_and(|dialogue| !families.dialogues.contains(dialogue))
    {
        Some(HoldReason::UnresolvedDialogue)
    } else if facts
        .services
        .iter()
        .any(|service| !families.services.contains(service))
    {
        Some(HoldReason::UnresolvedService)
    } else {
        None
    }
}

/// The NPC keys the game server's `NpcServiceModel` admits, ascending.
pub fn admitted_npcs(families: &Families) -> Vec<&str> {
    families
        .npcs
        .keys()
        .filter(|key| admission(families, key).is_none())
        .map(String::as_str)
        .collect()
}

fn within(world: &Extent, (x, y, z): LegacyPosition, what: &str) -> Result<i8, Error> {
    let floor = native_floor(z)?;
    if world.contains(x, y, floor) {
        Ok(floor)
    } else {
        Err(Error::Bounds(format!(
            "{what} at ({x}, {y}, {z}) is outside the World"
        )))
    }
}

/// Realizes the `Npc.Placement` family and classifies the travel destinations against the cells
/// they stand on and the realized `spawns` (NPC-PLACE-1 §5, §6): the NPC table the bundle holds
/// and the report of every placement and route held. A placement or destination outside the
/// World fails; a held one does not, so the caller decides what the build class allows.
pub fn realize_npcs(
    input: &Input<'_>,
    resolver: &dyn KeyResolver,
    spawns: &spawn::Table,
) -> Result<(npc::Table, NpcReport), Error> {
    npcs_with(input, resolver, spawns, None)
}

/// [`realize_npcs`], reading the cells from `facts` when given (`family_facts`).
fn npcs_with(
    input: &Input<'_>,
    resolver: &dyn KeyResolver,
    spawns: &spawn::Table,
    facts: Option<&Facts>,
) -> Result<(npc::Table, NpcReport), Error> {
    let families = input.families;
    let mut keys = BTreeSet::new();
    let mut floors = Vec::with_capacity(families.npc_placements.len());
    for placement in &families.npc_placements {
        if !keys.insert(placement.key.as_str()) {
            return Err(Error::Format(format!(
                "NPC placement key {} given twice",
                placement.key
            )));
        }
        floors.push(within(&input.world, placement.cell, "NPC placement")?);
    }
    for route in &families.routes {
        within(&input.world, route.destination, "travel destination")?;
    }
    let owned;
    let facts = match facts {
        Some(facts) => facts,
        None => {
            owned = cell_facts(input, resolver, &npc_cells(families))?;
            &owned
        }
    };
    let spawn_cells: BTreeSet<LegacyPosition> = spawns
        .sources
        .iter()
        .flat_map(|source| {
            let z = source.floor.unsigned_abs();
            source.points.iter().map(move |p| (p.x, p.y, z))
        })
        .collect();
    let mut report = NpcReport {
        placements: families.npc_placements.len(),
        routes: families.routes.len(),
        ..NpcReport::default()
    };
    // Items 1-3 first; the placements that pass, per cell.
    let mut reasons: Vec<Option<HoldReason>> = families
        .npc_placements
        .iter()
        .map(|placement| {
            admission(families, &placement.npc)
                .or_else(|| {
                    npc_contact_cell_reason(
                        facts.get(&placement.cell).copied().unwrap_or_default(),
                        families.npc_block_solid_contacts.contains(&placement.key),
                    )
                })
                .or_else(|| {
                    spawn_cells
                        .contains(&placement.cell)
                        .then_some(HoldReason::SpawnPoint)
                })
        })
        .collect();
    let mut passing: BTreeMap<LegacyPosition, usize> = BTreeMap::new();
    for (placement, reason) in families.npc_placements.iter().zip(&reasons) {
        if reason.is_none() {
            *passing.entry(placement.cell).or_default() += 1;
        }
    }
    for (placement, reason) in families.npc_placements.iter().zip(&mut reasons) {
        if reason.is_none() && passing[&placement.cell] > 1 {
            *reason = Some(HoldReason::SharedCell);
        }
    }
    let mut written: BTreeMap<&str, Vec<npc::Placement>> = BTreeMap::new();
    let mut npc_cells = BTreeSet::new();
    for ((placement, reason), floor) in families.npc_placements.iter().zip(reasons).zip(floors) {
        match reason {
            Some(reason) => report.held.push(HeldPlacement {
                key: placement.key.clone(),
                npc: placement.npc.clone(),
                cell: placement.cell,
                reason,
            }),
            None => {
                npc_cells.insert(placement.cell);
                written
                    .entry(&placement.npc)
                    .or_default()
                    .push(npc::Placement {
                        floor,
                        x: placement.cell.0,
                        y: placement.cell.1,
                        direction: placement.direction,
                    });
            }
        }
    }
    let table = npc::Table {
        npcs: written
            .into_iter()
            .map(|(key, mut placements)| {
                placements.sort_unstable_by_key(npc::Placement::order);
                npc::Npc {
                    key: key.to_owned(),
                    placements,
                }
            })
            .collect(),
    };
    report.written = table.placement_count();
    for route in &families.routes {
        let cell = facts.get(&route.destination).copied().unwrap_or_default();
        let reason = cell_reason(&cell).or_else(|| {
            if spawn_cells.contains(&route.destination) {
                Some(HoldReason::SpawnPoint)
            } else if npc_cells.contains(&route.destination) {
                Some(HoldReason::NpcPlacement)
            } else if cell.house {
                Some(HoldReason::HouseTile)
            } else {
                None
            }
        });
        if let Some(reason) = reason {
            report.routes_held.push(HeldRoute {
                service: route.service.clone(),
                route: route.route.clone(),
                destination: route.destination,
                reason,
            });
        }
    }
    npc::validate(&table, &input.world)?;
    Ok((table, report))
}

/// The CrystalServer import profile: `native.floor = -legacy.z`, checked.
fn native_floor(z: u8) -> Result<i8, Error> {
    i8::try_from(z)
        .ok()
        .filter(|z| *z <= 15)
        .map(|z| -z)
        .ok_or(Error::Bounds(format!("z {z}")))
}

struct State<'a> {
    input: &'a Input<'a>,
    resolver: &'a dyn KeyResolver,
    used: BTreeMap<u32, PaletteEntry>,
    diagnostics: Vec<Diagnostic>,
    dropped: Vec<(u16, u16, i8)>,
    dropped_keys: BTreeSet<u64>,
    teleports_seen: BTreeSet<LegacyPosition>,
}

impl State<'_> {
    /// Resolves every entry of a tile, including the contents of a skipped provisional entry,
    /// so an unknown key or a bad teleport never hides inside a skipped container.
    fn items(&mut self, tile: &Tile, z: u8, floor: i8) -> Result<Vec<Item>, Error> {
        if tile.house != 0 && !self.input.families.houses.contains(&tile.house) {
            let (x, y, house) = (tile.x, tile.y, tile.house);
            return Err(Error::Family(format!(
                "house id {house} at ({x}, {y}, {z}) is not in the House family"
            )));
        }
        let mut kept = Vec::with_capacity(tile.items.len());
        let mut skip_below: Option<u8> = None;
        // Top-level entries kept so far; the last one owns the contents that follow it.
        let mut top_level = 0u8;
        for item in &tile.items {
            if skip_below.is_some_and(|depth| item.depth <= depth) {
                skip_below = None;
            }
            let key = self
                .input
                .palette
                .get(item.palette as usize)
                .ok_or_else(|| {
                    Error::Key(format!(
                        "palette index {} is not in the index",
                        item.palette
                    ))
                })?;
            let mut item = item.clone();
            if item.attrs.count == Some(0)
                && matches!(
                    self.resolver.resolve(key),
                    Resolution::Resolved(Family::Item, _)
                )
            {
                item.attrs = item.attrs.with_legacy_default_item_count();
            }
            if let Some(to) = item.attrs.teleport {
                let from = (tile.x, tile.y, z);
                self.teleports_seen.insert(from);
                match teleport(self.input.families, from, to) {
                    Teleport::Matched => {
                        let (x, y, to_z) = to;
                        item.attrs.teleport = Some((x, y, native_floor(to_z)? as u8));
                    }
                    Teleport::ZeroDestination => {
                        item.attrs.teleport = None;
                        self.dropped.push((tile.x, tile.y, floor));
                        // The whole top-level entry leaves map-item materialization (§4.4);
                        // an entry skipped as provisional has no key.
                        let kept = match item.depth {
                            0 => matches!(self.resolver.resolve(key), Resolution::Resolved(..))
                                .then_some(top_level),
                            _ => top_level.checked_sub(1),
                        };
                        if let Some(ordinal) = kept.filter(|_| skip_below.is_none()) {
                            let placement = bundle::placement_key(floor, tile.x, tile.y, ordinal)
                                .ok_or_else(|| {
                                Error::Limit("tile exceeds 64 top-level entries".into())
                            })?;
                            self.dropped_keys.insert(placement);
                        }
                    }
                    Teleport::NoRecord | Teleport::Mismatch => {
                        return Err(Error::Family(format!(
                            "teleport at {from:?} to {to:?} has no matching Transition record"
                        )));
                    }
                }
            }
            match self.resolver.resolve(key) {
                Resolution::Resolved(family, id) if skip_below.is_none() => {
                    if item.depth == 0 {
                        top_level = top_level.saturating_add(1);
                    }
                    if !self.used.contains_key(&item.palette) {
                        let terrain = self.resolver.terrain(key)?;
                        let entry = PaletteEntry {
                            key: key.clone(),
                            family,
                            id,
                            terrain,
                        };
                        self.used.insert(item.palette, entry);
                    }
                    kept.push(item);
                }
                Resolution::Resolved(..) => {}
                Resolution::Provisional if self.input.build_class != BuildClass::Production => {
                    let (x, y, key) = (tile.x, tile.y, key.clone());
                    self.diagnostics.push(Diagnostic { x, y, floor, key });
                    skip_below = skip_below.or(Some(item.depth));
                }
                Resolution::Provisional => {
                    return Err(Error::Key(format!(
                        "provisional key {key} in a production build"
                    )));
                }
                Resolution::Unknown => return Err(Error::Key(format!("unknown key {key}"))),
            }
        }
        Ok(kept)
    }

    fn region(
        &mut self,
        region: Region,
        out: &mut BTreeMap<(i8, u16, u16), Vec<Tile>>,
    ) -> Result<(), Error> {
        let (z, floor) = (region.z, native_floor(region.z)?);
        for (sx, sy, tiles) in region.sectors {
            let mut mapped = Vec::with_capacity(tiles.len());
            for tile in tiles {
                if !self.input.world.contains(tile.x, tile.y, floor) {
                    let (x, y) = (tile.x, tile.y);
                    return Err(Error::Bounds(format!(
                        "({x}, {y}, {floor}) is outside the World"
                    )));
                }
                let items = self.items(&tile, z, floor)?;
                mapped.push(Tile { items, ..tile });
            }
            if mapped.is_empty() {
                continue;
            }
            if out.insert((floor, sy, sx), mapped).is_some() {
                return Err(Error::Format(format!(
                    "sector ({sx}, {sy}, {floor}) given twice"
                )));
            }
        }
        Ok(())
    }
}

/// Compiles B3 regions into one server World Bundle, deterministically and failing closed.
pub fn compile(input: &Input<'_>, resolver: &dyn KeyResolver) -> Result<Compiled, Error> {
    // The families read only the input, so they are realized beside the base map; a base map
    // error still wins over a family error.
    std::thread::scope(|scope| {
        let families = scope.spawn(|| realize_families(input, resolver));
        let base = base_map(input, resolver);
        let families = families
            .join()
            .map_err(|_| Error::Format("the family realization panicked".into()));
        assemble(input, base?, families??)
    })
}

/// The spawn, NPC and subarea families of `input`, each from one shared [`family_facts`]. The
/// subarea table stays a result: a production hold of the NPC report wins over its error.
fn realize_families(input: &Input<'_>, resolver: &dyn KeyResolver) -> Result<Realized, Error> {
    let facts = family_facts(input, resolver)?;
    let (spawns, spawn_report) = spawns_with(input, resolver, Some(&facts))?;
    let (npcs, npc_report) = npcs_with(input, resolver, &spawns, Some(&facts))?;
    let subareas = subareas::realize(input, &npc_report, &facts);
    Ok(Realized {
        spawns,
        spawn_report,
        npcs,
        npc_report,
        subareas,
    })
}

/// What [`realize_families`] gives [`assemble`].
struct Realized {
    spawns: spawn::Table,
    spawn_report: SpawnReport,
    npcs: npc::Table,
    npc_report: NpcReport,
    subareas: Result<oteryn_world_bundle::subarea::Table, Error>,
}

/// The base-map sectors of `input` with the compiler state they leave.
fn base_map<'a>(
    input: &'a Input<'a>,
    resolver: &'a dyn KeyResolver,
) -> Result<(State<'a>, Vec<Sector>), Error> {
    let mut state = State {
        input,
        resolver,
        used: BTreeMap::new(),
        diagnostics: Vec::new(),
        dropped: Vec::new(),
        dropped_keys: BTreeSet::new(),
        teleports_seen: BTreeSet::new(),
    };
    let (mut sectors, mut budget) = (BTreeMap::new(), bundle::BUNDLE_BUDGET);
    for data in input.regions {
        let region = b3::decode_region(data, bundle::TILE_LIMITS, &mut budget)?;
        state.region(region, &mut sectors)?;
    }
    if let Some(from) = input
        .families
        .teleports
        .keys()
        .find(|from| !state.teleports_seen.contains(*from))
    {
        return Err(Error::Family(format!(
            "Transition record from {from:?} has no teleport attribute on the map"
        )));
    }
    // Source palette index to bundle palette index, `u32::MAX` for an unused one.
    let mut remap = vec![u32::MAX; input.palette.len()];
    for (k, i) in state.used.keys().zip(0u32..) {
        if let Some(slot) = remap.get_mut(*k as usize) {
            *slot = i;
        }
    }
    let sectors: Vec<Sector> = sectors
        .into_iter()
        .map(|((floor, sy, sx), mut tiles)| {
            for item in tiles.iter_mut().flat_map(|tile| tile.items.iter_mut()) {
                item.palette = remap
                    .get(item.palette as usize)
                    .copied()
                    .unwrap_or(u32::MAX);
            }
            Sector {
                floor,
                sx,
                sy,
                tiles,
            }
        })
        .collect();
    Ok((state, sectors))
}

/// The bundle of `input` from its base map and families.
fn assemble(
    input: &Input<'_>,
    (state, sectors): (State<'_>, Vec<Sector>),
    families: Realized,
) -> Result<Compiled, Error> {
    let Realized {
        spawns,
        spawn_report,
        npcs,
        npc_report,
        subareas,
    } = families;
    if input.build_class == BuildClass::Production {
        if let Some(held) = npc_report.held.first() {
            return Err(Error::Family(format!(
                "production build holds NPC placement {} ({:?})",
                held.key, held.reason
            )));
        }
        if let Some(held) = npc_report.routes_held.first() {
            return Err(Error::Family(format!(
                "production build holds travel route {} of {} ({:?})",
                held.route, held.service, held.reason
            )));
        }
    }
    let skipped: BTreeSet<String> = state.diagnostics.iter().map(|d| d.key.clone()).collect();
    let layers = layers::realize(input, state.resolver, &sectors)?;
    let palette = state.used.into_values().collect::<Vec<_>>();
    let manifest = Manifest {
        subareas: subareas?,
        format: bundle::FORMAT.into(),
        min_reader_version: bundle::VERSION,
        projection_class: "server".into(),
        compiler_version: bundle::compiler_version(),
        build_class: input.build_class,
        identity: identity_for_bundle(&input.identity, &palette, state.resolver, &spawns),
        world: input.world.clone(),
        palette,
        draft_areas: BTreeSet::from_iter(input.draft_areas.iter().cloned())
            .into_iter()
            .collect(),
        skipped_provisional_keys: skipped.into_iter().collect(),
        dropped_teleports: state.dropped_keys.into_iter().collect(),
        spawns: bundle::SpawnCounts {
            sources: spawns.sources.len() as u32,
            points: spawns.point_count() as u32,
        },
        npcs: npc_report.counts(&npcs, input.families),
    };
    let bytes = bundle::write_with_layers(&manifest, &sectors, &spawns, &npcs, &layers)?;
    let mut digest = [0; 32];
    digest.copy_from_slice(&bytes[bytes.len() - 32..]);
    Ok(Compiled {
        bytes,
        digest,
        diagnostics: state.diagnostics,
        dropped_teleports: state.dropped,
        spawns: spawn_report,
        npcs: npc_report,
    })
}

/// What [`equivalence`] compared.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Equivalence {
    pub tiles: usize,
    pub entries: usize,
    /// Source entries left out as provisional, container contents included.
    pub skipped_entries: usize,
    pub dropped_teleports: usize,
}

/// Proves `bundle` equal to the compiler `input` it claims to come from (ADR-0021 §4.6, §4.8),
/// from the source authorities rather than the compiler state or the bundle's own claims. Every
/// source tile is at its native position with the same flags, house and zones, and every entry
/// keeps its depth, attributes and palette key, except the rules of the format document: a
/// subtree under a key `resolver` calls provisional is left out, a (0,0,0) teleport is dropped,
/// and a teleport floor is native. Every key, a skipped one included, must resolve; every house
/// id must be in the House family; every teleport is checked again against the families (§4.5),
/// and every Transition record must meet its attribute. The bundle holds no other tile, and its
/// whole manifest must be the one derived here: the input identity, World, build class and draft
/// areas; the palette of exactly the kept source indices in ascending order, each with the
/// `(family, id)` `resolver` gives it; the provisional keys met; and the placement keys of the
/// kept top-level entries that lost a (0,0,0) teleport.
pub fn equivalence(
    input: &Input,
    resolver: &dyn KeyResolver,
    bundle: &[u8],
) -> Result<Equivalence, Error> {
    // The family cell facts read only the input, so they are gathered beside the tile proof.
    std::thread::scope(|scope| {
        let facts = scope.spawn(|| family_facts(input, resolver));
        prove(input, resolver, bundle, facts)
    })
}

/// [`equivalence`], with the `facts` of [`family_facts`] gathered on their own thread.
fn prove(
    input: &Input,
    resolver: &dyn KeyResolver,
    bundle: &[u8],
    facts: std::thread::ScopedJoinHandle<'_, Result<Facts, Error>>,
) -> Result<Equivalence, Error> {
    let read = bundle::read(bundle)?;
    let differs = |what: String| Err(Error::Format(format!("equivalence: {what}")));
    let (palette, families) = (input.palette, input.families);
    let mut used = BTreeSet::new();
    let resolved: Vec<Resolution> = palette.iter().map(|key| resolver.resolve(key)).collect();
    let mut provisional = BTreeSet::new();
    let (mut dropped, mut records_met) = (BTreeSet::new(), BTreeSet::new());
    let (mut report, mut budget) = (Equivalence::default(), bundle::BUNDLE_BUDGET);
    let mut seen = BTreeSet::new();
    for data in input.regions {
        let region = b3::decode_region(data, bundle::TILE_LIMITS, &mut budget)?;
        let (z, floor) = (region.z, native_floor(region.z)?);
        for (sx, sy, tiles) in region.sectors {
            let at = (floor, sy, sx);
            if !seen.insert(at) {
                return differs(format!("sector {at:?} given twice"));
            }
            let found = read
                .sectors
                .binary_search_by_key(&at, |s| (s.floor, s.sy, s.sx));
            let compiled = found.map_or(&[][..], |i| &read.sectors[i].tiles[..]);
            if compiled.len() != tiles.len() {
                return differs(format!("sector {at:?} has another tile count"));
            }
            for (source, tile) in tiles.iter().zip(compiled) {
                let mut context = Context {
                    palette,
                    resolved: &resolved,
                    families,
                    z,
                    floor,
                    dropped: &mut dropped,
                    records_met: &mut records_met,
                    used: &mut used,
                    report: &mut report,
                };
                let expected = context.entries(source)?;
                provisional.extend(source.items.iter().filter_map(|item| {
                    let at = item.palette as usize;
                    (resolved.get(at) == Some(&Resolution::Provisional)).then(|| &palette[at])
                }));
                let got: Vec<_> = tile
                    .items
                    .iter()
                    .map(|item| {
                        let key = read.manifest.palette.get(item.palette as usize);
                        (
                            key.map(|entry| entry.key.as_str()),
                            item.depth,
                            item.attrs.clone(),
                        )
                    })
                    .collect();
                let place = |t: &Tile| (t.x, t.y, t.flags, t.house, t.zones.clone());
                if place(source) != place(tile) || got != expected {
                    let (x, y) = (source.x, source.y);
                    return differs(format!("tile ({x}, {y}, {floor}) differs from its source"));
                }
                report.tiles += 1;
                report.entries += got.len();
            }
        }
    }
    let total: usize = read.sectors.iter().map(|s| s.tiles.len()).sum();
    if total != report.tiles {
        return differs(format!(
            "{} bundle tiles have no source",
            total - report.tiles
        ));
    }
    if records_met.len() != families.teleports.len() {
        return differs("a Transition record meets no teleport attribute".into());
    }
    let facts = facts
        .join()
        .map_err(|_| Error::Format("the family cell facts panicked".into()))??;
    let (spawns, _) = spawns_with(input, resolver, Some(&facts))?;
    if read.spawns != spawns {
        return differs("spawn family is not the one derived from the input".into());
    }
    let (npcs, npc_report) = npcs_with(input, resolver, &spawns, Some(&facts))?;
    if read.npcs != npcs {
        return differs("NPC family is not the one derived from the input".into());
    }
    let palette = used
        .into_iter()
        .map(|at| match resolver.resolve(&palette[at as usize]) {
            Resolution::Resolved(family, id) => Ok(PaletteEntry {
                key: palette[at as usize].clone(),
                family,
                id,
                terrain: resolver.terrain(&palette[at as usize])?,
            }),
            _ => Err(Error::Format(
                "equivalence: a kept key does not resolve".into(),
            )),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let expected = Manifest {
        subareas: subareas::realize(input, &npc_report, &facts)?,
        format: bundle::FORMAT.into(),
        min_reader_version: bundle::VERSION,
        projection_class: "server".into(),
        compiler_version: bundle::compiler_version(),
        build_class: input.build_class,
        identity: identity_for_bundle(&input.identity, &palette, resolver, &spawns),
        world: input.world.clone(),
        palette,
        draft_areas: BTreeSet::from_iter(input.draft_areas.iter().cloned())
            .into_iter()
            .collect(),
        skipped_provisional_keys: provisional.into_iter().cloned().collect(),
        dropped_teleports: dropped.into_iter().collect(),
        spawns: bundle::SpawnCounts {
            sources: spawns.sources.len() as u32,
            points: spawns.point_count() as u32,
        },
        npcs: npc_report.counts(&npcs, families),
    };
    if read.layers != layers::realize(input, resolver, &read.sectors)? {
        return differs("compiled layer table differs".into());
    }
    let got = &read.manifest;
    for (field, same) in [
        ("subareas", expected.subareas == got.subareas),
        ("format", expected.format == got.format),
        (
            "min_reader_version",
            expected.min_reader_version == got.min_reader_version,
        ),
        (
            "projection_class",
            expected.projection_class == got.projection_class,
        ),
        (
            "compiler_version",
            expected.compiler_version == got.compiler_version,
        ),
        ("build_class", expected.build_class == got.build_class),
        ("identity", expected.identity == got.identity),
        ("world", expected.world == got.world),
        ("palette", expected.palette == got.palette),
        ("draft_areas", expected.draft_areas == got.draft_areas),
        (
            "skipped_provisional_keys",
            expected.skipped_provisional_keys == got.skipped_provisional_keys,
        ),
        (
            "dropped_teleports",
            expected.dropped_teleports == got.dropped_teleports,
        ),
        ("spawns", expected.spawns == got.spawns),
        ("npcs", expected.npcs == got.npcs),
    ] {
        if !same {
            return differs(format!(
                "manifest {field} is not the one derived from the input"
            ));
        }
    }
    // A field the list above does not name yet is still compared.
    if expected != *got {
        return differs("manifest is not the one derived from the input".into());
    }
    Ok(report)
}

type Entry<'a> = (Option<&'a str>, u8, crate::sector::Attrs);

/// What [`equivalence`] derives one source tile from.
struct Context<'a, 'b> {
    palette: &'a [String],
    resolved: &'b [Resolution],
    families: &'b Families,
    z: u8,
    floor: i8,
    dropped: &'b mut BTreeSet<u64>,
    records_met: &'b mut BTreeSet<LegacyPosition>,
    /// Kept palette indices.
    used: &'b mut BTreeSet<u32>,
    report: &'b mut Equivalence,
}

impl<'a> Context<'a, '_> {
    /// The entries a source tile compiles to under the format rules [`equivalence`] names.
    fn entries(&mut self, tile: &Tile) -> Result<Vec<Entry<'a>>, Error> {
        let differs = |what: String| Error::Format(format!("equivalence: {what}"));
        let from = (tile.x, tile.y, self.z);
        if tile.house != 0 && !self.families.houses.contains(&tile.house) {
            return Err(differs(format!(
                "house {} at {from:?} is not in the House family",
                tile.house
            )));
        }
        let mut items = Vec::with_capacity(tile.items.len());
        let mut skip_below: Option<u8> = None;
        // Kept top-level entries so far; the last one owns the contents that follow it.
        let mut top_level = 0u8;
        for item in &tile.items {
            if skip_below.is_some_and(|depth| item.depth <= depth) {
                skip_below = None;
            }
            // The Transition rule holds for every attribute, a skipped one included (§4.5).
            let record = self.families.teleports.get(&from);
            let teleport = match (item.attrs.teleport, record) {
                (None, _) => None,
                (Some(to), Some(record)) if to == *record => {
                    self.records_met.insert(from);
                    let (x, y, to_z) = to;
                    Some(Some((x, y, native_floor(to_z)? as u8)))
                }
                (Some((0, 0, 0)), None) => Some(None),
                (Some(to), _) => {
                    return Err(differs(format!("teleport at {from:?} to {to:?} disagrees")));
                }
            };
            let key = self.palette.get(item.palette as usize).map(String::as_str);
            let own = self.resolved.get(item.palette as usize);
            // Every entry resolves, the contents of a skipped provisional entry included.
            if matches!(own, None | Some(Resolution::Unknown)) {
                return Err(differs(format!("unresolved palette entry at {from:?}")));
            }
            if skip_below.is_some() || own == Some(&Resolution::Provisional) {
                skip_below = skip_below.or(Some(item.depth));
                self.report.skipped_entries += 1;
                continue;
            }
            if item.depth == 0 {
                top_level = top_level.saturating_add(1);
            }
            let mut attrs = item.attrs.clone();
            if matches!(own, Some(Resolution::Resolved(Family::Item, _))) {
                attrs = attrs.with_legacy_default_item_count();
            }
            if let Some(teleport) = teleport {
                attrs.teleport = teleport;
                if teleport.is_none() {
                    self.report.dropped_teleports += 1;
                    let ordinal = top_level
                        .checked_sub(1)
                        .ok_or_else(|| differs(format!("content without an entry at {from:?}")))?;
                    let placement = bundle::placement_key(self.floor, tile.x, tile.y, ordinal)
                        .ok_or_else(|| differs(format!("no placement key at {from:?}")))?;
                    self.dropped.insert(placement);
                }
            }
            self.used.insert(item.palette);
            items.push((key, item.depth, attrs));
        }
        Ok(items)
    }
}

#[cfg(test)]
mod weighted_spawn_tests {
    use super::*;

    #[test]
    fn weighted_spawn_rows_round_trip_through_compiler() -> Result<(), Error> {
        let mut families = Families::default();
        families.add_spawns(br#"{
            "family":"Spawn.Source",
            "coordinate_frame":"global-target-2026-09-27",
            "records":[{"declaration":{
                "identity":{"key":"test:weighted"},
                "centre":{"floor":7,"x":1,"y":1},
                "points":[
                    {"cell":{"floor":7,"x":1,"y":1},"creature":"rat","direction":"north","respawn_ms":2000,"weight":1},
                    {"cell":{"floor":7,"x":1,"y":1},"creature":"bat","direction":"east","respawn_ms":5000,"weight":3}
                ]
            }}]
        }"#)?;
        for (key, period) in [("rat", "All"), ("bat", "Night")] {
            families.creatures.insert(
                key.into(),
                CreatureFacts {
                    period: period.into(),
                    boss: false,
                    encounter_bound: false,
                },
            );
        }
        let input = Input {
            regions: &[],
            palette: &[],
            identity: Identity {
                min_runtime_version: "4".into(),
                ..Identity::default()
            },
            world: Extent {
                min_x: 0,
                min_y: 0,
                max_x: 2,
                max_y: 2,
                floors: vec![-7],
            },
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &families,
        };
        let facts = Facts::from([(
            (1, 1, 7),
            CellFacts {
                tile: true,
                ground: Some(true),
                ..CellFacts::default()
            },
        )]);
        let (table, report) =
            spawns_with(&input, &crate::resolve::Registry::default(), Some(&facts))?;
        assert!(report.dropped.is_empty());
        let identity = identity_for_bundle(
            &input.identity,
            &[],
            &crate::resolve::Registry::default(),
            &table,
        );
        assert_eq!(identity.min_runtime_version, "5");
        assert_eq!(
            identity.required_capabilities,
            [bundle::WEIGHTED_SPAWN_CAPABILITY]
        );
        let points = &table.sources[0].points;
        assert_eq!(
            points
                .iter()
                .map(|p| p.weight.map(std::num::NonZeroU32::get))
                .collect::<Vec<_>>(),
            [Some(1), Some(3)]
        );
        assert_eq!(points[1].direction, spawn::Direction::East);
        assert_eq!(points[1].respawn_ms, 5000);
        assert_eq!(spawn::decode(&spawn::encode(&table), &input.world)?, table);
        Ok(())
    }
    #[test]
    fn explicit_spawn_owner_precedes_creature_encounters() -> Result<(), Error> {
        let mut families = Families::default();
        families.add_spawns(br#"{
            "family":"Spawn.Source",
            "coordinate_frame":"global-target-2026-09-27",
            "records":[{"declaration":{
                "identity":{"key":"test:weighted"},
                "centre":{"floor":7,"x":1,"y":1},
                "points":[
                    {"cell":{"floor":7,"x":1,"y":1},"creature":"rat","direction":"north","respawn_ms":2000,"owner":"World"},
                    {"cell":{"floor":7,"x":1,"y":1},"creature":"rat","direction":"east","respawn_ms":5000,"owner":"Encounter","weight":3}
                ]
            }}]
        }"#)?;
        families.creatures.insert(
            "rat".into(),
            CreatureFacts {
                period: "All".into(),
                boss: false,
                encounter_bound: true,
            },
        );
        let input = Input {
            regions: &[],
            palette: &[],
            identity: Identity {
                min_runtime_version: "4".into(),
                ..Identity::default()
            },
            world: Extent {
                min_x: 0,
                min_y: 0,
                max_x: 2,
                max_y: 2,
                floors: vec![-7],
            },
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &families,
        };
        let facts = Facts::from([(
            (1, 1, 7),
            CellFacts {
                tile: true,
                ground: Some(true),
                ..CellFacts::default()
            },
        )]);
        let (table, report) =
            spawns_with(&input, &crate::resolve::Registry::default(), Some(&facts))?;
        assert_eq!(report.dropped.len(), 1);
        assert_eq!(report.dropped[0].reason, SpawnReason::EncounterBound);
        assert_eq!(table.sources[0].points.len(), 1);
        assert_eq!(table.sources[0].points[0].weight, None);
        Ok(())
    }
}
