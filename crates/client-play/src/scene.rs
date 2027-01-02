//! The tile scene: real map sprites from a [`World`] around the own actor, overlay markers,
//! the own player's outfit and the target highlight (CLIENT-VIS-1).
//!
//! View coordinates are the session's; `anchor` is added to reach map coordinates, so a session
//! whose positions are not map positions still draws the start area around its actor.

use crate::input::{StepDir, TargetKind, Targetable};
use crate::map::{BLACK_CELL, Draw, MARKER_CELL, MAX_TILE_DRAWS, SCAN_MARGIN, World};
use oteryn_client_simulation::scene::{scan_tiles, scene_origin};
use oteryn_renderer::{
    AtlasImage, BatchError, MAX_BATCH_QUADS, SpriteBatch, TileBatch, TileCoord, TileView,
};
use std::sync::Arc;

/// Compatibility exports for the deterministic viewport policy.
pub use oteryn_client_simulation::scene::{SCENE_COLUMNS, SCENE_ROWS, SCENE_TILE_PX, SceneSize};

// A full view plus the minimap (background, terrain, creature and user marker per cell, plus own marker)
// fits one sprite batch.
// One floor (map cells, a marker per tile, the player and the target) fits one sprite batch.
// The renderer also bounds the aggregate draws from the visible floors.
const _: () = assert!(
    ((SceneSize::LIVE.columns + SCAN_MARGIN as u32) * (SceneSize::LIVE.rows + SCAN_MARGIN as u32))
        as usize
        * (MAX_TILE_DRAWS + 1)
        + MAX_TILE_DRAWS
        + (31 * 29 * 4 + 1)
        < MAX_BATCH_QUADS
);

#[derive(Clone, Debug)]
struct ActorDraw {
    residual: [f32; 2],
    entity: oteryn_session::EntityRef,
    floor: i16,
    tile: TileCoord,
    /// Where the actor is on its step.
    stride: painter::Stride,
    /// The displacement of its outfit.
    displacement: [i32; 2],
    /// The displacement its name and bar follow: the one of its mount, if it has one.
    anchor: [i32; 2],
    /// Without health it is not drawn.
    dead: bool,
    draws: Vec<Draw>,
}

#[derive(Debug, Clone)]
pub struct Scene {
    drome_hazards: Vec<drome_hazards::GroundWarning>,
    actor_clocks: actor_motion::ActorClocks,
    minimap: bool,
    #[cfg(bevy_shell)]
    minimap_quads: std::ops::Range<usize>,
    /// Fixed sprite ranges: the own actor and screen overlays.
    pub player_quads: Vec<std::ops::Range<usize>>,
    /// Retained corner gauges and circles omitted by the Bevy HUD.
    #[cfg(bevy_shell)]
    pub native_hud_quads: std::ops::Range<usize>,
    floor_separator: u8,
    /// How many of the sprites are the map itself; names, marks and texts follow them.
    #[cfg(bevy_shell)]
    map_quads: usize,
    #[cfg(bevy_shell)]
    floor_quads: Vec<(std::ops::Range<usize>, i16)>,
    minimap_state: Option<crate::play::feature_local_minimap::state::SharedMinimap>,
    pub minimap_memory: crate::play::MinimapMemory,
    pub(crate) minimap_floor: i16,
    pub minimap_origin: Option<oteryn_session::ActorPosition>,
    world: Arc<World>,
    /// `None` draws no map: the session is on a floor the loaded map does not cover.
    anchor: Option<TileCoord>,
    own: TileCoord,
    facing: StepDir,
    pub scroll: [f32; 2],
    /// The live tiles, which are all that is drawn of the world as it is now.
    view: TileView,
    /// The tiles on the map in all; the ones around `view` lie in fog.
    shown: SceneSize,
    tiles: TileBatch,
    /// The size of the atlas that `tiles` was made for.
    tiled: (u32, u32),
    sprites: SpriteBatch,
    pub(crate) defer_sprites: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) sprite_passes: usize,
    visible: Vec<Targetable>,
    pub target_frame: bool,
    target: Option<Targetable>,
    stack_depth: usize,
    cache: appearance_cache::PresentationCache,
    own_identity: Option<[u8; 16]>,
    own_draws: Option<Vec<Draw>>,
    own_anchor: [i32; 2],
    actor_draws: Vec<ActorDraw>,
    object_draws: Vec<(oteryn_session::ActorPosition, u32, Vec<Draw>)>,
    /// The tiles a corpse lying on this one covers, west and north.
    lying: Vec<(oteryn_session::ActorPosition, [i32; 2])>,
    pub(crate) floor_visuals: Vec<FloorVisual>,
    pub(crate) actor_squares: Vec<ActorSquares>,
    names: Vec<(TileCoord, appearance_cache::NameLabel)>,
    name_entities: Vec<oteryn_session::EntityRef>,
    creature_icons: Vec<creature_icons::CreatureIcons>,
    /// The bars of the player below the first one.
    pub own_bar_rows: u8,
    name_visibility: [bool; 3],
    name_marks: bool,
    npc_names: bool,
    label_scale: u16,
}

impl Scene {
    /// The view centred on `own`, the player facing `facing`, with one marker per overlay
    /// object tile.
    pub fn centered_on(
        world: Arc<World>,
        anchor: Option<TileCoord>,
        own: TileCoord,
        facing: StepDir,
        markers: &[TileCoord],
    ) -> Result<Self, BatchError> {
        Self::centered_with(world, anchor, own, facing, markers, &[])
    }

    /// [`Self::centered_on`] with the other visible entities the server reports, each drawn as a
    /// glyph on its tile and selectable by a click.
    pub fn centered_with(
        world: Arc<World>,
        anchor: Option<TileCoord>,
        own: TileCoord,
        facing: StepDir,
        markers: &[TileCoord],
        entities: &[Targetable],
    ) -> Result<Self, BatchError> {
        let mut scene = Self::unpainted(world, anchor, own, facing, markers, entities)?;
        scene.rebuild_sprites()?;
        Ok(scene)
    }

    fn unpainted(
        world: Arc<World>,
        anchor: Option<TileCoord>,
        own: TileCoord,
        facing: StepDir,
        markers: &[TileCoord],
        entities: &[Targetable],
    ) -> Result<Self, BatchError> {
        let (x, y) = scene_origin((own.x, own.y));
        let origin = TileCoord::new(x, y);
        let SceneSize { columns, rows } = SceneSize::LIVE;
        let view = TileView::new(origin, SCENE_TILE_PX, columns, rows)?;
        let tiles = blank_tiles(&view, world.atlas())?;
        let tiled = (world.atlas().width(), world.atlas().height());
        let visible = markers
            .iter()
            .map(|&tile| Targetable {
                tile,
                kind: TargetKind::Object,
                glyph: false,
                entity: None,
                item: None,
            })
            .chain(entities.iter().copied())
            .chain([Targetable {
                tile: own,
                kind: TargetKind::Entity,
                glyph: false,
                entity: None,
                item: None,
            }])
            .collect();
        Ok(Self {
            drome_hazards: Vec::new(),
            minimap: false,
            #[cfg(bevy_shell)]
            minimap_quads: 0..0,
            player_quads: Vec::new(),
            #[cfg(bevy_shell)]
            native_hud_quads: 0..0,
            floor_separator: 0,
            #[cfg(bevy_shell)]
            map_quads: 0,
            #[cfg(bevy_shell)]
            floor_quads: Vec::new(),
            minimap_state: None,
            minimap_floor: 7,
            minimap_memory: Default::default(),
            minimap_origin: None,
            world,
            anchor,
            own,
            facing,
            scroll: [0.; 2],
            view,
            shown: SceneSize::LIVE,
            tiles,
            tiled,
            sprites: SpriteBatch::new(),
            defer_sprites: false,
            #[cfg(any(test, feature = "test-support"))]
            sprite_passes: 0,
            visible,
            target_frame: true,
            target: None,
            stack_depth: 0,
            cache: appearance_cache::PresentationCache::default(),
            own_identity: None,
            own_draws: None,
            own_anchor: [0; 2],
            actor_draws: Vec::new(),
            object_draws: Vec::new(),
            lying: Vec::new(),
            actor_clocks: actor_motion::ActorClocks::default(),
            floor_visuals: Vec::new(),
            actor_squares: Vec::new(),
            names: Vec::new(),
            name_entities: Vec::new(),
            creature_icons: Vec::new(),
            own_bar_rows: 0,
            name_visibility: [true; 3],
            name_marks: true,
            npc_names: true,
            label_scale: 100,
        })
    }

    /// Animation samples only replace tile draws. The next presentation pass
    /// paints these using the same atlas, camera, entity poses and visible set.
    pub(crate) fn set_animation_world(&mut self, world: Arc<World>) {
        self.world = world;
    }

    pub fn open_cells(&mut self) {
        self.cache.open(&self.world);
    }

    /// Adapts to the size of the atlas; `true` when the sprites have to be painted again too.
    pub fn follow_atlas(&mut self) -> Result<bool, BatchError> {
        let size = (self.atlas().width(), self.atlas().height());
        if self.tiled == size {
            return Ok(false);
        }
        self.tiles = blank_tiles(&self.view, self.atlas())?;
        self.tiled = size;
        if self.sprites.lighting.palette.is_some() {
            self.sprites.lighting.palette = self
                .atlas()
                .uv_rect(oteryn_renderer::world::PALETTE_CELL)
                .ok();
        }
        Ok(true)
    }

    /// The cells of the scene and what is known about them, to move into another scene.
    pub(crate) fn take_cells(&mut self) -> SceneCells {
        SceneCells(std::mem::take(&mut self.cache))
    }

    pub(crate) fn put_cells(&mut self, cells: SceneCells) {
        self.cache = cells.0;
    }

    /// How many tiles the map shows, with the own actor in the middle, and how large they are.
    /// The view has the live ones among them.
    pub fn set_zoom(&mut self, tile_px: u32, size: SceneSize) -> Result<(), BatchError> {
        if self.view.tile_px() == tile_px && self.shown == size {
            return Ok(());
        }
        let live = size.live();
        let (x, y) = live.origin((self.own.x, self.own.y));
        self.view = TileView::new(TileCoord::new(x, y), tile_px, live.columns, live.rows)?;
        self.shown = size;
        self.tiles = blank_tiles(&self.view, self.atlas())?;
        self.tiled = (self.atlas().width(), self.atlas().height());
        self.follow_fog();
        self.follow_atlas()?;
        self.rebuild_sprites()
    }

    pub fn set_ambient(&mut self, ambient: [u8; 3]) -> Result<(), BatchError> {
        self.sprites.lighting.ambient = ambient;
        self.sprites.lighting.palette = self
            .atlas()
            .uv_rect(oteryn_renderer::world::PALETTE_CELL)
            .ok();
        Ok(())
    }

    /// Rebuilds base sprites before appending this frame's transient visual quads.
    pub(crate) fn presentation_base(
        &mut self,
    ) -> Result<(&TileView, &AtlasImage, &mut SpriteBatch), BatchError> {
        self.rebuild_sprites()?;
        self.sprites.lighting.emissive_from = Some(self.sprites.len());
        let atlas = self.cache.atlas().unwrap_or(self.world.atlas());
        Ok((&self.view, atlas, &mut self.sprites))
    }

    /// Turns the player to `facing`, keeping the target.
    pub fn set_facing(&mut self, facing: StepDir) -> Result<(), BatchError> {
        self.facing = facing;
        self.rebuild_sprites()
    }

    pub fn clear_target(&mut self) -> Result<(), BatchError> {
        self.target = None;
        self.rebuild_sprites()
    }

    #[must_use]
    pub const fn facing(&self) -> StepDir {
        self.facing
    }

    /// The cells of the session, or the ones of the world before anything needed more.
    #[must_use]
    pub fn atlas(&self) -> &AtlasImage {
        self.cache.atlas().unwrap_or(self.world.atlas())
    }

    /// Changes with every pixel of [`Self::atlas`].
    #[cfg(any(test, bevy_shell))]
    pub fn atlas_revision(&self) -> u64 {
        self.cache.revision()
    }

    /// The atlas cells written after the revision `seen`.
    #[cfg(bevy_shell)]
    pub fn changed_cells(&self, seen: u64) -> impl Iterator<Item = u16> {
        self.cache.changed_since(seen)
    }

    /// The newest revision that wrote a cell of `draws`.
    #[cfg(bevy_shell)]
    pub fn artwork_revision(&self, draws: &[Draw]) -> u64 {
        self.cache.revision_of(draws)
    }

    #[must_use]
    pub const fn view(&self) -> &TileView {
        &self.view
    }

    /// The columns and rows of tiles on the map, the ones in the fog included.
    #[must_use]
    pub const fn size(&self) -> SceneSize {
        self.shown
    }

    /// The width and height of the map in pixels, the fog included. The view is in the middle.
    #[must_use]
    pub const fn shown_px(&self) -> (u32, u32) {
        let side = self.view.tile_px();
        (self.shown.columns * side, self.shown.rows * side)
    }

    /// Whether the map shows more than the live tiles.
    #[must_use]
    pub fn fogged(&self) -> bool {
        self.shown != self.shown.live()
    }

    /// The remembered scenery in the fog in painter order, in source pixels from the own tile.
    #[must_use]
    pub const fn fog(&self) -> &Arc<[Draw]> {
        self.cache.fog.drawn()
    }

    /// Remembers the scenery of the live tiles of `world`, which the map window just brought.
    pub(crate) fn remember_scenery(&mut self, scope: fog::Scope, world: &World) {
        self.cache.fog.record(scope, world.center(), &world.scenery);
    }

    pub(crate) fn forget_scenery(&mut self) {
        self.cache.fog.forget();
    }

    /// Has the pictures ready that the fog shows around the player now.
    fn follow_fog(&mut self) {
        if self.fogged() && self.anchor.is_some() {
            self.cache.draw_fog(fog::Around {
                own: (self.own.x, self.own.y),
                floor: self.world.center().2,
                shown: self.shown,
            });
        } else {
            self.cache.fog.clear();
        }
    }

    #[must_use]
    pub const fn tiles(&self) -> &TileBatch {
        &self.tiles
    }

    /// Sprite-batch quad ranges that stay put while the camera scrolls with a walk.
    #[must_use]
    pub fn player_quads(&self) -> &[std::ops::Range<usize>] {
        &self.player_quads
    }

    /// Exact overlay partition for frontends which place the minimap in a sidebar.
    #[cfg(bevy_shell)]
    pub fn minimap_quad_range(&self) -> std::ops::Range<usize> {
        self.minimap_quads.clone()
    }

    #[cfg(bevy_shell)]
    pub fn health_circle_center(&self) -> [f32; 2] {
        let [x, y] = self.view.tile_to_screen(self.own);
        let half = self.view.tile_px() as f32 / 2.;
        [x + half, y + half]
    }

    #[must_use]
    pub const fn sprites(&self) -> &SpriteBatch {
        &self.sprites
    }
}

/// The cells of a [`Scene`] on the way to another one.
pub(crate) struct SceneCells(appearance_cache::PresentationCache);

fn blank_tiles(view: &TileView, atlas: &AtlasImage) -> Result<TileBatch, BatchError> {
    let cells = vec![BLACK_CELL; (view.columns() * view.rows()) as usize];
    TileBatch::from_cells(view, atlas, &cells)
}

#[cfg(any(test, feature = "test-support"))]
mod tests;

#[path = "features/0011-world-interaction/scene.rs"]
mod world_interaction;

#[path = "features/0502-actor-motion/scene.rs"]
mod actor_motion;

#[path = "features/0006-world-spatial-entities/creature_icons.rs"]
mod creature_icons;
#[cfg(bevy_shell)]
pub use creature_icons::icon_pixels as creature_icon_pixels;
pub(crate) use creature_icons::{paint as paint_picture, summon as summon_icon};
mod composition;
pub(crate) mod fog;
#[cfg(bevy_shell)]
pub mod hover;
mod lights;
#[path = "features/0006-world-spatial-entities/scene.rs"]
mod live_entities;
#[path = "features/local-minimap/scene.rs"]
mod minimap;
mod name_layout;
pub(crate) mod painter;
pub(crate) use painter::{ActorSquares, FloorVisual, Square, palette_uv};
#[path = "features/local-reference-preferences/scene_hud.rs"]
mod reference_hud;

#[path = "features/0006-world-spatial-entities/cache.rs"]
mod appearance_cache;
#[cfg(bevy_shell)]
pub(crate) use appearance_cache::ItemFlags;
pub(crate) use appearance_cache::{HudIconCells, NameLabel};

#[path = "features/0023-presentation/scene.rs"]
mod visual_scene;

#[path = "features/0019-world-light/scene.rs"]
pub mod floor_lighting;

#[path = "features/0170-arena/scene.rs"]
mod drome_hazards;
pub(crate) use drome_hazards::GroundWarning;

#[path = "features/0451-personal-map-marks/scene.rs"]
mod personal_map_marks;
