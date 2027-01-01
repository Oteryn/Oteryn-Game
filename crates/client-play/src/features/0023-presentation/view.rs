//! Transient combat overlays use server positions, including the own actor and hidden attackers.
//! Item effects retain their donor colours; fireworks expand into eight emissive sparks.
//! Magic effects and missiles resolve the verified catalog, with bounded offline placeholders.
#[path = "actor_hud.rs"]
mod actor_hud;
#[cfg(bevy_shell)]
#[path = "view/creature_bars.rs"]
mod creature_bars;
#[path = "icons.rs"]
mod icons;
#[path = "resources.rs"]
mod resources;
#[path = "visual.rs"]
mod visual;
#[cfg(feature = "live-ui")]
#[path = "view/combat_trace.rs"]
mod combat_trace;
#[path = "view/strike.rs"]
mod strike;
#[path = "view/numbers.rs"]
mod numbers;
#[path = "view/floors.rs"]
mod floors;
#[path = "view/repeats.rs"]
mod repeats;
#[cfg(bevy_shell)]
#[path = "view/spoken.rs"]
mod spoken;
#[cfg(bevy_shell)]
pub use actor_hud::health_rgb;
use super::state::{MAX_VISUAL_CUES, VISUAL_LIFETIME, VisualCue};
use crate::play::PlayView;
use crate::scene::{ActorSquares, HudIconCells, Square, palette_uv};
use oteryn_client_assets::tibia_graphics::{GameFont, Glyph};
use oteryn_renderer::{AtlasImage, BatchError, QuadInstance, SpriteBatch, TileCoord, TileView};
use oteryn_session::{PresentationColor, PresentationEventKind, PresentationValue};
use std::time::Instant;

include!("view/methods.rs");

// Original compact 3 × 5 decimal glyphs, most significant row first.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

fn number(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    font: Option<&GameFont>,
    [center, top, scale]: [f32; 3],
    value: PresentationValue,
) -> Result<(), BatchError> {
    let text = value.value.to_string();
    if let Some(font) = font {
        return game_text(batch, view, atlas, font, &text, [center, top, scale], rgb(value.color));
    }
    let left = center - (text.len() as f32 * 8.0 - 2.0) / 2.0 * scale;
    for (i, digit) in text.bytes().enumerate() {
        for (row, bits) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
            for column in 0..3 {
                if bits & (4 >> column) != 0 {
                    pixel(
                        batch,
                        view,
                        atlas,
                        [
                            left + (i * 8 + column * 2) as f32 * scale,
                            top + row as f32 * 2.0 * scale,
                        ],
                        [2.0 * scale; 2],
                        value.color,
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Tibia's game font as palette pixels centred on `center`: the fill in palette `levels`, the
/// outline black. A character the font lacks uses the builtin glyph.
fn game_text(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    font: &GameFont,
    text: &str,
    [center, top, scale]: [f32; 3],
    levels: [u8; 3],
) -> Result<(), BatchError> {
    let advance = |character| font.glyph(character).map_or(6.0, |glyph| f32::from(glyph.advance)) * scale;
    let mut pen = (center - text.chars().map(advance).sum::<f32>() / 2.0).round();
    for character in text.chars() {
        if let Some(glyph) = font.glyph(character) {
            for y in 0..usize::from(glyph.height) {
                for x in 0..usize::from(glyph.width) {
                    if let Some(pixel) = glyph.pixel(x, y) {
                        let [r, g, b, _] = Glyph::tint(pixel, levels);
                        let at = [
                            pen + (f32::from(glyph.x_offset) + x as f32) * scale,
                            top + (f32::from(glyph.y_offset) + y as f32) * scale,
                        ];
                        pixel_rgb(batch, view, atlas, at, [scale; 2], [r, g, b])?;
                    }
                }
            }
        } else {
            let builtin = oteryn_renderer::name_text::glyph_rgba(character);
            for y in 0..7usize {
                for x in 0..5usize {
                    if builtin[(((y * 32 + 16) / 8) * 32 + (x * 32 + 16) / 6) * 4 + 3] == 255 {
                        let at = [pen + x as f32 * scale, top + (2.0 + y as f32) * scale];
                        pixel_rgb(batch, view, atlas, at, [scale; 2], levels)?;
                    }
                }
            }
        }
        pen += advance(character);
    }
    Ok(())
}

fn actor_square(actor: &oteryn_session::WorldSpatialEntity, square: Square) -> ActorSquares {
    ActorSquares {
        entity: actor.entity,
        tile: TileCoord::new(actor.position.x, actor.position.y),
        squares: vec![square],
    }
}

/// Whether the square around an attacker is still drawn at `now`, after its hit at `hit`.
fn attack_square_visible(hit: Instant, now: Instant) -> bool {
    now.saturating_duration_since(hit)
        < oteryn_client_ui::analyser_hit_attribution::ATTACK_SQUARE_LIFETIME
}

fn rgb(color: PresentationColor) -> [u8; 3] {
    use PresentationColor::*;
    match color {
        Red => [5, 0, 0],
        LightGreen => [2, 5, 2],
        LightGrey => [4, 4, 4],
        Orange => [5, 3, 0],
        Purple => [4, 1, 5],
        SkyBlue => [0, 4, 5],
        Yellow => [5, 5, 0],
        DarkRed => [3, 0, 0],
        LightBlue => [2, 3, 5],
        Blue => [0, 0, 5],
        PastelRed => [5, 2, 2],
        MayaBlue => [2, 4, 5],
        White => [5, 5, 5],
    }
}

pub(in crate::play) fn pixel(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    position: [f32; 2],
    size: [f32; 2],
    color: PresentationColor,
) -> Result<(), BatchError> {
    pixel_rgb(batch, view, atlas, position, size, rgb(color))
}

fn pixel_rgb(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    position: [f32; 2],
    size: [f32; 2],
    levels: [u8; 3],
) -> Result<(), BatchError> {
    let (width, height) = view.viewport_px();
    if position[0] < 0.0
        || position[1] < 0.0
        || position[0] + size[0] > width as f32
        || position[1] + size[1] > height as f32
    {
        return Ok(());
    }
    if batch.len() == oteryn_renderer::MAX_BATCH_QUADS {
        return Ok(());
    }
    batch.push_quad(QuadInstance {
        position,
        size,
        uv: palette_uv(atlas, levels),
    })
}

fn draw_tutorial(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    overlay: &crate::play::tutorial_overlay::Overlay,
    now: Instant,
) -> Result<(), BatchError> {
    if !overlay.enabled {
        return Ok(());
    }
    for [x, y] in overlay.points(now) {
        pixel(
            batch,
            view,
            atlas,
            [x as f32, y as f32],
            [3.0, 3.0],
            PresentationColor::Yellow,
        )?;
    }
    if let Some([x, y]) = overlay.marker {
        for (dx, dy) in [(-8, 0), (8, 0), (0, -8), (0, 8)] {
            pixel(
                batch,
                view,
                atlas,
                [(x + dx) as f32, (y + dy) as f32],
                [4.0, 4.0],
                PresentationColor::LightGreen,
            )?;
        }
    }
    for (index, character) in overlay.hint().chars().enumerate() {
        let glyph = oteryn_renderer::name_text::glyph_rgba(character);
        for y in 0..7usize {
            for x in 0..5usize {
                if glyph[(((y * 32 + 16) / 8) * 32 + (x * 32 + 16) / 6) * 4 + 3] == 255 {
                    pixel(
                        batch,
                        view,
                        atlas,
                        [8.0 + index as f32 * 6.0 + x as f32, 8.0 + y as f32],
                        [1.0, 1.0],
                        PresentationColor::White,
                    )?;
                }
            }
        }
    }
    Ok(())
}

// Observer-relative values follow party_skull::PartyIcon's wire contract.
pub fn party_icon_rgb(value: u8, skull: bool) -> [u8; 3] {
    if skull {
        match value {
            1 => [5, 5, 0],
            2 => [2, 5, 2],
            3 => [5, 5, 5],
            4 => [5, 0, 0],
            5 => [0, 0, 0],
            6 => [5, 3, 0],
            _ => [4, 4, 4],
        }
    } else {
        match value {
            1 | 3 | 5 | 7 | 9 => [0, 0, 5],
            2 | 4 | 6 | 8 | 10 => [5, 5, 0],
            _ => [4, 4, 4],
        }
    }
}

fn pixel_opacity(
    batch: &mut SpriteBatch,
    view: &TileView,
    atlas: &AtlasImage,
    position: [f32; 2],
    size: [f32; 2],
    color: PresentationColor,
    alpha: u8,
) -> Result<(), BatchError> {
    if alpha == 0 {
        return Ok(());
    }
    let start = batch.len();
    pixel(batch, view, atlas, position, size, color)?;
    if batch.len() > start {
        batch.lighting.opacity.push((start..batch.len(), alpha));
    }
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
mod icon_palette_tests {
    use super::*;
    #[test]
    fn o021_skull_palette_preserves_server_meanings() {
        assert_eq!(party_icon_rgb(1, true), [5, 5, 0]);
        assert_eq!(party_icon_rgb(2, true), [2, 5, 2]);
        assert_eq!(party_icon_rgb(3, true), [5, 5, 5]);
        assert_eq!(party_icon_rgb(4, true), [5, 0, 0]);
        assert_eq!(party_icon_rgb(5, true), [0, 0, 0]);
        assert_eq!(party_icon_rgb(6, true), [5, 3, 0]);
        assert_eq!(party_icon_rgb(11, false), [4, 4, 4]);
    }
}
