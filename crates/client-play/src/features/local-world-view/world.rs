//! Appearance projection of server tiles. Local assets supply pixels, never placements.
use super::*;
use crate::scene::SceneSize;
use crate::scene::fog::{Piece, Sight, is_scenery};
use oteryn_client_assets::world::{MANIFEST_PATH, MANIFEST_SHA256};
use oteryn_client_assets::{AppearanceIndex, AssetStore, Catalog, Hook, Placement, SpriteSheets};
use oteryn_renderer::CellStore;
use oteryn_session::world_map::WorldMapViewSnapshot;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

/// The verified appearance index and decoded sheets of one asset root. Every step brings a new
/// map window, so they are read once and kept; a root that fails to open is tried again.
struct LiveAssets {
    effects: oteryn_client_assets::EffectCatalog,
    index: AppearanceIndex,
    sheets: SpriteSheets,
}

impl LiveAssets {
    fn open(root: &Path) -> Result<Self, String> {
        let store = AssetStore::open_pinned(
            &root.join("content/assets/files"),
            &root.join(MANIFEST_PATH),
            MANIFEST_SHA256,
        )
        .map_err(|error| error.to_string())?;
        let effects = store.effects().clone();
        let catalog = Catalog::load(&store).map_err(|error| error.to_string())?;
        let index = AppearanceIndex::load(&store, &catalog).map_err(|error| error.to_string())?;
        Ok(Self {
            effects,
            index,
            sheets: SpriteSheets::new(store, catalog),
        })
    }

    /// `OTERYN_ASSET_DIR` names one root per process, so this holds one entry in the client.
    fn shared(root: &Path) -> Result<Arc<Mutex<Self>>, String> {
        static ROOTS: Mutex<BTreeMap<PathBuf, Arc<Mutex<LiveAssets>>>> =
            Mutex::new(BTreeMap::new());
        let mut roots = ROOTS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(assets) = roots.get(root) {
            return Ok(Arc::clone(assets));
        }
        let assets = Arc::new(Mutex::new(Self::open(root)?));
        roots.insert(root.to_path_buf(), Arc::clone(&assets));
        Ok(assets)
    }
}

impl World {
    /// The world of a server window. Its sprites get cells in `store`, or in an atlas of its
    /// own without one.
    pub(crate) fn from_live_map(
        map: &WorldMapViewSnapshot,
        store: Option<&mut CellStore>,
    ) -> Result<Self, BatchError> {
        let mut world = Self::builtin()?;
        let origin = map.header.origin;
        world.center = (origin.x, origin.y, origin.floor);
        world.first_visible_floor = map.header.first_visible_floor;
        // A missing appearance remains visibly present without inventing local geometry.
        for tile in map
            .tiles
            .iter()
            .filter(|tile| in_draw_window(map, tile.position))
        {
            world.insert_floor_tile(
                tile.position,
                MapTile {
                    under: vec![Draw {
                        cell: MARKER_CELL,
                        offset: [0, 0],
                    }],
                    ..MapTile::default()
                },
            );
        }
        if let Some(root) = std::env::var_os(ASSET_DIR_ENV)
            && let Ok(resolved) = Self::resolve_from(Path::new(&root), map, store)
        {
            return Ok(resolved);
        }
        Ok(world)
    }

    /// A world with an atlas of its own.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn resolve_live_map(
        root: &Path,
        map: &WorldMapViewSnapshot,
    ) -> Result<Self, String> {
        Self::resolve_from(root, map, None)
    }

    pub(crate) fn resolve_from(
        root: &Path,
        map: &WorldMapViewSnapshot,
        store: Option<&mut CellStore>,
    ) -> Result<Self, String> {
        let assets = LiveAssets::shared(root)?;
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        Self::resolve_with(&mut assets, map, store)
    }

    fn resolve_with(
        assets: &mut LiveAssets,
        map: &WorldMapViewSnapshot,
        store: Option<&mut CellStore>,
    ) -> Result<Self, String> {
        let LiveAssets {
            effects,
            index,
            sheets,
        } = assets;
        let origin = map.header.origin;
        let mut entries = Vec::new();
        #[cfg(any(test, feature = "test-support"))]
        let mut native_resolved_items = Vec::new();
        let mut covering_tiles = std::collections::BTreeSet::new();
        let mut blocked_tiles = std::collections::BTreeSet::new();
        let mut raised_items = BTreeMap::new();
        let mut item_lights = Vec::new();
        let mut minimap_colors = BTreeMap::new();
        let mut item_sprites = BTreeMap::new();
        for tile in map
            .tiles
            .iter()
            .filter(|tile| in_draw_window(map, tile.position))
        {
            let mut color = (!tile.more && !tile.items.is_empty()).then_some(0);
            for (stack_index, item) in tile.items.iter().enumerate() {
                if let Some(appearance) = index.get(u32::from(item.appearance_id)) {
                    let pos = tile.position;
                    if appearance.covers_tile {
                        covering_tiles.insert((pos.floor, pos.x, pos.y));
                    }
                    if appearance.unpassable {
                        blocked_tiles.insert((pos.floor, pos.x, pos.y));
                    }
                    if appearance.elevation > 0 {
                        let raised: &mut u8 =
                            raised_items.entry((pos.floor, pos.x, pos.y)).or_default();
                        *raised = raised.saturating_add(1);
                    }
                    if (appearance.ground || appearance.ground_border)
                        && appearance
                            .sprite_ids
                            .first()
                            .and_then(|id| sheets.sheet_of(*id))
                            .is_some_and(|s| s.layout.cells() == (2, 2))
                        && let (Some(x), Some(y)) = (pos.x.checked_sub(1), pos.y.checked_sub(1))
                    {
                        covering_tiles.insert((pos.floor, x, y));
                    }
                    if let Some((level, color)) = appearance.light.filter(|(level, _)| *level > 0) {
                        item_lights.push((tile.position, level, color));
                    }
                    // A truncated stack can hide a coloured item above the ground.
                    if (!tile.more || stack_index != 0)
                        && let Some(value) = appearance.minimap_color.filter(|value| *value != 0)
                    {
                        color = Some(value);
                    }
                } else {
                    color = None;
                }
            }
            if let Some(color) = color {
                minimap_colors.insert(
                    (tile.position.floor, tile.position.x, tile.position.y),
                    color,
                );
            }
            let hook = tile
                .items
                .iter()
                .filter_map(|item| index.get(u32::from(item.appearance_id)))
                .fold(Hook::None, |hook, appearance| {
                    if hook == Hook::South || appearance.hook == Hook::None {
                        hook
                    } else {
                        appearance.hook
                    }
                });
            let mut items = Vec::new();
            let mut cells = 0;
            let mut lying = [0; 2];
            for item in &tile.items {
                if let oteryn_session::world_map::MapDefinition::Item(reference) = item.definition
                    && item.appearance_id != 0
                {
                    item_sprites.insert(reference.get(), item.appearance_id);
                }
                let appearance = index.get(u32::from(item.appearance_id));
                if let Some(appearance) = appearance {
                    let [west, north] = appearance.lying_over(sheets);
                    lying = [west.max(lying[0]), north.max(lying[1])];
                }
                let mut placement = Placement::at(
                    tile.position.x,
                    tile.position.y,
                    i32::from(tile.position.floor),
                );
                placement.count = item.count;
                placement.sub_type = item.sub_type;
                placement.hook = hook;
                if let Ok(mut frames) =
                    index.resolve_frames(sheets, u32::from(item.appearance_id), placement)
                    && let Some(resolved) = {
                        if appearance.is_some_and(|appearance| appearance.counted) {
                            frames.drain(..frames.len().saturating_sub(1));
                        }
                        frames.first()
                    }
                {
                    #[cfg(any(test, feature = "test-support"))]
                    if !resolved.cells.is_empty()
                        && let oteryn_session::world_map::MapDefinition::Item(reference) =
                            item.definition
                    {
                        native_resolved_items.push((tile.position, reference.get()));
                    }
                    let layer = if resolved.ground {
                        0
                    } else if resolved.ground_border {
                        1
                    } else if resolved.on_bottom {
                        2
                    } else if resolved.on_top {
                        4
                    } else {
                        3
                    };
                    cells += frames
                        .iter()
                        .map(|frame| frame.cells.len())
                        .max()
                        .unwrap_or(0);
                    within_draw_cap(cells)?;
                    let durations = appearance
                        .map(|appearance| appearance.phase_ms.as_slice())
                        .unwrap_or_default();
                    items.push((
                        layer,
                        appearance.is_some_and(|appearance| hoverable(layer, appearance)),
                        appearance.is_some_and(is_scenery),
                        resolved.elevation,
                        frames
                            .into_iter()
                            .enumerate()
                            .map(|(phase, frame)| {
                                (durations.get(phase).copied().unwrap_or(100), frame.cells)
                            })
                            .collect::<Vec<_>>(),
                    ));
                }
            }
            items.sort_by_key(|(layer, ..)| *layer);
            entries.push((tile.position, items, lying));
        }
        let mut player: [Vec<oteryn_client_assets::DrawCell>; 4] = Default::default();
        for (direction, cells) in (0..).zip(&mut player) {
            *cells = index
                .resolve_outfit(sheets, PLAYER_LOOK_TYPE, direction)
                .map_err(|error| error.to_string())?
                .cells;
            within_draw_cap(cells.len())?;
        }
        let shown = entries
            .iter()
            .flat_map(|(_, items, _)| {
                items
                    .iter()
                    .flat_map(|(.., frames)| frames.iter().flat_map(|(_, cells)| cells))
            })
            .chain(player.iter().flatten());
        let read = |sprite, x, y| {
            sheets
                .cell_rgba(sprite, x, y)
                .map_err(|error| error.to_string())
        };
        let (slots, own) = match store {
            Some(store) => (store.place_world(shown, read)?, None),
            None => (BTreeMap::new(), Some(WorldAtlas::prepare(shown, read)?)),
        };
        let slot = |cell: &oteryn_client_assets::DrawCell| match &own {
            Some(atlas) => atlas.slot(cell),
            None => slots
                .get(&(cell.sprite_id, cell.cell_x, cell.cell_y))
                .copied(),
        };
        let animations: Vec<_> = entries
            .iter()
            .map(|(position, items, lying)| {
                use oteryn_client_simulation::world::{item_height, stack_lifts};
                let (lifts, elevation) = stack_lifts(
                    items
                        .iter()
                        .map(|(layer, _, _, height, _)| (*layer, item_height(*height))),
                );
                let hovered = hovered_item(items.iter().map(|(layer, seen, ..)| (*layer, *seen)));
                let mut items: Vec<_> = items
                    .iter()
                    .zip(lifts)
                    .enumerate()
                    .map(|(index, ((layer, _, _, _, frames), lift))| ItemAnimation {
                        hovered: hovered == Some(index),
                        over: *layer == 4,
                        ground: *layer <= 1,
                        flat: *layer <= 1 && frames.iter().all(|(_, cells)| cells.len() <= 1),
                        frames: frames
                            .iter()
                            .map(|(duration, cells)| {
                                (
                                    *duration,
                                    cells
                                        .iter()
                                        .filter_map(|cell| project_cell(cell, lift, slot))
                                        .collect(),
                                )
                            })
                            .collect(),
                    })
                    .collect();
                // They are painted before everything else on the floor.
                items.sort_by_key(|item| !item.flat);
                TileAnimation {
                    position: *position,
                    elevation,
                    lying: *lying,
                    items,
                }
            })
            .collect();
        let tiles = animations
            .iter()
            .map(|animation| (animation.position, animation.sample(0)))
            .collect::<Vec<_>>();
        let player = player.map(|cells| {
            cells
                .iter()
                .filter_map(|cell| project_cell(cell, 0, slot))
                .collect()
        });
        let scenery = live_scenery(map, &entries, &covering_tiles);
        let own_atlas = own.is_some();
        let atlas = match own {
            Some(atlas) => atlas.into_image(),
            None => atlas_from_cells(builtin_rgba(), BUILTIN_CELLS)
                .map_err(|error| error.to_string())?,
        };
        let mut world = Self {
            effects: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            native_resolved_items,
            item_lights,
            minimap_colors,
            item_sprites,
            scenery: std::sync::Arc::new(scenery),
            center: (origin.x, origin.y, origin.floor),
            covering_tiles,
            blocked_tiles,
            raised_items,
            first_visible_floor: map.header.first_visible_floor,
            tiles: HashMap::new(),
            layers: BTreeMap::new(),
            player,
            atlas: std::sync::Arc::new(atlas),
            own_atlas,
            animations: animations
                .into_iter()
                .filter(|tile| tile.items.iter().any(|item| item.frames.len() > 1))
                .collect(),
        }
        .with_effect_catalog(effects.clone());
        for (position, tile) in tiles {
            world.insert_floor_tile(position, tile);
        }
        // Establish the shared clock before a caller captures its first sample time.
        // Initializing it during that sample can place the epoch after the supplied time,
        // leaving an exact full-cycle sample one millisecond short after truncation.
        if !world.animations.is_empty() {
            Self::animation_epoch(std::time::Instant::now());
        }
        Ok(world)
    }
}

/// An item of a tile: its layer, whether it lights up, whether it is scenery, its elevation and
/// its frames with their durations.
type StackItem = (
    u8,
    bool,
    bool,
    u32,
    Vec<(u32, Vec<oteryn_client_assets::DrawCell>)>,
);

/// The scenery of the live tiles at the places where the own floor shows them, the deepest floor
/// first. What a floor covers is not in sight and stays unknown.
fn live_scenery(
    map: &WorldMapViewSnapshot,
    entries: &[(oteryn_session::ActorPosition, Vec<StackItem>, [i32; 2])],
    covering: &std::collections::BTreeSet<(i16, i32, i32)>,
) -> Sight {
    use oteryn_client_simulation::world::{item_height, stack_lifts};
    let origin = map.header.origin;
    let (left, top) = SceneSize::LIVE.origin((origin.x, origin.y));
    let inside = |at: i32, first: i32, count: u32| {
        at.checked_sub(first)
            .and_then(|offset| u32::try_from(offset).ok())
            .is_some_and(|offset| offset < count)
    };
    let mut places = BTreeMap::<(i32, i32), (i16, Vec<Piece>)>::new();
    for (position, items, _) in entries {
        let floor = position.floor;
        let shift = i32::from(origin.floor) - i32::from(floor);
        let (Some(x), Some(y)) = (position.x.checked_sub(shift), position.y.checked_sub(shift))
        else {
            continue;
        };
        if floor < map.header.first_visible_floor
            || !inside(x, left, SceneSize::LIVE.columns)
            || !inside(y, top, SceneSize::LIVE.rows)
        {
            continue;
        }
        let (roof, pieces) = places.entry((x, y)).or_insert((i16::MAX, Vec::new()));
        if covering.contains(&(floor, position.x, position.y)) {
            *roof = floor.min(*roof);
        }
        let kept = || items.iter().filter(|(_, _, scenery, ..)| *scenery);
        let (lifts, _) =
            stack_lifts(kept().map(|(layer, _, _, height, _)| (*layer, item_height(*height))));
        for ((layer, _, _, _, frames), lift) in kept().zip(lifts) {
            let Some((_, cells)) = frames.first() else {
                continue;
            };
            pieces.extend(cells.iter().map(|cell| Piece {
                floor,
                flat: *layer <= 1 && cells.len() <= 1,
                cell: oteryn_client_assets::DrawCell {
                    offset_x: cell.offset_x - lift,
                    offset_y: cell.offset_y - lift,
                    ..*cell
                },
            }));
        }
    }
    places
        .into_iter()
        .map(|(place, (roof, mut pieces))| {
            pieces.retain(|piece| piece.floor <= roof);
            // Painter order, whatever the order of the window.
            pieces.sort_by_key(|piece| std::cmp::Reverse(piece.floor));
            (place, pieces.into())
        })
        .collect()
}

// A shared monotonic epoch keeps terrain phases stable when server windows are replaced.
static ANIMATION_EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

#[derive(Debug, Clone)]
pub(super) struct TileAnimation {
    position: oteryn_session::ActorPosition,
    elevation: i32,
    lying: [i32; 2],
    items: Vec<ItemAnimation>,
}

/// Whether an item of this layer can light up (`Tile::checkForDetachableThing`).
fn hoverable(layer: u8, item: &oteryn_client_assets::Appearance) -> bool {
    match layer {
        2 => !item.ignore_look && !item.fluid_container,
        3 => !item.ignore_look || item.usable || item.light.is_some(),
        4 => !item.ignore_look && item.lens_help,
        _ => false,
    }
}

/// The one that does: the uppermost common item, else the uppermost bottom item, else the
/// uppermost top item.
fn hovered_item(
    items: impl DoubleEndedIterator<Item = (u8, bool)> + ExactSizeIterator + Clone,
) -> Option<usize> {
    [3, 2, 4].into_iter().find_map(|wanted| {
        items
            .clone()
            .enumerate()
            .rev()
            .find_map(|(index, (layer, seen))| (seen && layer == wanted).then_some(index))
    })
}

#[derive(Debug, Clone)]
struct ItemAnimation {
    /// Lights up under the pointer.
    hovered: bool,
    over: bool,
    /// A ground or a border.
    ground: bool,
    /// A ground or a border of one cell.
    flat: bool,
    frames: Vec<(u32, Vec<Draw>)>,
}

impl TileAnimation {
    fn sample(&self, elapsed_ms: u128) -> MapTile {
        let mut tile = MapTile::default();
        self.sample_into(elapsed_ms, &mut tile);
        tile
    }

    fn sample_into(&self, elapsed_ms: u128, tile: &mut MapTile) {
        tile.under.clear();
        tile.over.clear();
        tile.hovered.clear();
        tile.elevation = self.elevation;
        tile.lying = self.lying;
        [tile.flat, tile.ground] = [0; 2];
        for item in &self.items {
            let period: u128 = item.frames.iter().map(|(ms, _)| u128::from(*ms)).sum();
            let mut phase_ms = elapsed_ms % period.max(1);
            for (duration, draws) in &item.frames {
                if phase_ms < u128::from(*duration) {
                    if item.hovered {
                        tile.hovered.extend_from_slice(draws);
                    }
                    if item.over {
                        tile.over.extend_from_slice(draws);
                    } else {
                        tile.under.extend_from_slice(draws);
                        if item.ground {
                            tile.ground = tile.under.len();
                        }
                        if item.flat {
                            tile.flat = tile.under.len();
                        }
                    }
                    break;
                }
                phase_ms -= u128::from(*duration);
            }
        }
        if self.items.is_empty() {
            tile.under.push(Draw {
                cell: MARKER_CELL,
                offset: [0, 0],
            });
        }
    }
}

impl World {
    /// The first supplied sample fixes the shared epoch, without a later wall-clock read.
    pub(crate) fn animation_epoch(now: std::time::Instant) -> std::time::Instant {
        *ANIMATION_EPOCH.get_or_init(|| now)
    }

    /// The tiles that look different now. Samples every item's own duration sequence, skipping
    /// elapsed frames after a stall.
    pub(crate) fn animated_tiles(
        &self,
        now: std::time::Instant,
    ) -> Vec<(oteryn_session::ActorPosition, MapTile)> {
        let mut changed = Vec::new();
        if self.animations.is_empty() {
            return changed;
        }
        let elapsed = now
            .saturating_duration_since(Self::animation_epoch(now))
            .as_millis();
        // Reuse storage across unchanged animated cells, including static
        // overlays on animated ground. Only a changed cell takes ownership.
        let mut tile = MapTile::default();
        for animation in self.animations.iter() {
            let position = animation.position;
            let Some((x, y)) = self.project_floor_tile(position) else {
                continue;
            };
            animation.sample_into(elapsed, &mut tile);
            if self.floor_tile(position.floor, x, y) != Some(&tile) {
                changed.push((position, std::mem::take(&mut tile)));
            }
        }
        changed
    }

    pub(crate) fn set_tiles(&mut self, tiles: Vec<(oteryn_session::ActorPosition, MapTile)>) {
        for (position, tile) in tiles {
            self.insert_floor_tile(position, tile);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn animated_at(&self, now: std::time::Instant) -> Option<Self> {
        let tiles = self.animated_tiles(now);
        (!tiles.is_empty()).then(|| {
            let mut next = self.clone();
            next.set_tiles(tiles);
            next
        })
    }
}

/// How far outside the window the tiles just left stay drawn. The camera trails a step that
/// arrives early, so it still shows them.
const TRAILING_TILES: i32 = 2;

/// Whether `position` is at most `TRAILING_TILES` outside the window around `origin`.
pub(crate) fn in_trailing_window(
    origin: oteryn_session::ActorPosition,
    position: oteryn_session::ActorPosition,
) -> bool {
    let steps = [-TRAILING_TILES, 0, TRAILING_TILES];
    steps.iter().any(|dx| {
        steps.iter().any(|dy| {
            let x = origin.x.saturating_add(*dx);
            let y = origin.y.saturating_add(*dy);
            oteryn_session::world_map::in_window(
                oteryn_session::ActorPosition { x, y, ..origin },
                position,
            )
        })
    })
}

/// Retain the bounded supplied geometry, including floors needed during a fade.
fn in_draw_window(map: &WorldMapViewSnapshot, position: oteryn_session::ActorPosition) -> bool {
    oteryn_session::world_map::floors_in_view(map.header.origin.floor)
        .is_some_and(|floors| floors.contains(&position.floor))
        && in_trailing_window(map.header.origin, position)
}

impl World {
    fn floor_shift(&self, floor: i16) -> i32 {
        i32::from(self.center.2) - i32::from(floor)
    }

    fn project_floor_tile(&self, position: oteryn_session::ActorPosition) -> Option<(i32, i32)> {
        let shift = self.floor_shift(position.floor);
        Some((
            position.x.checked_sub(shift)?,
            position.y.checked_sub(shift)?,
        ))
    }

    /// Resolve a projected cell from the front of the visible terrain stack.
    #[cfg(bevy_shell)]
    pub(crate) fn visible_tile_position(
        &self,
        tile: oteryn_renderer::TileCoord,
    ) -> Option<oteryn_session::ActorPosition> {
        let floor = self
            .draw_floors()
            .into_iter()
            .rev()
            .find(|floor| self.floor_tile(*floor, tile.x, tile.y).is_some())?;
        let shift = self.floor_shift(floor);
        Some(oteryn_session::ActorPosition {
            x: tile.x.checked_add(shift)?,
            y: tile.y.checked_add(shift)?,
            floor,
        })
    }

    fn insert_floor_tile(&mut self, position: oteryn_session::ActorPosition, tile: MapTile) {
        let Some(projected) = self.project_floor_tile(position) else {
            return;
        };
        if position.floor == self.center.2 {
            self.tiles.insert(projected, tile);
        } else {
            self.layers
                .entry(position.floor)
                .or_default()
                .insert(projected, tile);
        }
    }

    /// Painter order: the deepest floor first, the highest visible floor last.
    pub(crate) fn draw_floors(&self) -> Vec<i16> {
        self.all_draw_floors()
            .into_iter()
            .filter(|floor| *floor >= self.first_visible_floor)
            .collect()
    }

    pub(crate) fn all_draw_floors(&self) -> Vec<i16> {
        let mut floors: Vec<_> = self.layers.keys().copied().chain([self.center.2]).collect();
        floors.sort_unstable_by(|a, b| b.cmp(a));
        floors
    }

    pub(crate) fn floor_tile(&self, floor: i16, x: i32, y: i32) -> Option<&MapTile> {
        if floor == self.center.2 {
            self.tiles.get(&(x, y))
        } else {
            self.layers.get(&floor)?.get(&(x, y))
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "world/tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "world_light_tests.rs"]
mod light_tests;
