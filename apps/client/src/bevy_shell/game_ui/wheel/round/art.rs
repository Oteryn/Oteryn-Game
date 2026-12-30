//! The round picture put together from the player's own pictures: the ground of the wheel and of
//! its corners under the colours, the rings and the ornaments of the corners over them.
use super::*;
use crate::bevy_shell::local_art::LocalArt;
use crate::bevy_shell::{game_ui::wheel::art, local_art::Art};

const GROUND: Art = Art::new("images/skillwheel/backdrop_skillwheel.png", SIZE, SIZE);
/// The rings with the emblem of each vocation, and the word that names it.
const FRONTS: [(&str, &str); 5] = [
    (
        "knight",
        "images/skillwheel/backdrop_skillwheel_front_knight.png",
    ),
    (
        "paladin",
        "images/skillwheel/backdrop_skillwheel_front_paladin.png",
    ),
    (
        "sorcerer",
        "images/skillwheel/backdrop_skillwheel_front_sorc.png",
    ),
    (
        "druid",
        "images/skillwheel/backdrop_skillwheel_front_druid.png",
    ),
    (
        "monk",
        "images/skillwheel/backdrop_skillwheel_front_monk.png",
    ),
];
/// The ground of a corner, the beads on it, and the ornament for the stages 0 to 3.
macro_rules! corner {
    ($at:literal) => {
        [
            concat!(
                "images/skillwheel/backdrop_skillwheel_largebonus_",
                $at,
                ".png"
            ),
            concat!(
                "images/skillwheel/backdrop_skillwheel_largebonus_light_",
                $at,
                ".png"
            ),
            concat!(
                "images/skillwheel/backdrop_skillwheel_largebonus_front0_",
                $at,
                ".png"
            ),
            concat!(
                "images/skillwheel/backdrop_skillwheel_largebonus_front1_",
                $at,
                ".png"
            ),
            concat!(
                "images/skillwheel/backdrop_skillwheel_largebonus_front2_",
                $at,
                ".png"
            ),
            concat!(
                "images/skillwheel/backdrop_skillwheel_largebonus_front3_",
                $at,
                ".png"
            ),
        ]
    };
}
/// In the order of the server's domains, each with its place at the right and at the bottom.
const CORNERS: [([&str; 6], [bool; 2]); 4] = [
    (corner!("TL"), [false, false]),
    (corner!("TR"), [true, false]),
    (corner!("BR"), [true, true]),
    (corner!("BL"), [false, true]),
];
const CORNER_SIZES: [[u32; 2]; 6] = [
    [85, 85],
    [118, 85],
    [178, 178],
    [178, 178],
    [178, 178],
    [178, 178],
];
const MARKER: Art = Art::new("images/skillwheel/marker_largeperk.png", 48, 48);
/// The middle of a corner's perk from both edges, and the radius of its disc.
const PERK: f32 = 41.;
const DISC: f32 = 25.;
/// The coloured beads beside the perk: their distance from the middle of the wheel.
const BEADS: std::ops::Range<f32> = 270.0..285.;

/// The pixels of a picture and its size.
struct Pixels {
    data: Vec<u8>,
    size: [u32; 2],
}
fn pixels(local: &LocalArt, file: &'static str, size: [u32; 2]) -> Option<Pixels> {
    let data = local.read(Art::new(file, size[0], size[1]))?.data?;
    Some(Pixels { data, size })
}

/// The pictures of the wheel. Without the ground, an emblem or the perks' icons the built-in
/// wheel stays; without one of the corners' pictures the built-in corners stay.
pub(in crate::bevy_shell::game_ui::wheel) struct Faces {
    ground: Pixels,
    fronts: Vec<(&'static str, Pixels)>,
    corners: Vec<Vec<Pixels>>,
    marker: Option<Pixels>,
}

/// A revelation perk in its corner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::bevy_shell::game_ui::wheel) struct Corner {
    pub stage: usize,
    /// The points on the way to the next stage, as a part of 255.
    pub share: u8,
    pub selected: bool,
}

impl Faces {
    pub fn load(local: &LocalArt) -> Option<Self> {
        local.read(art::MEDIUM)?;
        let ground = pixels(local, GROUND.file, [SIZE; 2])?;
        let fronts: Vec<_> = FRONTS
            .iter()
            .filter_map(|&(name, file)| Some((name, pixels(local, file, [SIZE; 2])?)))
            .collect();
        let corners = CORNERS
            .iter()
            .map(|(files, _)| {
                files
                    .iter()
                    .zip(CORNER_SIZES)
                    .map(|(&file, size)| pixels(local, file, size))
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>()
            .filter(|_| local.read(art::LARGE).is_some())
            .unwrap_or_default();
        let marker = pixels(local, MARKER.file, [48; 2]);
        (!fronts.is_empty()).then_some(Self {
            ground,
            fronts,
            corners,
            marker,
        })
    }
    fn front(&self, vocation: &str) -> Option<&Pixels> {
        let vocation = vocation.to_lowercase();
        self.fronts
            .iter()
            .find(|(name, _)| vocation.contains(name))
            .map(|(_, front)| front)
    }
    /// Whether the wheel of this vocation is drawn from the player's pictures.
    pub fn fits(&self, vocation: &str) -> bool {
        self.front(vocation).is_some()
    }
    /// Whether its corners are too.
    pub fn has_corners(&self, vocation: &str) -> bool {
        !self.corners.is_empty() && self.fits(vocation)
    }

    pub fn draw(&self, vocation: &str, look: &Look, corners: &[Corner]) -> Option<Image> {
        let front = self.front(vocation)?;
        let mut out = vec![0; (SIZE * SIZE * 4) as usize];
        over(&mut out, &self.ground, [0; 2], 1.);
        for (to, place) in out.as_chunks_mut::<4>().0.iter_mut().zip(MAP.iter()) {
            if let Some((index, share, _)) = *place {
                let index = usize::from(index);
                let color = COLORS[usize::from(SLOT_DOMAINS[index])];
                add(to, color, look.tint(index, share));
                if look.hover == Some(index) {
                    add(to, [255; 3], 0.15);
                }
            }
        }
        over(&mut out, front, [0; 2], 1.);
        if look.selected.is_some() {
            for (to, place) in out.as_chunks_mut::<4>().0.iter_mut().zip(MAP.iter()) {
                if let Some((index, share, line)) = *place
                    && look.selected == Some(usize::from(index))
                    && (line || share > 245)
                {
                    to.copy_from_slice(&[255; 4]);
                }
            }
        }
        for (domain, (parts, corner)) in self.corners.iter().zip(corners).enumerate() {
            self.corner(&mut out, domain, parts, corner);
        }
        Some(image(out))
    }

    fn corner(&self, out: &mut [u8], domain: usize, parts: &[Pixels], corner: &Corner) {
        let [ground, light, fronts @ ..] = parts else {
            return;
        };
        let (_, [right, bottom]) = CORNERS[domain];
        let at = |size: [u32; 2]| {
            let far = |far: bool, side: u32| if far { SIZE - side } else { 0 };
            [far(right, size[0]), far(bottom, size[1])]
        };
        over(out, ground, at(ground.size), 1.);
        let edge = |far: bool| if far { SIZE as f32 - PERK } else { PERK };
        let middle = Vec2::new(edge(right), edge(bottom));
        let wheel = Vec2::splat(CENTRE);
        let ray = (middle - wheel).normalize_or_zero();
        let [left, top] = at(light.size);
        for y in top..top + light.size[1] {
            for x in left..left + light.size[0] {
                let point = Vec2::new(x as f32, y as f32) + Vec2::splat(0.5);
                let from = point - middle;
                // The disc fills clockwise from its top.
                let turn = from.x.atan2(-from.y).rem_euclid(TAU) / TAU;
                let tint = if from.length() <= DISC {
                    if turn * 255. < f32::from(corner.share) {
                        0.8
                    } else {
                        0.3
                    }
                } else if BEADS.contains(&point.distance(wheel))
                    && ray.dot((point - wheel).normalize_or_zero()) > 5_f32.to_radians().cos()
                {
                    0.8
                } else {
                    continue;
                };
                let pixel = ((y * SIZE + x) * 4) as usize;
                if let Some(to) = out.get_mut(pixel..pixel + 4) {
                    add(to, COLORS[domain], tint);
                }
            }
        }
        over(out, light, at(light.size), 0.4);
        if let Some(front) = fronts.get(corner.stage.min(3)) {
            over(out, front, at(front.size), 1.);
        }
        if let Some(marker) = self.marker.as_ref().filter(|_| corner.selected) {
            // 48 pixels around the middle of the perk.
            let near = PERK as u32 - 24;
            let side = |far: bool| if far { SIZE - near - 48 } else { near };
            over(out, marker, [side(right), side(bottom)], 1.);
        }
    }
}

/// Brightens a pixel by a colour.
fn add(to: &mut [u8], color: [u8; 3], strength: f32) {
    for (to, part) in to.iter_mut().zip(color) {
        *to = (f32::from(*to) + f32::from(part) * strength).min(255.) as u8;
    }
    if let Some(alpha) = to.get_mut(3) {
        *alpha = 255;
    }
}

/// Lays a picture over the wheel with its left top corner at `at`.
fn over(out: &mut [u8], picture: &Pixels, [left, top]: [u32; 2], strength: f32) {
    let [width, _] = picture.size;
    let row = (width * 4) as usize;
    for (y, line) in (top..).zip(picture.data.chunks_exact(row)) {
        let start = ((y * SIZE + left) * 4) as usize;
        let Some(target) = out.get_mut(start..start + row) else {
            return;
        };
        for (to, from) in target
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(line.as_chunks::<4>().0)
        {
            let (Some(under), Some(cover)) = (to.get(3).copied(), from.get(3).copied()) else {
                continue;
            };
            let cover = f32::from(cover) / 255. * strength;
            let under = f32::from(under) / 255. * (1. - cover);
            let alpha = cover + under;
            if cover <= 0. {
                continue;
            }
            for (to, from) in to.iter_mut().zip(from).take(3) {
                *to = ((f32::from(*from) * cover + f32::from(*to) * under) / alpha) as u8;
            }
            if let Some(to) = to.get_mut(3) {
                *to = (alpha * 255.) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, write};

    #[test]
    fn a_corner_shows_its_ornament_and_the_mark_of_the_choice() -> TestResult {
        let folder = tempfile::tempdir()?;
        let front = Art::new(FRONTS[0].1, SIZE, SIZE);
        for art in [GROUND, front, MARKER, art::MEDIUM, art::LARGE] {
            write(folder.path(), art)?;
        }
        for (files, _) in &CORNERS {
            for (file, [width, height]) in files.iter().zip(CORNER_SIZES) {
                write(folder.path(), Art::new(file, width, height))?;
            }
        }
        let faces = Faces::load(&LocalArt::at(folder.path())).ok_or("no faces")?;
        assert!(faces.has_corners("Elite Knight") && !faces.fits("druid"));
        let look = Look {
            points: [0; 36],
            open: [true; 36],
            vessels: [false; 36],
            selected: None,
            hover: None,
        };
        let corners = [false, false, true, false].map(|selected| Corner {
            stage: 1,
            share: 128,
            selected,
        });
        let image = faces.draw("knight", &look, &corners).ok_or("no picture")?;
        let data = image.data.ok_or("no pixels")?;
        let pixel = |x: usize, y: usize| data.get((y * 522 + x) * 4..).and_then(|p| p.get(..2));
        // The ornament of the first corner, then the mark in the middle of the chosen one.
        assert_eq!(pixel(41, 41), Some(&[41, 41][..]));
        assert_eq!(pixel(521 - 41, 521 - 41), Some(&[23, 23][..]));
        assert!(faces.draw("druid", &look, &corners).is_none());
        Ok(())
    }
}
