//! Projection of confirmed personal marks onto the current-floor native minimap.
pub use oteryn_client_runtime::personal_map_marks::{PersonalMapMark, PersonalMapMarks};
use oteryn_renderer::TileCoord;

const CAPTION_CHARS: usize = 128;
const CAPTION_COLUMNS: usize = 20;
pub const CAPTION_MAX_LINES: usize = CAPTION_CHARS.div_ceil(CAPTION_COLUMNS) + 1;

/// The pixels of the visible true locations; an off-window mark is never clamped onto a false
/// tile.
pub fn project(
    marks: &PersonalMapMarks,
    own: TileCoord,
    anchor: TileCoord,
    floor: i16,
    zoom: i32,
) -> Vec<TileCoord> {
    marks
        .0
        .iter()
        .filter(|mark| i16::from(mark.floor) == floor)
        .filter_map(|mark| {
            use crate::minimap::{COLUMNS, HEIGHT, ROWS, TILE_PX, WIDTH, tile_px, tile_to_pixel};
            let x = i32::from(mark.x)
                .checked_sub(anchor.x)?
                .checked_sub(own.x)?;
            let y = i32::from(mark.y)
                .checked_sub(anchor.y)?
                .checked_sub(own.y)?;
            let icon = TILE_PX as i32;
            let middle = (tile_px(zoom) - icon) / 2;
            let x = tile_to_pixel(x, COLUMNS, zoom).saturating_add(middle);
            let y = tile_to_pixel(y, ROWS, zoom).saturating_add(middle);
            ((0..=WIDTH - icon).contains(&x) && (0..=HEIGHT - icon).contains(&y))
                .then_some(TileCoord::new(x, y))
        })
        .collect()
}
/// One nearby label and its real coordinates remain useful while the mark is outside the window.
pub fn caption(
    marks: &PersonalMapMarks,
    own: TileCoord,
    anchor: TileCoord,
    floor: i16,
) -> Vec<String> {
    let x = i64::from(own.x) + i64::from(anchor.x);
    let y = i64::from(own.y) + i64::from(anchor.y);
    let Some(mark) = marks
        .0
        .iter()
        .filter(|mark| i16::from(mark.floor) == floor)
        .min_by_key(|mark| {
            let dx = i64::from(mark.x) - x;
            let dy = i64::from(mark.y) - y;
            i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy)
        })
    else {
        return Vec::new();
    };
    let chars: Vec<_> = mark.text.chars().take(CAPTION_CHARS).collect();
    let mut lines: Vec<String> = chars
        .chunks(CAPTION_COLUMNS)
        .map(|line| line.iter().collect())
        .collect();
    lines.push(format!(
        "{}, {} / {}",
        mark.x,
        mark.y,
        mark.floor.unsigned_abs()
    ));
    lines
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn personal_marks_use_true_world_coordinates_floor_and_anchor() {
        let mark = PersonalMapMark {
            key: "sterling".into(),
            x: 31948,
            y: 31924,
            floor: 7,
            text: "Treasure".into(),
        };
        let marks = PersonalMapMarks(vec![mark]);
        let own = TileCoord::new(20, 30);
        let anchor = TileCoord::new(31928, 31894);
        assert_eq!(
            project(&marks, own, anchor, 7, 1),
            vec![TileCoord::new(60, 48)]
        );
        assert!(project(&marks, own, anchor, 8, 1).is_empty());
        assert_eq!(
            project(&marks, TileCoord::new(10, 10), anchor, 7, 2),
            vec![TileCoord::new(80, 88)]
        );
        // In the middle of a tile of 32 pixels.
        assert_eq!(
            project(&marks, own, anchor, 7, -8),
            vec![TileCoord::new(60, 48)]
        );
        assert_eq!(
            project(&marks, TileCoord::new(19, 30), anchor, 7, -8),
            vec![TileCoord::new(92, 48)]
        );
        assert!(project(&marks, TileCoord::new(0, 0), anchor, 7, 1).is_empty());
        assert!(project(&marks, TileCoord::new(i32::MIN, 0), anchor, 7, 1).is_empty());
        assert_eq!(
            caption(&marks, own, anchor, 7),
            vec!["Treasure", "31948, 31924 / 7"]
        );
        assert!(caption(&marks, own, anchor, 8).is_empty());
    }
}
