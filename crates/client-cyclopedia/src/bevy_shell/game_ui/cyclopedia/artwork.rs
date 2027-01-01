//! Outfits, mounts and creatures in their colours, standing or walking on the spot.
use crate::bevy_shell::game_ui::{
    outfit_preview::{self, Loading},
    parts::Picture,
    species,
};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use std::sync::Arc;
/// The colours of head, primary, secondary and detail.
pub type Dye = [[u8; 3]; 4];
/// A look, the colours an outfit is worn in and its addons.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Portrait {
    pub look: u32,
    pub dye: Option<Dye>,
    pub addons: u8,
    pub walking: bool,
}
/// Lets the creature or outfit in `picture`, drawn on `entity`, walk on the spot.
pub fn walk(commands: &mut Commands, entity: Entity, picture: &Picture) {
    let look = match picture {
        Picture::Look(look) => Some(*look),
        Picture::Creature(key) => species::species(key)
            .filter(|species| !species.object)
            .map(|species| species.look),
        _ => None,
    };
    if let Some(look) = look {
        commands.entity(entity).try_insert(Portrait {
            look,
            dye: None,
            addons: 0,
            walking: true,
        });
    }
}
/// The pictures of a portrait, each with the time it stands.
struct Steps {
    pictures: Vec<(u64, Handle<Image>)>,
    /// The part of the canvas that the look fills.
    rect: Option<Rect>,
}
impl Steps {
    fn at(&self, elapsed_ms: u64) -> usize {
        let cycle: u64 = self.pictures.iter().map(|(stands, _)| stands).sum();
        let mut left = elapsed_ms % cycle.max(1);
        for (step, (stands, _)) in self.pictures.iter().enumerate() {
            if left < *stands {
                return step;
            }
            left -= stands;
        }
        0
    }
}
/// What a portrait shows; the step is missing until the first picture stands.
#[derive(Component)]
struct Shown {
    steps: Arc<Steps>,
    step: Option<usize>,
}
/// The most portraits whose pictures are kept.
const KEPT: usize = 96;
#[derive(Resource, Default)]
struct State {
    loading: Option<Loading>,
    asked: bool,
    assets: Option<outfit_preview::Assets>,
    /// `None` when the files have no such look.
    drawn: Vec<(Portrait, Option<Arc<Steps>>)>,
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<Assets<Image>>()
        .add_systems(Update, (project, step).chain().after(super::project));
}
/// The square around everything that the steps show.
fn filled(steps: &[(u32, Vec<u8>)]) -> Option<Rect> {
    const SIDE: u32 = 96;
    let (mut min, mut max) = (UVec2::splat(SIDE), UVec2::ZERO);
    for (_, pixels) in steps {
        for (at, pixel) in (0..SIDE * SIDE).zip(pixels.as_chunks::<4>().0) {
            if pixel[3] != 0 {
                let place = UVec2::new(at % SIDE, at / SIDE);
                min = min.min(place);
                max = max.max(place + UVec2::ONE);
            }
        }
    }
    if max == UVec2::ZERO {
        return None;
    }
    let side = ((max - min).max_element() + 4).min(SIDE);
    let from = ((min + max).saturating_sub(UVec2::splat(side)) / 2).min(UVec2::splat(SIDE - side));
    Some(Rect::from_corners(
        from.as_vec2(),
        (from + UVec2::splat(side)).as_vec2(),
    ))
}
fn steps(
    art: &mut outfit_preview::Assets,
    wanted: &Portrait,
    images: &mut Assets<Image>,
) -> Option<Arc<Steps>> {
    let drawn = art
        .draw_steps(wanted.look, wanted.addons, wanted.dye, wanted.walking)
        .ok()?;
    let rect = filled(&drawn);
    let pictures = drawn
        .into_iter()
        .map(|(stands, pixels)| {
            let size = Extent3d {
                width: 96,
                height: 96,
                depth_or_array_layers: 1,
            };
            let image = Image::new(
                size,
                TextureDimension::D2,
                pixels,
                TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::default(),
            );
            (u64::from(stands), images.add(image))
        })
        .collect();
    Some(Arc::new(Steps { pictures, rect }))
}
fn project(
    mut commands: Commands,
    portraits: Query<(Entity, &Portrait), Without<Shown>>,
    mut state: ResMut<State>,
    mut images: ResMut<Assets<Image>>,
) {
    if portraits.is_empty() {
        return;
    }
    let state = &mut *state;
    if let Some(answer) = state.loading.as_mut().and_then(Loading::ready) {
        state.loading = None;
        state.assets = answer;
    }
    if !state.asked {
        state.asked = true;
        state.loading = std::env::var_os(crate::map::ASSET_DIR_ENV)
            .map(|root| Loading::start(std::path::PathBuf::from(root)));
    }
    // One look is drawn in a frame, so that a full page does not stop the game.
    let mut may_draw = true;
    for (entity, portrait) in &portraits {
        let known = (state.drawn.iter().find(|(drawn, _)| drawn == portrait))
            .map(|(_, steps)| steps.clone());
        let steps = match (known, &mut state.assets) {
            (Some(steps), _) => steps,
            (None, Some(art)) if may_draw => {
                may_draw = false;
                let steps = steps(art, portrait, &mut images);
                if state.drawn.len() >= KEPT {
                    state.drawn.remove(0);
                }
                state.drawn.push((*portrait, steps.clone()));
                steps
            }
            _ => continue,
        };
        if let Some(steps) = steps {
            commands
                .entity(entity)
                .try_insert(Shown { steps, step: None });
        }
    }
}
fn step(
    mut commands: Commands,
    time: Option<Res<Time>>,
    mut portraits: Query<(Entity, &mut Shown)>,
) {
    let elapsed = time.map_or(0, |time| time.elapsed().as_millis() as u64);
    for (entity, mut shown) in &mut portraits {
        let step = shown.steps.at(elapsed);
        if shown.step == Some(step) {
            continue;
        }
        let Some((_, image)) = shown.steps.pictures.get(step) else {
            continue;
        };
        let picture = ImageNode {
            rect: shown.steps.rect,
            ..ImageNode::new(image.clone())
        };
        commands.entity(entity).try_insert(picture);
        shown.step = Some(step);
    }
}

#[test]
fn a_walk_shows_each_step_for_its_time_and_starts_again() {
    let steps = Steps {
        pictures: vec![(100, Handle::default()), (200, Handle::default())],
        rect: None,
    };
    for (elapsed, step) in [(0, 0), (99, 0), (100, 1), (299, 1), (300, 0)] {
        assert_eq!(steps.at(elapsed), step, "{elapsed}");
    }
}

#[test]
fn the_picture_is_cut_to_a_square_around_every_step() {
    let mut steps = vec![(100, vec![0; 96 * 96 * 4]); 2];
    assert!(filled(&steps).is_none());
    steps[0].1[(50 * 96 + 40) * 4 + 3] = 255;
    steps[1].1[(50 * 96 + 59) * 4 + 3] = 255;
    let rect = filled(&steps).unwrap_or_default();
    assert_eq!(rect.size(), Vec2::splat(24.));
    assert!(rect.contains(Vec2::new(40., 50.)) && rect.contains(Vec2::new(59., 50.)));
}
