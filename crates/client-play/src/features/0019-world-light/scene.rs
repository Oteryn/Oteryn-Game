//! Floor separation follows the actual culled painter ranges sent to the renderer.
use super::*;
type FloorQuads = Vec<(std::ops::Range<usize>, i16)>;
type Dimming = Vec<(std::ops::Range<usize>, u8)>;
type WorldSprites = (
    SpriteBatch,
    Dimming,
    FloorQuads,
    Option<std::ops::Range<usize>>,
);

impl Scene {
    pub(crate) fn has_roof(&self) -> bool {
        let Some(anchor) = self.anchor else {
            return false;
        };
        self.world.draw_floors().into_iter().any(|floor| {
            floor < self.world.center().2
                && self
                    .world
                    .floor_tile(floor, self.own.x + anchor.x, self.own.y + anchor.y)
                    .is_some_and(|tile| !tile.under.is_empty() || !tile.over.is_empty())
        })
    }
    /// The tiles of the view, and `margin` more on every side, whose floor on the screen has
    /// terrain on a floor above it. The server also sends the floors that are cut away, so a room
    /// counts while its roof is not drawn. A drawn roof itself lies open.
    #[must_use]
    pub fn sheltered_tiles(&self, margin: i32) -> Vec<TileCoord> {
        let Some(anchor) = self.anchor else {
            return Vec::new();
        };
        // The deepest floor first.
        let floors = self.world.all_draw_floors();
        let filled = |floor: i16, x: i32, y: i32| {
            self.world
                .floor_tile(floor, x, y)
                .is_some_and(|tile| !tile.under.is_empty() || !tile.over.is_empty())
        };
        let sheltered = |tile: &TileCoord| {
            let x = tile.x.saturating_add(anchor.x);
            let y = tile.y.saturating_add(anchor.y);
            let Some(shown) = floors
                .iter()
                .copied()
                .filter(|floor| *floor >= self.world.first_visible_floor)
                .rev()
                .find(|floor| filled(*floor, x, y))
            else {
                return false;
            };
            // Every floor up is drawn one tile further north west.
            floors.iter().any(|floor| {
                let up = i32::from(shown) - i32::from(*floor);
                up > 0 && filled(*floor, x.saturating_sub(up), y.saturating_sub(up))
            })
        };
        let origin = self.view.origin();
        let along = |start: i32, tiles: u32| {
            start.saturating_sub(margin)..start.saturating_add(tiles as i32).saturating_add(margin)
        };
        along(origin.y, self.view.rows())
            .flat_map(|y| along(origin.x, self.view.columns()).map(move |x| TileCoord::new(x, y)))
            .filter(sheltered)
            .collect()
    }
    pub(crate) fn set_floor_separator(&mut self, value: u8) -> Result<(), BatchError> {
        if self.floor_separator != value {
            self.floor_separator = value;
            self.rebuild_sprites()?;
        }
        Ok(())
    }
    /// The sprites in painter order, the dimmed floor ranges, the per-floor quad ranges and the
    /// quads of the player's own outfit (which a scrolling camera leaves in place).
    pub(super) fn world_sprites(&self) -> Result<WorldSprites, BatchError> {
        let atlas = self.atlas();
        let mut sprites = SpriteBatch::new();
        let mut lower_end = 0;
        let mut player = None::<std::ops::Range<usize>>;
        let mut floor_quads = Vec::new();
        let limit = MAX_BATCH_QUADS - usize::from(self.target.is_some() && self.target_frame);
        #[cfg(bevy_shell)]
        let floors = self.world.all_draw_floors();
        #[cfg(not(bevy_shell))]
        let floors = self.world.draw_floors();
        for floor in floors {
            let start = sprites.len();
            self.paint_floor(floor, limit, &mut sprites, &mut player)?;
            floor_quads.push((start..sprites.len(), floor));
            if floor > self.world.center().2 {
                lower_end = sprites.len();
            }
        }
        // The floor separator is a single shadow over everything already
        // painted below the current floor, including missiles on those floors.
        let dimmed = if self.floor_separator != 0 && lower_end != 0 {
            vec![(0..lower_end, self.floor_separator)]
        } else {
            Vec::new()
        };
        if let Some(target) = self.target.filter(|_| self.target_frame) {
            sprites.push(&self.view, atlas, target.tile, crate::map::TARGET_CELL)?;
        }
        Ok((sprites, dimmed, floor_quads, player))
    }
}

#[cfg(bevy_shell)]
impl Scene {
    pub fn floor_quad_ranges(&self) -> &[(std::ops::Range<usize>, i16)] {
        &self.floor_quads
    }

    pub fn first_visible_floor(&self) -> i16 {
        self.world.first_visible_floor
    }
}

/// The new opacity of a floor that fades for `fade_ms`; zero shows or hides it at once, as
/// `canFloorFade` of OTClient. Reversals retain current opacity.
#[cfg(any(bevy_shell, test, feature = "test-support"))]
pub fn fade_alpha(alpha: f32, visible: bool, elapsed_seconds: f32, fade_ms: u16) -> f32 {
    let end = if visible { 1.0 } else { 0.0 };
    if fade_ms == 0 {
        return end;
    }
    let step = elapsed_seconds * 1000. / f32::from(fade_ms);
    if visible {
        (alpha + step).min(end)
    } else {
        (alpha - step).max(end)
    }
}

#[cfg(any(test, feature = "test-support"))]
mod floorfade_tests {
    #[test]
    fn floor_fade_alpha_over_time() {
        assert_eq!(super::fade_alpha(1.0, false, 0.0, 500), 1.0);
        assert_eq!(super::fade_alpha(1.0, false, 0.25, 500), 0.5);
        assert_eq!(super::fade_alpha(1.0, false, 0.5, 500), 0.0);
        assert_eq!(super::fade_alpha(0.0, true, 0.25, 500), 0.5);
        assert_eq!(super::fade_alpha(0.5, true, 0.125, 500), 0.75);
        assert_eq!(super::fade_alpha(1.0, false, 0.25, 1000), 0.75);
        assert_eq!(super::fade_alpha(1.0, false, 0.0, 0), 0.0);
        assert_eq!(super::fade_alpha(0.0, true, 0.0, 0), 1.0);
    }
}
