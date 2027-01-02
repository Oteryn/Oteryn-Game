//! How much of the map there is to see: the live tiles and the fog around them.
use super::*;

impl Scene {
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
    pub(super) fn follow_fog(&mut self) {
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
}
