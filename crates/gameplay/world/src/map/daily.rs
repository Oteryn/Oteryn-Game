//! SP02: reset-epoch map projection, before collision, floor, spell and view owners are built.
//! Source: Crystal 201189f world_changes/{their_masters_voice,oriental_trader}.lua.
type Key = &'static str;
oteryn_gameplay_world_change::content_constants! {
    "../../../../../content/movement/daily-map.json",
    harvested: u16,
    cleared: u16,
    fungus: [(u16,u16); 5],
    fungus_x: (u16,u16),
    fungus_y: (u16,u16),
    lake: (u16,u16),
    clearing_x: (u16,u16),
    clearing_y: (u16,u16),
    grimvale_x: (u16,u16),
    grimvale_y: (u16,u16),
    fungus_floor: i8,
    fungus_chance: u64,
    deck_floor: i8,
    clearing_floor: i8,
    deck_removals: [(u16,u16,u16); 5],
    trees: [u16; 2],
    stump: u16,
    full_moon: [Key; 2],
    ordinary: [Key; 4],
    skip_permille: u64,
    water: u16,
    respawn_ms: u64,
    grimvale_floor: i8,
}

use super::*;
#[path = "daily/variants.rs"]
pub(super) mod recipes;
pub use oteryn_gameplay_world_change::contribution::LakeState;
use oteryn_gameplay_world_change::phase;
use oteryn_gameplay_world_change::variants;
use oteryn_world_bundle::layers::{SectorVisitor, Selection};
use oteryn_world_bundle::sector::{Attrs, Item, Tile};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyMap {
    pub recipes: oteryn_gameplay_world_change::recipes::Selected,
    pub unavailable_variants: Vec<&'static str>,
    pub seed: [u8; 32],
    pub fungus: bool,
    pub lumberjack: bool,
    pub thornfire_stage: u8,
    pub grimvale_full_moon: bool,
    /// Reset-selected map Items appended to existing non-House source tiles.
    pub items: Vec<(u16, (u16, u16, i8))>,
    pub seasonal_items: Vec<SeasonalItem>,
    /// One of the three committed `oriental_trader/<town>` layer keys.
    pub trader: Option<&'static str>,
    pub variants: Option<variants::Projection>,
    pub rotating_spawns: Option<RotatingSpawns>,
    pub lake_state: Option<LakeState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotatingSpawns {
    pub layer: &'static str,
    pub creature: &'static str,
    pub homes: &'static [(u16, u16, i8)],
    pub respawn_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonalItem {
    pub appearance: u16,
    pub at: (u16, u16, i8),
    pub active: bool,
}

impl DailyMap {
    fn pick(&self, x: u16, y: u16, purpose: &str, count: u64) -> u64 {
        ((u128::from(self.draw(x, y, purpose)) * u128::from(count)) >> 64) as u64
    }

    fn draw(&self, x: u16, y: u16, purpose: &str) -> u64 {
        let mut hash = Sha256::new();
        hash.update(b"oteryn.world_change.physical.v1\0");
        hash.update(self.seed);
        hash.update(x.to_be_bytes());
        hash.update(y.to_be_bytes());
        hash.update(purpose.as_bytes());
        let bytes: [u8; 32] = hash.finalize().into();
        u64::from_be_bytes(bytes[..8].try_into().unwrap_or_default())
    }
}

pub(super) struct Projection {
    pub(super) recipes: recipes::VariantProjection,
    daily: DailyMap,
    manifest: Manifest,
}

impl Projection {
    pub(super) fn new(
        data: &[u8],
        daily: &DailyMap,
        item: &impl Fn(&str) -> Option<super::facts::ItemDefinition>,
    ) -> Result<Self, Error> {
        let (manifest, _) = manifest(data)?;
        Self::from_manifest(manifest, daily, item)
    }

    pub(super) fn from_manifest(
        mut manifest: Manifest,
        daily: &DailyMap,
        item: &impl Fn(&str) -> Option<super::facts::ItemDefinition>,
    ) -> Result<Self, Error> {
        let mut needed = BTreeMap::new();
        let positions: std::collections::BTreeSet<_> =
            daily.items.iter().map(|(_, p)| *p).collect();
        // Thawing places 15 Ice Flowers on global (TibiaWiki rev 890265).
        if daily.items.len() > oteryn_gameplay_world_change::daily::THAWING_ICE_FLOWERS.len()
            || positions.len() != daily.items.len()
        {
            return Err(refusal("daily item bounds or duplicate placement"));
        }
        for (appearance, (x, y, z)) in &daily.items {
            if *appearance != oteryn_gameplay_world_change::daily::ICE_FLOWER
                || !(0..=15).contains(z)
                || *x < manifest.world.min_x
                || *x >= manifest.world.max_x
                || *y < manifest.world.min_y
                || *y >= manifest.world.max_y
                || !manifest.world.floors.contains(&-*z)
            {
                return Err(refusal("invalid Thawing source placement"));
            }
            // Both harvest states must be served, even though neither is in the base bundle.
            needed.insert(oteryn_gameplay_world_change::daily::ICE_FLOWER, None);
            needed.insert(FACTS.harvested, None);
        }
        if daily.seasonal_items.len() > 256 {
            return Err(refusal("seasonal item bounds"));
        }
        for item in daily.seasonal_items.iter().filter(|item| item.active) {
            needed.entry(item.appearance).or_insert(None);
        }
        if daily.fungus
            && let Some(ground) = manifest
                .palette
                .iter()
                .find(|p| palette_appearance(&p.key) == Some(FACTS.cleared))
                .and_then(|p| p.terrain)
        {
            // Pinned Crystal items.xml / official appearance source: preserve each
            // fungus's native ground speed, independently of the cleared ground's100.
            for (appearance, speed) in FACTS.fungus {
                let mut fungus = ground;
                fungus.ground_speed = Some(speed);
                needed.insert(appearance, Some(fungus));
            }
        }
        if let Some(town) = daily.trader {
            for tile in source_layer(town)?.tiles {
                for (appearance, _, _) in tile.entries {
                    needed.entry(appearance).or_insert(None);
                }
            }
        }
        for tile in variant_tiles(daily).filter(|tile| in_world(&manifest, tile.position)) {
            for &(appearance, _, _) in &tile.entries {
                needed.entry(appearance).or_insert(None);
            }
        }
        let recipes = recipes::VariantProjection::new(&manifest, daily)?;
        for id in recipes.appearances() {
            needed.entry(id).or_insert(None);
        }
        if needed.contains_key(&oteryn_gameplay_world_change::fishing::RIVER.water) {
            needed.insert(oteryn_gameplay_world_change::fishing::RIVER.spent, None);
        }
        for (appearance, terrain) in needed {
            if manifest
                .palette
                .iter()
                .any(|p| palette_appearance(&p.key) == Some(appearance))
            {
                continue;
            }
            let key = format!("oteryn:item.tibia.i{appearance}");
            let definition =
                item(&key).ok_or_else(|| refusal(&format!("unserved appearance {appearance}")))?;
            manifest.palette.push(bundle::PaletteEntry {
                key,
                family: bundle::Family::Item,
                id: definition.reference.get() - 1,
                terrain,
            });
        }
        if let Some(state) = daily.lake_state {
            lake_palette(&mut manifest, state, item)?;
        }
        Ok(Self {
            daily: daily.clone(),
            recipes,
            manifest,
        })
    }
}

#[derive(Deserialize)]
struct Layers {
    layers: Vec<Layer>,
}
#[derive(Deserialize)]
struct Layer {
    key: String,
    tiles: Vec<LayerTile>,
}
type LayerTile = variants::Tile;

fn variant_tiles(daily: &DailyMap) -> impl Iterator<Item = &LayerTile> {
    daily.variants.iter().flat_map(|projection| {
        projection.group.inactive_tiles.iter().chain(
            projection
                .active()
                .into_iter()
                .flat_map(|variant| &variant.tiles),
        )
    })
}

fn in_world(manifest: &Manifest, (x, y, z): (u16, u16, i8)) -> bool {
    (manifest.world.min_x..manifest.world.max_x).contains(&x)
        && (manifest.world.min_y..manifest.world.max_y).contains(&y)
        && z.checked_neg()
            .is_some_and(|floor| manifest.world.floors.contains(&floor))
}

fn refusal(message: &str) -> Error {
    Error::Format(format!("daily world map: {message}"))
}
fn key(sector: &Sector) -> u32 {
    // Both the verified bundle and the committed layer have valid native floors/sectors.
    ((i32::from(sector.floor) + 15) as u32) << 22
        | u32::from(sector.sy) << 11
        | u32::from(sector.sx)
}
fn index(manifest: &Manifest, appearance: u16) -> Result<u32, Error> {
    manifest
        .palette
        .iter()
        .position(|p| palette_appearance(&p.key) == Some(appearance))
        .and_then(|i| u32::try_from(i).ok())
        .ok_or_else(|| refusal(&format!("unserved appearance {appearance}")))
}

fn source_layer(town: &str) -> Result<Layer, Error> {
    let document: Layers = serde_json::from_str(include_str!(
        "../../../../../content/encounters/world-changes/layers.json"
    ))
    .map_err(|_| refusal("invalid committed layers"))?;
    document
        .layers
        .into_iter()
        .find(|l| l.key == town)
        .ok_or_else(|| refusal("unknown trader town"))
}

fn layers(
    manifest: &Manifest,
    daily: &DailyMap,
    recipes: &recipes::VariantProjection,
) -> Result<BTreeMap<u32, Sector>, Error> {
    let trader = daily.trader.map(source_layer).transpose()?;
    let mut tiles = BTreeMap::new();
    for tile in trader.iter().flat_map(|layer| &layer.tiles) {
        if !in_world(manifest, tile.position) {
            return Err(refusal("trader layer outside world"));
        }
        tiles.insert(tile.position, tile);
    }
    // Inactive geometry applies first. The selected member replaces it at its own cells.
    for tile in variant_tiles(daily).filter(|tile| in_world(manifest, tile.position)) {
        tiles.insert(tile.position, tile);
    }
    let extra: Vec<_> = recipes
        .tiles()
        .map(|t| LayerTile {
            position: t.position,
            flags: t.flags,
            entries: t.entries.clone(),
        })
        .collect();
    for tile in &extra {
        tiles.insert(tile.position, tile);
    }
    let mut out = BTreeMap::<u32, Sector>::new();
    for (&(x, y, z), tile) in &tiles {
        let sector = Sector {
            floor: -z,
            sx: x / 32,
            sy: y / 32,
            tiles: Vec::new(),
        };
        let items = tile
            .entries
            .iter()
            .map(|&(appearance, action, unique)| {
                Ok(Item {
                    palette: index(manifest, appearance)?,
                    depth: 0,
                    attrs: Attrs {
                        action,
                        unique,
                        ..Attrs::default()
                    },
                })
            })
            .collect::<Result<_, Error>>()?;
        out.entry(key(&sector)).or_insert(sector).tiles.push(Tile {
            x,
            y,
            flags: tile.flags.unwrap_or(0),
            house: 0,
            zones: Vec::new(),
            items,
        });
    }
    for sector in out.values_mut() {
        sector.tiles.sort_by_key(|tile| (tile.y, tile.x));
    }
    Ok(out)
}

fn thornfire(manifest: &Manifest, sector: &mut Sector, stage: u8) -> Result<(), Error> {
    if stage != phase::RESTORED {
        return Ok(());
    }
    let data = phase::membership().ok_or_else(|| refusal("Shadowthorn membership"))?;
    for tile in &mut sector.tiles {
        if tile.house != 0 {
            continue;
        }
        for appearance in data.tile_stations((tile.x, tile.y, -sector.floor)) {
            if appearance == phase::BOG {
                continue;
            }
            let present = tile.items.iter().position(|item| {
                item.depth == 0
                    && manifest
                        .palette
                        .get(item.palette as usize)
                        .and_then(|entry| palette_appearance(&entry.key))
                        == Some(appearance)
            });
            if let Some(index) = present
                && tile.items.get(index + 1).is_none_or(|item| item.depth == 0)
            {
                tile.items.remove(index);
            }
        }
    }
    Ok(())
}

pub const FUNGUS_X: (u16, u16) = FACTS.fungus_x;
pub const FUNGUS_Y: (u16, u16) = FACTS.fungus_y;
pub const FUNGUS_FLOOR: i8 = FACTS.fungus_floor;

fn fungus(manifest: &Manifest, sector: &mut Sector, daily: &DailyMap) -> Result<(), Error> {
    if !daily.fungus || sector.floor != FACTS.fungus_floor {
        return Ok(());
    }
    for tile in &mut sector.tiles {
        if !(FACTS.fungus_x.0..=FACTS.fungus_x.1).contains(&tile.x)
            || !(FACTS.fungus_y.0..=FACTS.fungus_y.1).contains(&tile.y)
            || daily.pick(tile.x, tile.y, "fungus-chance", 100) >= FACTS.fungus_chance
        {
            continue;
        }
        for item in &mut tile.items {
            if item.depth == 0
                && manifest
                    .palette
                    .get(item.palette as usize)
                    .is_some_and(|p| palette_appearance(&p.key) == Some(FACTS.cleared))
            {
                let appearance = FACTS.fungus
                    [daily.pick(tile.x, tile.y, "fungus-kind", FACTS.fungus.len() as u64) as usize]
                    .0;
                item.palette = index(manifest, appearance)?;
                break;
            }
        }
    }
    Ok(())
}

fn lake_appearance(state: LakeState, source: u16) -> Option<u16> {
    (FACTS.lake.0..=FACTS.lake.1)
        .contains(&source)
        .then_some(state.water())
}

fn lake_palette(
    manifest: &mut Manifest,
    state: LakeState,
    item: &impl Fn(&str) -> Option<super::facts::ItemDefinition>,
) -> Result<(), Error> {
    let needed: Vec<_> = manifest
        .palette
        .iter()
        .filter_map(|entry| {
            let appearance = lake_appearance(state, palette_appearance(&entry.key)?)?;
            Some((appearance, entry.terrain))
        })
        .collect();
    for (appearance, terrain) in needed {
        // A target appearance with different ground semantics cannot substitute
        // for this source palette entry. Preserve its exact terrain binding.
        if manifest.palette.iter().any(|entry| {
            palette_appearance(&entry.key) == Some(appearance) && entry.terrain == terrain
        }) {
            continue;
        }
        let key = format!("oteryn:item.tibia.i{appearance}");
        let definition =
            item(&key).ok_or_else(|| refusal(&format!("unserved lake appearance {appearance}")))?;
        manifest.palette.push(bundle::PaletteEntry {
            key,
            family: bundle::Family::Item,
            id: definition.reference.get() - 1,
            terrain,
        });
    }
    Ok(())
}

fn lake(manifest: &Manifest, sector: &mut Sector, state: LakeState) -> Result<(), Error> {
    if sector.floor != -7 {
        return Ok(());
    }
    // The committed native B3 region-z07-x127-y127 contains one connected
    // 499-tile component of source lake water12558..12563 in these bounds.
    // Region SHA25673a839c9ca9f5aa623bd1e6deade1babd23fd656dae8ae5ced8c6192184fc2e8.
    // Appearance policy is an owner-authorized fallback: blue4610 / dirty12561 /
    // heavily polluted12563. Ground semantics and every placement attribute stay intact.
    for tile in &mut sector.tiles {
        if tile.house != 0 || !LakeState::contains(tile.x, tile.y, sector.floor) {
            continue;
        }
        for item in tile.items.iter_mut().filter(|item| item.depth == 0) {
            let source = &manifest.palette[item.palette as usize];
            let Some(appearance) = palette_appearance(&source.key)
                .and_then(|appearance| lake_appearance(state, appearance))
            else {
                continue;
            };
            item.palette = manifest
                .palette
                .iter()
                .position(|entry| {
                    palette_appearance(&entry.key) == Some(appearance)
                        && entry.terrain == source.terrain
                })
                .and_then(|index| u32::try_from(index).ok())
                .ok_or_else(|| refusal("lake palette loses source terrain"))?;
        }
    }
    Ok(())
}

/// The manifest and the compiled layers of a bundle that was already checked.
pub(super) fn manifest(
    data: &[u8],
) -> Result<(Manifest, Vec<oteryn_world_bundle::layers::Layer>), Error> {
    let length = data
        .get(8..12)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| refusal("manifest length"))? as usize;
    let bytes = data
        .get(bundle::HEADER..bundle::HEADER + length)
        .ok_or_else(|| refusal("manifest bounds"))?;
    bundle::decode_manifest(bytes)
}

/// The verified sectors with the epoch's selected layers laid over them.
fn selected(
    data: &[u8],
    limits: LoadLimits,
    selection: Option<&Selection>,
    visitor: &mut SectorVisitor<'_>,
) -> Result<bundle::Visited, Error> {
    let Some(selection) = selection else {
        return bundle::visit_budgeted(data, limits.caps, limits.budget, visitor);
    };
    let mut visited = selection.stream(
        |visitor| bundle::visit_budgeted(data, limits.caps, limits.budget, visitor),
        visitor,
    )?;
    visited.manifest = selection.manifest().clone();
    Ok(visited)
}

/// Projects the same verified sectors for both the compact map and its fact owners, one
/// decoded sector at a time. Nothing is written to the bundle or its pins; rebuilding from
/// the original bytes restores the day.
pub(super) fn visit(
    data: &[u8],
    limits: LoadLimits,
    selection: Option<&Selection>,
    projection: Option<&Projection>,
    mut visitor: impl FnMut(&Manifest, Sector) -> Result<(), Error>,
) -> Result<bundle::Visited, Error> {
    let Some(projection) = projection else {
        return selected(data, limits, selection, &mut visitor);
    };
    let mut visited = None;
    project(
        projection,
        |visitor| {
            visited = Some(selected(data, limits, selection, visitor)?);
            Ok(())
        },
        visitor,
    )?;
    let mut visited = visited.ok_or_else(|| refusal("missing projected stream"))?;
    visited.manifest = projection.manifest.clone();
    Ok(visited)
}

fn project(
    projection: &Projection,
    stream: impl FnOnce(&mut dyn FnMut(&Manifest, Sector) -> Result<(), Error>) -> Result<(), Error>,
    mut visitor: impl FnMut(&Manifest, Sector) -> Result<(), Error>,
) -> Result<(), Error> {
    let daily = &projection.daily;
    let mut pending = None;
    let mut placed = std::collections::BTreeSet::new();
    stream(&mut |_, mut sector| {
        let manifest = &projection.manifest;
        let pending = match &mut pending {
            Some(pending) => pending,
            slot @ None => slot.insert(layers(manifest, daily, &projection.recipes)?),
        };
        while pending
            .first_key_value()
            .is_some_and(|(k, _)| *k < key(&sector))
        {
            if let Some((_, extra)) = pending.pop_first() {
                visit_variant_sector(projection, extra, &mut visitor)?;
            }
        }
        if daily.trader
            == Some(oteryn_gameplay_world_change::daily::OrientalTraderTown::Ankrahmun.layer())
            && sector.floor == FACTS.deck_floor
        {
            for tile in &mut sector.tiles {
                for (x, y, appearance) in FACTS.deck_removals {
                    if (tile.x, tile.y) != (x, y) {
                        continue;
                    }
                    if let Some(index) = tile.items.iter().position(|i| {
                        i.depth == 0
                            && manifest
                                .palette
                                .get(i.palette as usize)
                                .and_then(|p| palette_appearance(&p.key))
                                == Some(appearance)
                    }) {
                        tile.items.remove(index);
                    }
                }
            }
        }
        if let Some(layer) = pending.remove(&key(&sector)) {
            // A source ship tile supplies the day's whole tile, including ground and flags.
            // Unchanged tiles in the sector retain their original placement attributes.
            let mut tiles: BTreeMap<_, _> =
                sector.tiles.into_iter().map(|t| ((t.y, t.x), t)).collect();
            for tile in layer.tiles {
                if tiles
                    .get(&(tile.y, tile.x))
                    .is_some_and(|base| base.house != 0)
                {
                    return Err(refusal("daily layer overlaps a house"));
                }
                tiles.insert((tile.y, tile.x), tile);
            }
            sector.tiles = tiles.into_values().collect();
        }
        // Crystal 201189f8 world.otbm: fell the firs and poplar immediately
        // around Chip. Stump 7958 is present in this clearing in the base map.
        if daily.lumberjack && sector.floor == FACTS.clearing_floor {
            for tile in sector.tiles.iter_mut().filter(|tile| {
                (FACTS.clearing_x.0..=FACTS.clearing_x.1).contains(&tile.x)
                    && (FACTS.clearing_y.0..=FACTS.clearing_y.1).contains(&tile.y)
            }) {
                if tile.house != 0 {
                    continue;
                }
                for item in &mut tile.items {
                    if item.depth == 0
                        && manifest
                            .palette
                            .get(item.palette as usize)
                            .and_then(|p| palette_appearance(&p.key))
                            .is_some_and(|id| FACTS.trees.contains(&id))
                    {
                        item.palette = index(manifest, FACTS.stump)?;
                    }
                }
            }
        }
        fungus(manifest, &mut sector, daily)?;
        if let Some(state) = daily.lake_state {
            lake(manifest, &mut sector, state)?;
        }
        thornfire(manifest, &mut sector, daily.thornfire_stage)?;
        for (appearance, (x, y, z)) in &daily.items {
            if sector.floor != -*z || sector.sx != x / 32 || sector.sy != y / 32 {
                continue;
            }
            let tile = sector
                .tiles
                .iter_mut()
                .find(|tile| tile.x == *x && tile.y == *y)
                .ok_or_else(|| refusal("Thawing source ground missing"))?;
            if tile.house != 0 {
                return Err(refusal("Thawing source overlaps a house"));
            }
            let palette = index(manifest, *appearance)?;
            if !tile
                .items
                .iter()
                .any(|item| item.depth == 0 && item.palette == palette)
            {
                tile.items.push(Item {
                    palette,
                    depth: 0,
                    attrs: Attrs::default(),
                });
            }
            placed.insert((*x, *y, *z));
        }
        for item in &daily.seasonal_items {
            let (x, y, z) = item.at;
            if sector.floor != -z || sector.sx != x / 32 || sector.sy != y / 32 {
                continue;
            }
            let Some(tile) = sector
                .tiles
                .iter_mut()
                .find(|tile| tile.x == x && tile.y == y && tile.house == 0)
            else {
                continue;
            };
            let matches = |item_on_tile: &Item| {
                item_on_tile.depth == 0
                    && manifest
                        .palette
                        .get(item_on_tile.palette as usize)
                        .and_then(|entry| palette_appearance(&entry.key))
                        == Some(item.appearance)
            };
            if !item.active {
                tile.items.retain(|entry| !matches(entry));
            } else if !tile.items.iter().any(matches) {
                tile.items.push(Item {
                    palette: index(manifest, item.appearance)?,
                    depth: 0,
                    attrs: Attrs::default(),
                });
            }
        }
        visit_variant_sector(projection, sector, &mut visitor)
    })?;
    if placed.len() != daily.items.len() {
        return Err(refusal("Thawing source sector missing"));
    }
    if let Some(pending) = pending {
        for sector in pending.into_values() {
            visit_variant_sector(projection, sector, &mut visitor)?;
        }
    }
    Ok(())
}

pub(super) fn rotating_spawns(
    world: &super::boot::BundleWorld,
    spawns: &RotatingSpawns,
    profile: impl Fn(&str) -> Option<(u64, bool)>,
) -> Option<Vec<super::boot::BundleSpawnFacts>> {
    if !world
        .base()
        .active_layers()
        .iter()
        .any(|key| key == spawns.layer)
    {
        return Some(Vec::new());
    }
    let (health, blockable) = profile(spawns.creature)?;
    spawns
        .homes
        .iter()
        .map(|&(x, y, z)| {
            let floor = z.checked_neg()?;
            let at = super::overlay::TilePos { x, y, floor };
            if !world.enterable(at) || world.base().tile(x, y, floor)?.protection_zone() {
                return None;
            }
            Some((
                vec![
                    oteryn_gameplay_entities::carrier::ActivationSpawnPoint::from((
                        (i32::from(x), i32::from(y), i16::from(z)),
                        spawns.respawn_ms,
                        spawns.creature.to_owned(),
                        health,
                        blockable,
                    )),
                ],
                super::boot::BUNDLE_OCCUPANCY_RETRY_MS,
            ))
        })
        .collect()
}

/// Crystal grimvale_respawn_event.lua:5-29. At most one eligible position per x-column.
/// `monster_functions.cpp:456` defaults setSpawnPosition() to 90 seconds at spawn rate 1.
pub(super) fn grimvale_spawns(
    world: &super::boot::BundleWorld,
    daily: &DailyMap,
    profile: impl Fn(&str) -> Option<(u64, bool)>,
) -> Option<Vec<super::boot::BundleSpawnFacts>> {
    use super::view::MapFacts;
    let creatures = if daily.grimvale_full_moon {
        &FACTS.full_moon[..]
    } else {
        &FACTS.ordinary[..]
    };
    let mut sources = Vec::new();
    for x in FACTS.grimvale_x.0..=FACTS.grimvale_x.1 {
        for y in FACTS.grimvale_y.0..=FACTS.grimvale_y.1 {
            if daily.pick(x, y, "grimvale-position", 1000) < FACTS.skip_permille {
                continue;
            }
            let pos = super::overlay::TilePos {
                x,
                y,
                floor: FACTS.grimvale_floor,
            };
            if !world.enterable(pos) {
                continue;
            }
            let Some(tile) = world.base().tile(x, y, FACTS.grimvale_floor) else {
                continue;
            };
            let mut ordinal = 0;
            let mut water = false;
            for (&id, &depth) in tile.ids().iter().zip(tile.depths()) {
                if depth == 0 {
                    water |= world
                        .facts()
                        .base_entry(pos, ordinal, id)
                        .is_none_or(|f| f.appearance_id == FACTS.water);
                    ordinal += 1;
                }
            }
            if water {
                continue;
            }
            let creature =
                creatures[(daily.pick(x, y, "grimvale-kind", creatures.len() as u64)) as usize];
            let (health, blockable) = profile(creature)?;
            sources.push((
                vec![
                    oteryn_gameplay_entities::carrier::ActivationSpawnPoint::from((
                        (i32::from(x), i32::from(y), -i16::from(FACTS.grimvale_floor)),
                        FACTS.respawn_ms,
                        creature.to_owned(),
                        health,
                        blockable,
                    )),
                ],
                super::boot::BUNDLE_OCCUPANCY_RETRY_MS,
            ));
            break;
        }
    }
    Some(sources)
}

/// Replace only the managed species at authored spawn points. Other base sources
/// and non-selected variants do not enter the runtime respawn owner.
pub(super) fn variant_spawns(
    world: &super::boot::BundleWorld,
    projection: &variants::Projection,
    sources: &mut Vec<super::boot::BundleSpawnFacts>,
    profile: impl Fn(&str) -> Option<(u64, bool)>,
) -> Option<()> {
    let position = |spawn: &variants::Spawn| {
        let (x, y, z) = spawn.position;
        (i32::from(x), i32::from(y), i16::from(z))
    };
    let managed: std::collections::BTreeSet<_> = projection
        .group
        .replaced_spawns
        .iter()
        .map(|spawn| (position(spawn), spawn.creature.as_str()))
        .collect();
    for (points, _) in sources.iter_mut() {
        points.retain(|point| !managed.contains(&(point.position, point.creature.as_str())));
    }
    sources.retain(|(points, _)| !points.is_empty());
    for spawn in projection
        .active()
        .into_iter()
        .flat_map(|variant| &variant.spawns)
    {
        let (x, y, z) = spawn.position;
        let floor = z.checked_neg()?;
        if !world.enterable(super::overlay::TilePos { x, y, floor }) {
            continue;
        }
        let (health, blockable) = profile(&spawn.creature)?;
        sources.push((
            vec![
                (
                    position(spawn),
                    u64::from(spawn.respawn_ms),
                    spawn.creature.clone(),
                    health,
                    blockable,
                )
                    .into(),
            ],
            super::boot::BUNDLE_OCCUPANCY_RETRY_MS,
        ));
    }
    Some(())
}

fn visit_variant_sector(
    projection: &Projection,
    mut sector: Sector,
    visitor: &mut impl FnMut(&Manifest, Sector) -> Result<(), Error>,
) -> Result<(), Error> {
    sector.tiles.retain(|tile| !tile.items.is_empty());
    projection
        .recipes
        .apply_portals(&projection.manifest, &mut sector)?;
    if !sector.tiles.is_empty() {
        visitor(&projection.manifest, sector)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcontrib_lake_projection_preserves_custody_attributes_flags_and_terrain() -> Result<(), Error>
    {
        let terrain = bundle::Terrain {
            kind: bundle::TerrainKind::Ground,
            walkable: Some(false),
            ground_speed: Some(0),
            blocks_projectile: None,
        };
        let mut manifest = Manifest {
            subareas: Default::default(),
            format: bundle::FORMAT.into(),
            min_reader_version: bundle::VERSION,
            projection_class: "server".into(),
            compiler_version: "wcontrib-test".into(),
            build_class: bundle::BuildClass::Production,
            identity: bundle::Identity::default(),
            world: bundle::Extent {
                min_x: 32000,
                min_y: 32000,
                max_x: 33000,
                max_y: 33000,
                floors: vec![-7],
            },
            palette: vec![bundle::PaletteEntry {
                key: "oteryn:item.tibia.i4610".into(),
                family: bundle::Family::Item,
                id: 4610,
                terrain: Some(terrain),
            }],
            draft_areas: Vec::new(),
            skipped_provisional_keys: Vec::new(),
            dropped_teleports: Vec::new(),
            spawns: Default::default(),
            npcs: Default::default(),
        };
        for appearance in [12561, 12563, 12562] {
            manifest.palette.push(bundle::PaletteEntry {
                key: format!("oteryn:item.tibia.i{appearance}"),
                family: bundle::Family::Item,
                id: appearance,
                terrain: Some(terrain),
            });
        }
        let tile = Tile {
            x: 32613,
            y: 32655,
            flags: 17,
            house: 0,
            zones: Vec::new(),
            items: vec![Item {
                palette: 3,
                depth: 0,
                attrs: Attrs {
                    action: Some(555),
                    unique: Some(888),
                    ..Attrs::default()
                },
            }],
        };
        let mut outside = tile.clone();
        outside.x = 32631;
        let mut house = tile.clone();
        house.house = 1;
        let mut nested = tile.clone();
        nested.items[0].depth = 1;
        let original = Sector {
            floor: -7,
            sx: 32613 / 32,
            sy: 32655 / 32,
            tiles: vec![tile, outside, house, nested],
        };
        let mut different_terrain = manifest.clone();
        different_terrain.palette[1].terrain = None;
        lake_palette(&mut different_terrain, LakeState::Dirty, &|key| {
            let appearance: u32 = key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()?;
            Some(super::super::facts::ItemDefinition {
                reference: std::num::NonZeroU32::new(appearance + 1)?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        })?;
        let mut cloned_terrain = original.clone();
        lake(&different_terrain, &mut cloned_terrain, LakeState::Dirty)?;
        assert_ne!(cloned_terrain.tiles[0].items[0].palette, 1);
        assert_eq!(
            different_terrain.palette[cloned_terrain.tiles[0].items[0].palette as usize].terrain,
            Some(terrain)
        );
        let mut dirty = original.clone();
        let mut other_floor = original.clone();
        other_floor.floor = -8;
        let original_other_floor = other_floor.clone();
        lake(&manifest, &mut other_floor, LakeState::Dirty)?;
        assert_eq!(other_floor, original_other_floor);
        lake(&manifest, &mut dirty, LakeState::Dirty)?;
        assert_eq!(dirty.tiles[0].items[0].palette, 1);
        assert_eq!(
            dirty.tiles[0].items[0].attrs,
            original.tiles[0].items[0].attrs
        );
        assert_eq!(dirty.tiles[0].flags, 17);
        assert_eq!(&dirty.tiles[1..], &original.tiles[1..]);
        assert_eq!(
            manifest.palette[dirty.tiles[0].items[0].palette as usize].terrain,
            Some(terrain)
        );
        let mut stinking = original.clone();
        lake(&manifest, &mut stinking, LakeState::Stinking)?;
        assert_eq!(stinking.tiles[0].items[0].palette, 2);
        lake(&manifest, &mut dirty, LakeState::Clean)?;
        let mut clean = original;
        clean.tiles[0].items[0].palette = 0;
        assert_eq!(dirty, clean);
        Ok(())
    }
}
