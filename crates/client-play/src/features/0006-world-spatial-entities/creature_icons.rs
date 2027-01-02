//! The small pictures right of the bar of a creature (`Creature::onIconsChange`).
use super::appearance_cache::NameLabel;
use super::{Scene, palette_uv};
use oteryn_renderer::{AtlasImage, BatchError, MAX_BATCH_QUADS, QuadInstance, SpriteBatch};

/// The side of an icon, and the way from one to the next below it.
const ICON_PX: usize = 11;
const ICON_STEP: f32 = 14.;

/// A free picture, or a sign of seven by seven on a plaque.
enum Picture {
    Free([&'static [u8; ICON_PX]; ICON_PX]),
    Plaque([&'static [u8; 7]; 7]),
}

/// One icon of a creature.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CreatureIcon {
    pub(super) category: u8,
    pub(super) id: u8,
    /// The number beside it, if it is not zero.
    pub(super) count: Option<NameLabel>,
}

/// The icons over one actor.
#[derive(Clone, Debug)]
pub(super) struct CreatureIcons {
    pub(super) entity: oteryn_session::EntityRef,
    pub(super) tile: oteryn_renderer::TileCoord,
    pub(super) icons: Vec<CreatureIcon>,
}

fn picture(category: u8, id: u8) -> Picture {
    use Picture::{Free, Plaque};
    match (category, id) {
        // Influenced.
        (1, 4) => Free([
            b"...........",
            b"...........",
            b".....k.....",
            b"....kck....",
            b"...kcctk...",
            b"..kcccttk..",
            b".kccctttuk.",
            b"kcccttttuuk",
            b"kkkkkkkkkkk",
            b"...........",
            b"...........",
        ]),
        // Fiendish.
        (1, 5) => Free([
            b".......kkkk",
            b".......krrk",
            b"....k..krrk",
            b"...kck.krrk",
            b"..kcctkkrrk",
            b".kccttukrrk",
            b"kcccttukkkk",
            b"kccttuukrrk",
            b"kkkkkkkkrrk",
            b".......kkkk",
            b"...........",
        ]),
        // Reduced health.
        (1, 6) => Free([
            b".kkkkk.....",
            b"kllggk.....",
            b"klkkgk.....",
            b"klk.k......",
            b"klgk.......",
            b"kllgk..kk..",
            b"klllgkkggk.",
            b".kllllllgk.",
            b"..kllllggk.",
            b"...kkkkkk..",
            b"...........",
        ]),
        (1, 7) => Free([
            b".kkkkk.kkkk",
            b"kllggk.krrk",
            b"klkkgk.krrk",
            b"klk.k..krrk",
            b"klgk...krrk",
            b"kllgk..krrk",
            b"klllgkkkkkk",
            b".kllllgkrrk",
            b"..klllgkrrk",
            b"...kkkkkkkk",
            b"...........",
        ]),
        // Crosses.
        (0, 1 | 2) => Plaque([
            b"r.....r", b".r...r.", b"..r.r..", b"...r...", b"..r.r..", b".r...r.", b"r.....r",
        ]),
        (0, 9) => Plaque([
            b"kpppppk", b"kpppppk", b"kpppppk", b"kpppppk", b".kpppk.", b"..kpk..", b"...k...",
        ]),
        (0, 10) => Plaque([
            b"krrrrrk", b"krrrrrk", b"krrrrrk", b"krrrrrk", b".krrrk.", b"..krk..", b"...k...",
        ]),
        // Up.
        (0, 17) => Plaque([
            b"...o...", b"..ooo..", b".ooooo.", b"...o...", b"...o...", b"...o...", b"...o...",
        ]),
        // Hazard.
        (0, 22) => Plaque([
            b"r..r..r", b".rrrrr.", b".rrdrr.", b"rrdrdrr", b".rrdrr.", b".rrrrr.", b"r..r..r",
        ]),
        _ => Plaque([
            b"..www..", b".w...w.", b".....w.", b"...ww..", b"...w...", b".......", b"...w...",
        ]),
    }
}

/// The head of the creature that somebody has summoned, in the colour `o`.
const SUMMON: [&[u8; ICON_PX]; ICON_PX] = [
    b"kk.......kk",
    b"kok.....kok",
    b"kookkkkkook",
    b".kooooooook",
    b".kokookokok",
    b".kookokookk",
    b".kooooooook",
    b"..kooooook.",
    b"...kokokk..",
    b"...kkkkk...",
    b"...........",
];

fn levels(texel: u8) -> Option<[u8; 3]> {
    Some(match texel {
        b'k' => [0; 3],
        b'w' => [5; 3],
        b'b' => [3, 3, 2],
        b'c' => [2, 5, 5],
        b't' => [1, 4, 5],
        b'u' => [0, 3, 4],
        b'r' => [5, 0, 0],
        b'd' => [2, 0, 0],
        b'l' => [2, 5, 0],
        b'g' => [1, 3, 0],
        b'p' => [4, 0, 5],
        b'o' => [5, 3, 1],
        _ => return None,
    })
}

impl Picture {
    fn texel(&self, x: usize, y: usize) -> Option<[u8; 3]> {
        match self {
            Self::Free(rows) => levels(rows[y][x]),
            Self::Plaque(rows) => {
                if x == 0 || y == 0 || x == ICON_PX - 1 || y == ICON_PX - 1 {
                    return levels(b'k');
                }
                let sign = (2..9)
                    .contains(&x)
                    .then(|| rows.get(y.wrapping_sub(2)))
                    .flatten()
                    .and_then(|row| levels(row[x - 2]));
                sign.or_else(|| levels(b'b'))
            }
        }
    }
}

/// Draws a picture of `width` by `height` texels. Every run of one colour is one quad.
pub fn paint(
    batch: &mut SpriteBatch,
    atlas: &AtlasImage,
    [width, height]: [usize; 2],
    texel: impl Fn(usize, usize) -> Option<[u8; 3]>,
    at: [f32; 2],
    scale: f32,
) -> Result<(), BatchError> {
    for y in 0..height {
        let mut x = 0;
        while x < width {
            let start = x;
            let colour = texel(x, y);
            while x < width && texel(x, y) == colour {
                x += 1;
            }
            if let Some(colour) = colour
                && batch.len() < MAX_BATCH_QUADS
            {
                batch.push_quad(QuadInstance {
                    position: [at[0] + start as f32 * scale, at[1] + y as f32 * scale],
                    size: [(x - start) as f32 * scale, scale],
                    uv: palette_uv(atlas, colour),
                })?;
            }
        }
    }
    Ok(())
}

/// The picture of one icon as RGBA pixels, eleven on each side, for the battle list.
#[cfg(bevy_shell)]
pub fn icon_pixels(category: u8, id: u8) -> Vec<u8> {
    let picture = picture(category, id);
    (0..ICON_PX)
        .flat_map(|y| (0..ICON_PX).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            picture
                .texel(x, y)
                .map_or([0; 4], |[r, g, b]| [r * 51, g * 51, b * 51, 255])
        })
        .collect()
}

/// The mark of a summon in palette levels.
pub fn summon(
    batch: &mut SpriteBatch,
    atlas: &AtlasImage,
    at: [f32; 2],
    colour: [u8; 3],
    scale: f32,
) -> Result<(), BatchError> {
    let texel = |x: usize, y: usize| match SUMMON[y][x] {
        b'o' => Some(colour),
        other => levels(other),
    };
    paint(batch, atlas, [ICON_PX; 2], texel, at, scale)
}

impl Scene {
    /// Draws the icons and notes those of the player, which stay while the camera scrolls.
    pub(super) fn draw_creature_icons(
        &self,
        sprites: &mut SpriteBatch,
        player: &mut Vec<std::ops::Range<usize>>,
    ) -> Result<(), BatchError> {
        let atlas = self.atlas();
        let scale = f32::from(self.label_scale) / 100.;
        for held in &self.creature_icons {
            let start = sprites.len();
            let [x, y] = self
                .information(Some(held.entity), held.tile, scale, 0.)
                .bar;
            let own = self.own_identity == Some(held.entity.identity);
            let rows = if own { self.own_bar_rows } else { 0 };
            for (index, icon) in held.icons.iter().enumerate() {
                let below = 5. + 3. * f32::from(rows) + ICON_STEP * index as f32;
                let at = [x + 27. * scale, y + below * scale];
                let picture = picture(icon.category, icon.id);
                paint(
                    sprites,
                    atlas,
                    [ICON_PX; 2],
                    |x, y| picture.texel(x, y),
                    at,
                    scale,
                )?;
                if let Some(count) = &icon.count {
                    count.draw(
                        sprites,
                        atlas,
                        [at[0] + (ICON_PX as f32 + 1.) * scale, at[1]],
                        scale,
                    )?;
                }
            }
            if own {
                player.push(start..sprites.len());
            }
        }
        Ok(())
    }
}
