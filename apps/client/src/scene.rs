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
pub use oteryn_client_simulation::scene::{SCENE_COLUMNS, SCENE_ROWS, SCENE_TILE_PX};

// A full view plus the minimap (background, terrain, creature and user marker per cell, plus own marker)
// fits one sprite batch.
// One floor (map cells, a marker per tile, the player and the target) fits one sprite batch.
// The renderer also bounds the aggregate draws from the visible floors.
const _: () = assert!(
    ((SCENE_COLUMNS + SCAN_MARGIN as u32) * (SCENE_ROWS + SCAN_MARGIN as u32)) as usize
        * (MAX_TILE_DRAWS + 1)
        + MAX_TILE_DRAWS
        + (31 * 25 * 4 + 1)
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
    pub(crate) player_quads: Vec<std::ops::Range<usize>>,
    /// Retained corner gauges and circles omitted by the Bevy HUD.
    #[cfg(bevy_shell)]
    pub(crate) native_hud_quads: std::ops::Range<usize>,
    floor_separator: u8,
    /// How many of the sprites are the map itself; names, marks and texts follow them.
    #[cfg(bevy_shell)]
    map_quads: usize,
    #[cfg(bevy_shell)]
    floor_quads: Vec<(std::ops::Range<usize>, i16)>,
    minimap_state: Option<crate::play::feature_local_minimap::state::SharedMinimap>,
    pub(crate) minimap_memory: crate::play::MinimapMemory,
    pub(crate) minimap_floor: i16,
    pub(crate) minimap_origin: Option<oteryn_session::ActorPosition>,
    world: Arc<World>,
    lit_atlas: Option<AtlasImage>,
    /// `None` draws no map: the session is on a floor the loaded map does not cover.
    anchor: Option<TileCoord>,
    own: TileCoord,
    facing: StepDir,
    pub(crate) scroll: [f32; 2],
    view: TileView,
    tiles: TileBatch,
    sprites: SpriteBatch,
    pub(crate) defer_sprites: bool,
    #[cfg(test)]
    pub(crate) sprite_passes: usize,
    visible: Vec<Targetable>,
    pub(crate) target_frame: bool,
    target: Option<Targetable>,
    stack_depth: usize,
    presentation_atlas: Option<Arc<AtlasImage>>,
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
    pub(crate) own_bar_rows: u8,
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
        let (x, y) = scene_origin((own.x, own.y));
        let origin = TileCoord::new(x, y);
        let view = TileView::new(origin, SCENE_TILE_PX, SCENE_COLUMNS, SCENE_ROWS)?;
        let cells = vec![BLACK_CELL; (SCENE_COLUMNS * SCENE_ROWS) as usize];
        let tiles = TileBatch::from_cells(&view, world.atlas(), &cells)?;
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
        let mut scene = Self {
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
            lit_atlas: None,
            anchor,
            own,
            facing,
            scroll: [0.; 2],
            view,
            tiles,
            sprites: SpriteBatch::new(),
            defer_sprites: false,
            #[cfg(test)]
            sprite_passes: 0,
            visible,
            target_frame: true,
            target: None,
            stack_depth: 0,
            presentation_atlas: None,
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
        };
        scene.rebuild_sprites()?;
        Ok(scene)
    }

    /// Animation samples only replace tile draws. The next presentation pass
    /// paints these using the same atlas, camera, entity poses and visible set.
    pub(crate) fn set_animation_world(&mut self, world: Arc<World>) {
        debug_assert!(std::ptr::eq(self.world.atlas(), world.atlas()));
        self.world = world;
    }

    pub fn set_weather(&mut self, color: [u8; 3], strength: u8) {
        self.lit_atlas = Some(oteryn_renderer::weather_atlas(
            self.atlas(),
            color,
            strength,
        ));
    }
    pub fn set_tile_px(&mut self, tile_px: u32) -> Result<(), BatchError> {
        if self.view.tile_px() == tile_px {
            return Ok(());
        }
        self.view = TileView::new(self.view.origin(), tile_px, SCENE_COLUMNS, SCENE_ROWS)?;
        let cells = vec![BLACK_CELL; (SCENE_COLUMNS * SCENE_ROWS) as usize];
        self.tiles = TileBatch::from_cells(&self.view, self.atlas(), &cells)?;
        self.rebuild_sprites()
    }

    pub fn set_ambient(&mut self, ambient: [u8; 3]) -> Result<(), BatchError> {
        self.sprites.lighting.ambient = ambient;
        self.sprites.lighting.palette = self
            .unlit_atlas()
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
        let atlas = self
            .lit_atlas
            .as_ref()
            .or(self.presentation_atlas.as_deref())
            .unwrap_or_else(|| self.world.atlas());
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

    /// Painter order over the scrolled viewport and guard tiles; the target is drawn last.
    fn rebuild_sprites(&mut self) -> Result<(), BatchError> {
        if self.defer_sprites {
            return Ok(());
        }
        #[cfg(test)]
        {
            self.sprite_passes += 1;
        }
        let (mut sprites, dimmed, floor_quads, player_quads) = self.world_sprites()?;
        #[cfg(bevy_shell)]
        {
            self.floor_quads = floor_quads;
        }
        #[cfg(not(bevy_shell))]
        let _ = floor_quads;
        let atlas = self.atlas();
        self.draw_drome_hazards(&mut sprites, atlas)?;
        #[cfg(bevy_shell)]
        {
            self.map_quads = sprites.len();
        }
        let mut player_quads: Vec<_> = player_quads.into_iter().collect();
        let scale = f32::from(self.label_scale) / 100.0;
        if !self.names.is_empty() && !(1..=200).contains(&self.label_scale) {
            return Err(BatchError::InvalidView);
        }
        for (index, (tile, label)) in self.names.iter().enumerate() {
            let name_start = sprites.len();
            if let Some(place) = self.name_information(index) {
                label.draw(&mut sprites, atlas, place.name, scale)?;
            }
            if *tile == self.own {
                player_quads.push(name_start..sprites.len());
            }
        }
        self.draw_creature_icons(&mut sprites, &mut player_quads)?;
        self.player_quads = player_quads;
        let opacity = std::mem::take(&mut sprites.lighting.opacity);
        sprites.lighting.clone_from(&self.sprites.lighting);
        sprites.lighting.opacity = opacity;
        sprites.lighting.dimmed = dimmed;
        self.sprites = sprites;
        #[cfg(bevy_shell)]
        let start = self.sprites.instances().len();
        if self.minimap {
            self.draw_minimap()?;
        }
        #[cfg(bevy_shell)]
        {
            self.minimap_quads = start..self.sprites.instances().len();
            self.native_hud_quads = 0..0;
        }
        Ok(())
    }

    #[must_use]
    pub const fn facing(&self) -> StepDir {
        self.facing
    }

    fn unlit_atlas(&self) -> &AtlasImage {
        self.presentation_atlas
            .as_deref()
            .unwrap_or_else(|| self.world.atlas())
    }

    #[must_use]
    pub fn atlas(&self) -> &AtlasImage {
        self.lit_atlas
            .as_ref()
            .unwrap_or_else(|| self.unlit_atlas())
    }

    #[must_use]
    pub const fn view(&self) -> &TileView {
        &self.view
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
    pub(crate) fn minimap_quad_range(&self) -> std::ops::Range<usize> {
        self.minimap_quads.clone()
    }

    #[cfg(bevy_shell)]
    pub(crate) const fn map_quads(&self) -> usize {
        self.map_quads
    }

    #[cfg(bevy_shell)]
    pub(crate) fn health_circle_center(&self) -> [f32; 2] {
        let [x, y] = self.view.tile_to_screen(self.own);
        let half = self.view.tile_px() as f32 / 2.;
        [x + half, y + half]
    }

    #[must_use]
    pub const fn sprites(&self) -> &SpriteBatch {
        &self.sprites
    }
}

#[cfg(test)]
mod tests;

#[path = "features/0011-world-interaction/scene.rs"]
mod world_interaction;

#[path = "features/0502-actor-motion/scene.rs"]
mod actor_motion;

#[path = "features/0006-world-spatial-entities/creature_icons.rs"]
mod creature_icons;
pub(crate) use creature_icons::summon as summon_icon;
#[cfg(bevy_shell)]
pub(crate) mod hover;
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
pub(crate) use appearance_cache::HudIconCells;

#[path = "features/0023-presentation/scene.rs"]
mod visual_scene;

#[path = "features/0019-world-light/scene.rs"]
pub(crate) mod floor_lighting;

#[path = "features/0170-arena/scene.rs"]
mod drome_hazards;
pub(crate) use drome_hazards::GroundWarning;

#[path = "features/0451-personal-map-marks/scene.rs"]
mod personal_map_marks;
