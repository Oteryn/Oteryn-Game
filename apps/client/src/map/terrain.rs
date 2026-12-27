//! Prepare opaque terrain cells once when packing the world atlas. Nearest sampling
//! preserves silhouettes at fractional zoom, but exaggerates isolated bright texels.
//! Filter in authored sRGB, never across cells or into transparent outfit artwork.
use oteryn_client_domain::world::CELL_PX;

const SIDE: usize = CELL_PX as usize;
const BYTES: usize = 4 * SIDE * SIDE;

pub(super) fn terrain_pixels(mut rgba: Vec<u8>) -> Vec<u8> {
    if rgba.len() != BYTES || rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
        return rgba;
    }
    let mut source = [0u8; BYTES];
    source.copy_from_slice(&rgba);
    for y in 0..SIDE {
        let up = y.saturating_sub(1) * SIDE;
        let down = (y + 1).min(SIDE - 1) * SIDE;
        for x in 0..SIDE {
            let at = (y * SIDE + x) * 4;
            let left = (y * SIDE + x.saturating_sub(1)) * 4;
            let right = (y * SIDE + (x + 1).min(SIDE - 1)) * 4;
            let rgb = [0usize, 1, 2].map(|c| {
                // Three quarters of the centre texel, one sixteenth per neighbour.
                (12 * u16::from(source[at + c])
                    + u16::from(source[left + c])
                    + u16::from(source[right + c])
                    + u16::from(source[(up + x) * 4 + c])
                    + u16::from(source[(down + x) * 4 + c])
                    + 8)
                    >> 4
            });
            // Reduce chroma by 3/16 while preserving neutral greys and luminance.
            let luma = (3 * rgb[0] + 6 * rgb[1] + rgb[2] + 5) / 10;
            for c in 0..3 {
                rgba[at + c] = ((13 * rgb[c] + 3 * luma + 8) >> 4) as u8;
            }
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_pixels_leave_cutouts_and_neutral_tiles_intact() {
        let neutral = [85, 85, 85, 255].repeat(SIDE * SIDE);
        assert_eq!(terrain_pixels(neutral.clone()), neutral);
        let mut sprite = [200, 30, 50, 255].repeat(SIDE * SIDE);
        sprite[3] = 0;
        assert_eq!(terrain_pixels(sprite.clone()), sprite);
    }

    #[test]
    fn terrain_pixels_limit_contrast_without_wrapping_across_rows() {
        let mut cell = [0, 0, 0, 255].repeat(SIDE * SIDE);
        let at = 4 * SIDE;
        cell[at] = 255;
        let filtered = terrain_pixels(cell);
        assert_eq!(filtered[at - 4], 0);
        assert!((140..190).contains(&filtered[at]));
        assert!(filtered[at + 2] > 0);
        assert!(filtered[at + 4] > 0);
        assert!(filtered.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }
}
