use super::Minimap;
use oteryn_client_ui::minimap::{
    COLUMNS, HEIGHT, ROWS, TILE_PX, WIDTH, pixel_to_tile, tile_px, tile_to_pixel,
};

/// A piece of the drawn map: its left, top, width and height in pixels, its first tile and how
/// many tiles it covers in each direction.
pub(crate) struct Block {
    pub(crate) rect: [i32; 4],
    pub(crate) tile: (i32, i32),
    pub(crate) span: i32,
}

impl Minimap {
    /// OTClient `game_minimap/minimap.lua` `onPositionChange`: every step of the player shows
    /// the player again, except while the map is dragged.
    pub fn follow(&mut self, x: i32, y: i32, floor: i16) {
        if self.own != (x, y, floor) && !self.dragging {
            self.tracking = true;
        }
        self.own = (x, y, floor);
        if self.tracking {
            self.x = x;
            self.y = y;
            self.floor = floor;
        }
    }
    // Invoked by native Windows controls; the headless tests exercise the same state.
    #[allow(dead_code)]
    pub fn pan(&mut self, dx: i32, dy: i32) {
        let tiles = self.zoom.max(1);
        self.shift(dx.saturating_mul(tiles), dy.saturating_mul(tiles));
    }
    /// Moves the camera by whole tiles, whatever the zoom is.
    pub fn shift(&mut self, dx: i32, dy: i32) {
        self.tracking = false;
        self.x = self.x.saturating_add(dx).clamp(0, 65_535);
        self.y = self.y.saturating_add(dy).clamp(0, 65_535);
    }
    /// The tile under a pixel of the drawn map.
    pub fn position(&self, x: i32, y: i32) -> Option<(i32, i32, i16)> {
        if !(0..WIDTH).contains(&x) || !(0..HEIGHT).contains(&y) {
            return None;
        }
        let position = (
            self.x.checked_add(pixel_to_tile(x, COLUMNS, self.zoom))?,
            self.y.checked_add(pixel_to_tile(y, ROWS, self.zoom))?,
            self.floor,
        );
        ((0..=65_535).contains(&position.0) && (0..=65_535).contains(&position.1))
            .then_some(position)
    }
    /// The first pixel of a tile, also beyond the edges.
    pub(crate) fn pixel(&self, x: i32, y: i32) -> [i32; 2] {
        [
            tile_to_pixel(x.saturating_sub(self.x), COLUMNS, self.zoom),
            tile_to_pixel(y.saturating_sub(self.y), ROWS, self.zoom),
        ]
    }
    /// The first pixel of an icon in the middle of a tile, also beyond the edges.
    pub(crate) fn icon_pixel(&self, x: i32, y: i32) -> [i32; 2] {
        let middle = (tile_px(self.zoom) - TILE_PX as i32) / 2;
        self.pixel(x, y).map(|at| at.saturating_add(middle))
    }
    /// [`Self::icon_pixel`] of an icon that is wholly on the map.
    pub(crate) fn whole_icon(&self, x: i32, y: i32) -> Option<[i32; 2]> {
        let icon = TILE_PX as i32;
        let [left, top] = self.icon_pixel(x, y);
        ((0..=WIDTH - icon).contains(&left) && (0..=HEIGHT - icon).contains(&top))
            .then_some([left, top])
    }
    /// The drawn map in rows: whole tiles while they have [`TILE_PX`] pixels or more, else pieces
    /// down to one pixel.
    pub(crate) fn blocks(&self) -> impl Iterator<Item = Block> + '_ {
        let cell = TILE_PX as i32;
        let zoom = self.zoom.max(1);
        let side = if self.zoom <= 1 {
            tile_px(self.zoom)
        } else {
            (cell / zoom).max(1)
        };
        let first = |cells| {
            let at = tile_to_pixel(pixel_to_tile(0, cells, self.zoom), cells, self.zoom);
            if self.zoom <= 1 { at } else { 0 }
        };
        let (first_left, first_top) = (first(COLUMNS), first(ROWS));
        let step = side.unsigned_abs() as usize;
        (first_top..HEIGHT).step_by(step).flat_map(move |top| {
            (first_left..WIDTH).step_by(step).filter_map(move |left| {
                let (x, y) = (left.max(0), top.max(0));
                let (tx, ty, _) = self.position(x, y)?;
                Some(Block {
                    rect: [
                        x,
                        y,
                        (left + side).min(WIDTH) - x,
                        (top + side).min(HEIGHT) - y,
                    ],
                    tile: (tx, ty),
                    span: (zoom / cell).max(1),
                })
            })
        })
    }
}
