//! Fixed native overlay geometry, shared by drawing and pointer projection.
use oteryn_renderer::{BatchError, TileCoord, TileView};

pub const COLUMNS: u32 = 31;
pub const ROWS: u32 = 25;
pub const TILE_PX: u32 = 4;

/// The size of the drawn map in pixels.
pub const WIDTH: i32 = (COLUMNS * TILE_PX) as i32;
pub const HEIGHT: i32 = (ROWS * TILE_PX) as i32;

/// A positive zoom is the number of tiles over [`TILE_PX`] pixels, a negative one how many times
/// a tile is larger than that. The limits are OTClient's 32 pixels per tile and 32 tiles per
/// pixel (`uiminimap.h` `m_minZoom` and `m_maxZoom`).
pub const MIN_ZOOM: i32 = -8;
pub const MAX_ZOOM: i32 = 128;
pub const LOWEST_FLOOR: i16 = 15;
pub const HIGHEST_FLOOR: i16 = 0;

/// Zoom in doubles the size of a tile.
pub fn zoom_in(zoom: i32) -> i32 {
    match zoom {
        2.. => zoom / 2,
        0 | 1 => -2,
        _ => zoom.saturating_mul(2).max(MIN_ZOOM),
    }
}
/// Zoom out halves the size of a tile.
pub fn zoom_out(zoom: i32) -> i32 {
    match zoom {
        ..=-4 => zoom / 2,
        -3..=0 => 1,
        _ => zoom.saturating_mul(2).min(MAX_ZOOM),
    }
}
/// The side of one tile in pixels, never below the [`TILE_PX`] of an icon.
pub fn tile_px(zoom: i32) -> i32 {
    TILE_PX as i32 * (-zoom).max(1)
}
/// The first pixel of the tile `offset` tiles from the middle one, on an axis of `cells` cells.
pub fn tile_to_pixel(offset: i32, cells: u32, zoom: i32) -> i32 {
    let middle = (cells / 2 * TILE_PX) as i32;
    if zoom < 0 {
        middle - (tile_px(zoom) - TILE_PX as i32) / 2 + offset.saturating_mul(tile_px(zoom))
    } else {
        middle.saturating_add(
            offset
                .saturating_mul(TILE_PX as i32)
                .div_euclid(zoom.max(1)),
        )
    }
}
/// The tile under a pixel, counted from the middle one.
pub fn pixel_to_tile(pixel: i32, cells: u32, zoom: i32) -> i32 {
    let from = pixel - tile_to_pixel(0, cells, zoom);
    from.saturating_mul(zoom.max(1)).div_euclid(tile_px(zoom))
}
/// One floor up, bounded by Global z zero.
pub fn floor_up(floor: i16) -> i16 {
    floor.saturating_sub(1).max(HIGHEST_FLOOR)
}
/// One floor deeper, never below the lowest map floor.
pub fn floor_down(floor: i16) -> i16 {
    floor.saturating_add(1).min(LOWEST_FLOOR)
}

pub fn view() -> Result<TileView, BatchError> {
    TileView::new(TileCoord::new(0, 0), TILE_PX, COLUMNS, ROWS)
}

/// Convert a panel cell to an absolute position without wrapping at world edges.
pub fn position(own: TileCoord, cell: TileCoord) -> Option<TileCoord> {
    if !(0..COLUMNS as i32).contains(&cell.x) || !(0..ROWS as i32).contains(&cell.y) {
        return None;
    }
    Some(TileCoord::new(
        own.x.checked_add(cell.x - (COLUMNS / 2) as i32)?,
        own.y.checked_add(cell.y - (ROWS / 2) as i32)?,
    ))
}

pub fn click(own: TileCoord, x: f64, y: f64) -> Option<TileCoord> {
    if !x.is_finite()
        || !y.is_finite()
        || x < 0.0
        || y < 0.0
        || x >= f64::from(COLUMNS * TILE_PX)
        || y >= f64::from(ROWS * TILE_PX)
    {
        return None;
    }
    let cell = TileCoord::new(
        (x / f64::from(TILE_PX)) as i32,
        (y / f64::from(TILE_PX)) as i32,
    );
    position(own, cell)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn t076_zoom_and_floor_controls_clamp_at_their_limits() {
        assert_eq!(zoom_out(1), 2);
        assert_eq!(zoom_out(4), 8);
        assert_eq!(zoom_out(128), 128);
        assert_eq!(zoom_in(8), 4);
        assert_eq!(zoom_in(2), 1);
        assert_eq!(zoom_in(1), -2);
        assert_eq!(zoom_in(-8), -8);
        assert_eq!(zoom_out(-8), -4);
        assert_eq!(zoom_out(-2), 1);
        assert_eq!(floor_up(7), 6);
        assert_eq!(floor_up(0), 0);
        assert_eq!(floor_down(7), 8);
        assert_eq!(floor_down(15), 15);
        let mut zoom = 1;
        for _ in 0..8 {
            zoom = zoom_out(zoom);
        }
        assert_eq!(zoom, MAX_ZOOM);
        let mut floor = 0;
        for _ in 0..20 {
            floor = floor_down(floor);
        }
        assert_eq!(floor, LOWEST_FLOOR);
    }
    #[test]
    fn every_zoom_keeps_the_middle_tile_and_finds_the_tile_of_a_pixel_again() {
        let mut zoom = MIN_ZOOM;
        let mut steps = 1;
        loop {
            assert_eq!(pixel_to_tile(62, COLUMNS, zoom).div_euclid(zoom.max(1)), 0);
            for pixel in 0..WIDTH {
                let tile = pixel_to_tile(pixel, COLUMNS, zoom);
                let first = tile_to_pixel(tile, COLUMNS, zoom);
                assert!(
                    (first..first + tile_px(zoom)).contains(&pixel),
                    "{zoom}: {pixel} is not in tile {tile} from {first}"
                );
            }
            if zoom == MAX_ZOOM {
                break;
            }
            zoom = zoom_out(zoom);
            steps += 1;
        }
        // OTClient's zoom goes from 5 to -5.
        assert_eq!(steps, 11);
        // 32 pixels per tile and 32 tiles per pixel.
        assert_eq!(tile_px(MIN_ZOOM), 32);
        assert_eq!(pixel_to_tile(61, COLUMNS, MAX_ZOOM), 32);
    }
    #[test]
    fn center_edges_and_invalid_coordinates() {
        let own = TileCoord::new(100, 200);
        assert_eq!(click(own, 62.0, 50.0), Some(own));
        assert_eq!(click(own, 0.0, 0.0), Some(TileCoord::new(85, 188)));
        for (x, y) in [
            (124.0, 0.0),
            (0.0, 100.0),
            (-0.01, 0.0),
            (f64::NAN, 0.0),
            (f64::INFINITY, 0.0),
        ] {
            assert_eq!(click(own, x, y), None);
        }
        assert_eq!(click(TileCoord::new(i32::MAX, 0), 66.0, 50.0), None);
        assert_eq!(click(TileCoord::new(i32::MIN, 0), 58.0, 50.0), None);
    }
}
