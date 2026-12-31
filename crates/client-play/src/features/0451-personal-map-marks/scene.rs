//! Personal NPC map marks use the native minimap batch, independently of actors and targets.
#[path = "caption_font.rs"]
mod caption_font;

use super::Scene;
use oteryn_client_assets::tibia_graphics::Glyph;
use oteryn_client_ui::minimap::{COLUMNS, ROWS, TILE_PX};
use oteryn_renderer::{BatchError, QuadInstance};
impl Scene {
    pub const MINIMAP_CAPTION_TOP: u32 = ROWS * TILE_PX + 2;
    const MINIMAP_CAPTION_LINE: u32 = 10;
    const MINIMAP_CAPTION_PADDING: u32 = 4;

    #[cfg(bevy_shell)]
    pub const MINIMAP_CAPTION_MAX_HEIGHT: u32 = Self::MINIMAP_CAPTION_LINE
        * oteryn_client_ui::personal_map_marks::CAPTION_MAX_LINES as u32
        + Self::MINIMAP_CAPTION_PADDING;

    #[cfg(bevy_shell)]
    pub fn minimap_caption_height(&self) -> f32 {
        // The caption starts with its background quad, before all caption glyphs.
        self.sprites
            .instances()
            .get(self.minimap_quad_range())
            .unwrap_or_default()
            .iter()
            .find(|quad| quad.position[1] == Self::MINIMAP_CAPTION_TOP as f32)
            .map_or(0., |background| background.size[1])
    }

    pub(super) fn draw_personal_map_marks(
        &mut self,
        map: &crate::play::feature_local_minimap::state::Minimap,
    ) -> Result<(), BatchError> {
        let Some(anchor) = self.anchor else {
            return Ok(());
        };
        let center = oteryn_renderer::TileCoord::new(map.x, map.y);
        // The drawn atlas grows with names, outfits and icons, so it alone gives valid UVs.
        // Fields are borrowed one by one because `sprites` is written below.
        let atlas = self
            .lit_atlas
            .as_ref()
            .or(self.presentation_atlas.as_deref())
            .unwrap_or_else(|| self.world.atlas());
        let black = atlas.uv_rect(oteryn_renderer::world::BLACK_CELL)?;
        // Sample a single emissive red palette pixel. Do not change builtin atlas layout.
        let cell = u32::from(oteryn_renderer::world::PALETTE_CELL);
        let index = 5 * 36; // red=255, green=blue=0 in the existing six-step palette.
        let columns = atlas.width() / atlas.cell_px();
        let x = (cell % columns) * atlas.cell_px() + index % atlas.cell_px();
        let y = (cell / columns) * atlas.cell_px() + index / atlas.cell_px();
        let u = (x as f32 + 0.5) / atlas.width() as f32;
        let v = (y as f32 + 0.5) / atlas.height() as f32;
        for cell in oteryn_client_ui::personal_map_marks::project(
            &map.quest_marks,
            center,
            anchor,
            map.floor,
            map.zoom,
        ) {
            let (x, y) = (cell.x as f32, cell.y as f32);
            for (dx, dy) in [(0., 0.), (2., 0.), (1., 1.), (0., 2.), (2., 2.)] {
                self.sprites.push_quad(QuadInstance {
                    position: [x + dx, y + dy],
                    size: [1., 1.],
                    uv: [u, v, u, v],
                })?;
            }
        }
        let lines = if let Some(status) = map.quest_marks_status {
            vec![status.to_owned()]
        } else {
            oteryn_client_ui::personal_map_marks::caption(
                &map.quest_marks,
                center,
                anchor,
                map.floor,
            )
        };
        if !lines.is_empty() {
            self.sprites.push_quad(QuadInstance {
                position: [0., Self::MINIMAP_CAPTION_TOP as f32],
                size: [
                    (COLUMNS * TILE_PX) as f32,
                    (lines.len() as u32 * Self::MINIMAP_CAPTION_LINE
                        + Self::MINIMAP_CAPTION_PADDING) as f32,
                ],
                uv: black,
            })?;
        }
        let (graphics, _) = self.hud_graphics();
        for (row, line) in lines.iter().enumerate() {
            for (column, character) in line.chars().enumerate() {
                let glyph = graphics
                    .as_ref()
                    .and_then(|graphics| graphics.font().glyph(character));
                for (dy, pixels) in caption_glyph(character, glyph).into_iter().enumerate() {
                    for dx in (0..6).filter(|dx| pixels & (1 << dx) != 0) {
                        self.sprites.push_quad(QuadInstance {
                            position: [
                                (column * 6 + dx) as f32,
                                (Self::MINIMAP_CAPTION_TOP
                                    + 2
                                    + row as u32 * Self::MINIMAP_CAPTION_LINE
                                    + dy as u32) as f32,
                            ],
                            size: [1., 1.],
                            uv: [u, v, u, v],
                        })?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn caption_glyph(character: char, glyph: Option<&Glyph>) -> [u8; 8] {
    if let Some(glyph) = glyph {
        let mut rows = [0; 8];
        for y in 0..usize::from(glyph.height) {
            for x in 0..usize::from(glyph.width) {
                if glyph.pixel(x, y).is_some_and(|pixel| pixel[0] != 0) {
                    rows[y * 8 / usize::from(glyph.height)] |=
                        1 << (x * 5 / usize::from(glyph.width));
                }
            }
        }
        return rows;
    }
    match character {
        ',' => [0, 0, 0, 0, 0, 0b001100, 0b000100, 0b000010],
        '/' => [
            0b010000, 0b010000, 0b001000, 0b000100, 0b000010, 0b000001, 0b000001, 0,
        ],
        ch if !ch.is_ascii() => caption_font::glyph(ch),
        _ => {
            let rgba = oteryn_renderer::name_text::glyph_rgba(character);
            std::array::from_fn(|dy| {
                (0..6).fold(0, |row, dx| {
                    let sx = (dx * 32 + 16) / 6;
                    let sy = (dy * 32 + 16) / 8;
                    row | (u8::from(rgba[(sy * 32 + sx) * 4] != 0) << dx)
                })
            })
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn caption_preserves_comma_slash_and_unicode_font_glyph() {
    // An outlined font's non-ASCII glyph still uses its fill pixels in the caption.
    let glyph = Glyph {
        width: 5,
        height: 8,
        x_offset: 0,
        y_offset: 0,
        advance: 6,
        rgba: [
            0b01000u8, 0b00100, 0, 0b01110, 0b10001, 0b11111, 0b00001, 0b11110,
        ]
        .into_iter()
        .flat_map(|row| {
            (0..5).flat_map(move |x| {
                if row & (1 << x) != 0 {
                    [255; 4]
                } else {
                    [0; 4]
                }
            })
        })
        .collect(),
    };
    let pixels: Vec<_> = ",/é"
        .chars()
        .map(|ch| caption_glyph(ch, (ch == 'é').then_some(&glyph)))
        .collect();
    assert_eq!(pixels[0][5..], [12, 4, 2]);
    assert_eq!(pixels[1], [16, 16, 8, 4, 2, 1, 1, 0]);
    assert_eq!(pixels[2], [8, 4, 0, 14, 17, 31, 1, 30]);
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn personal_map_caption_renders_unicode_without_graphics_bundle()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{input::StepDir, map::World, play::feature_local_minimap::state::Minimap};
    use oteryn_client_ui::personal_map_marks::{PersonalMapMark, PersonalMapMarks};
    use oteryn_renderer::TileCoord;

    let own = TileCoord::new(100, 100);
    let mut scene = Scene::centered_on(
        std::sync::Arc::new(World::builtin()?),
        Some(TileCoord::new(0, 0)),
        own,
        StepDir::South,
        &[],
    )?;
    assert!(scene.hud_graphics().0.is_none());

    let mut map = Minimap::default();
    (map.x, map.y, map.floor) = (own.x, own.y, 7);
    map.quest_marks = PersonalMapMarks(vec![PersonalMapMark {
        key: "caption".into(),
        x: 100,
        y: 100,
        floor: 7,
        text: "é?".into(),
    }]);
    let start = scene.sprites.instances().len();
    scene.draw_personal_map_marks(&map)?;
    let mut columns = [[0; 8]; 2];
    let top = (Scene::MINIMAP_CAPTION_TOP + 2) as f32;
    for quad in &scene.sprites.instances()[start..] {
        let [x, y] = quad.position;
        if (top..top + 8.).contains(&y) && (0. ..12.).contains(&x) {
            let x = x as usize;
            columns[x / 6][(y - top) as usize] |= 1 << (x % 6);
        }
    }
    assert_ne!(columns[0], columns[1]);
    assert_eq!(columns[0], [0, 14, 0, 31, 31, 1, 31, 0]);
    assert_ne!(caption_glyph('ł', None), caption_glyph('�', None));
    Ok(())
}
