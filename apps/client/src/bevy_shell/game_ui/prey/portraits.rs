//! Load pinned appearance pixels away from the game schedule.
use super::*;
use crate::play::feature_0150_house_podium::view::preview_assets::Assets as Artwork;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_tasks::{IoTaskPool, Task, futures::check_ready};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Component, Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
pub(in crate::bevy_shell::game_ui) struct Portrait {
    object: bool,
    pub look: u32,
    /// Only the black outline of the creature.
    shadow: bool,
}
impl Portrait {
    /// The outfit, or with `object` the object, of this look id.
    pub(in crate::bevy_shell::game_ui) fn new(object: bool, look: u32) -> Self {
        Self {
            object,
            look,
            shadow: false,
        }
    }
    /// The same portrait as a black outline.
    pub(in crate::bevy_shell::game_ui) fn shadow(self) -> Self {
        Self {
            shadow: true,
            ..self
        }
    }
    /// The creature by its key in the shipped species list.
    pub(in crate::bevy_shell::game_ui) fn of_creature(key: &str) -> Option<Self> {
        catalogue::species(key).map(|species| Self::new(species.object, species.look))
    }
}
type Batch = (Option<Artwork>, Vec<(Portrait, Option<Vec<u8>>)>);
/// A loaded portrait and its visible region; `None` when no artwork exists.
type LoadedPortrait = Option<(Handle<Image>, Option<Rect>)>;
#[derive(Resource, Default)]
pub(super) struct Library {
    pub root: Option<PathBuf>,
    assets: Option<Artwork>,
    task: Option<Task<Batch>>,
    images: BTreeMap<Portrait, LoadedPortrait>,
}
pub(super) fn install(app: &mut App) {
    app.insert_resource(Library {
        root: std::env::var_os(crate::map::ASSET_DIR_ENV).map(PathBuf::from),
        ..default()
    })
    .init_resource::<Assets<Image>>()
    .add_systems(Update, project.after(super::project));
}
pub(super) fn attach_sized(commands: &mut Commands, parent: Entity, key: &str, size: f32) {
    let Some(portrait) = Portrait::of_creature(key) else {
        return;
    };
    attach(
        commands,
        parent,
        format!("prey.portrait.{key}"),
        portrait,
        size,
    );
}
/// The creature of an outfit, mount or familiar before the name in its row.
pub(in crate::bevy_shell::game_ui) fn attach_look(
    commands: &mut Commands,
    parent: Entity,
    look: u32,
    size: f32,
) {
    let portrait = Portrait::new(false, look);
    attach(
        commands,
        parent,
        format!("look.portrait.{look}"),
        portrait,
        size,
    );
}
fn attach(commands: &mut Commands, parent: Entity, name: String, portrait: Portrait, size: f32) {
    let entity = commands
        .spawn((
            Name::new(name),
            portrait,
            Pickable::IGNORE,
            Node {
                width: px(size),
                height: px(size),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).insert_children(0, &[entity]);
}
/// 0150-house-podium::preview::compose starts with opaque charcoal.
const GROUND: [u8; 4] = [32, 32, 32, 255];

/// OTClient's shader "Outfit - cyclopedia-black"; the canvas around the creature is clear.
fn blacken(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = if *pixel == GROUND || pixel[3] == 0 {
            [0; 4]
        } else {
            [0, 0, 0, 255]
        };
    }
}
// The shared podium canvas includes transparent room for large mounts.
// Select a square UV region once per portrait, preserving aspect ratio.
fn portrait_rect(pixels: &[u8]) -> Option<Rect> {
    const SIDE: usize = 128;
    if pixels.len() != SIDE * SIDE * 4 {
        return None;
    }
    let mut min = UVec2::splat(SIDE as u32);
    let mut max = UVec2::ZERO;
    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] == 0 || *pixel == GROUND {
            continue;
        }
        let coord = UVec2::new((i % SIDE) as u32, (i / SIDE) as u32);
        min = min.min(coord);
        max = max.max(coord + UVec2::ONE);
    }
    if max == UVec2::ZERO {
        return None;
    }
    let extent = ((max - min).max_element() + 4).min(SIDE as u32);
    let origin = (min + max).saturating_sub(UVec2::splat(extent)) / 2;
    let origin = origin.min(UVec2::splat(SIDE as u32 - extent));
    Some(Rect::from_corners(
        origin.as_vec2(),
        (origin + UVec2::splat(extent)).as_vec2(),
    ))
}

fn project(
    mut commands: Commands,
    mut library: ResMut<Library>,
    mut images: ResMut<Assets<Image>>,
    portraits: Query<(Entity, &Portrait), Without<ImageNode>>,
) {
    if let Some((assets, batch)) = library.task.as_mut().and_then(check_ready) {
        library.assets = assets;
        library.task = None;
        for (portrait, pixels) in batch {
            let image = pixels.map(|rgba| {
                let rect = portrait_rect(&rgba);
                let image = images.add(Image::new(
                    Extent3d {
                        width: 128,
                        height: 128,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    bevy::asset::RenderAssetUsages::default(),
                ));
                (image, rect)
            });
            library.images.insert(portrait, image);
        }
    }
    let mut missing = BTreeSet::new();
    for (entity, portrait) in &portraits {
        match library.images.get(portrait) {
            Some(Some((image, rect))) => {
                commands.entity(entity).try_insert(ImageNode {
                    rect: *rect,
                    ..ImageNode::new(image.clone())
                });
            }
            Some(None) => {
                commands.entity(entity).try_insert(Visibility::Hidden);
            }
            None => {
                missing.insert(*portrait);
            }
        }
    }
    let Some(root) = library
        .root
        .as_ref()
        .filter(|_| library.task.is_none() && !missing.is_empty())
        .cloned()
    else {
        return;
    };
    let assets = library.assets.take();
    library.task = Some(
        IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().num_threads(1).build())
            .spawn(async move {
                let mut assets = assets.or_else(|| Artwork::load(&root).ok());
                let batch = missing
                    .into_iter()
                    .map(|portrait| {
                        let pixels = assets
                            .as_mut()
                            .and_then(|a| {
                                a.render(
                                    oteryn_client_runtime::cui3::house_podium::preview::Artwork {
                                        object: portrait.object,
                                        direction: 2,
                                        looks: [portrait.look; 2],
                                    },
                                )
                                .ok()
                            })
                            .and_then(|mut pictures| pictures.pop())
                            .map(|mut pixels| {
                                if portrait.shadow {
                                    blacken(&mut pixels);
                                }
                                pixels
                            });
                        (portrait, pixels)
                    })
                    .collect();
                (assets, batch)
            }),
    );
}

#[test]
fn portrait_uv_is_square_and_stays_inside_canvas() -> Result<(), Box<dyn std::error::Error>> {
    let mut pixels = vec![0; 128 * 128 * 4];
    assert!(portrait_rect(&pixels).is_none());
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = [32, 32, 32, 255];
    }
    assert!(portrait_rect(&pixels).is_none());
    for x in 96..128 {
        pixels[(127 * 128 + x) * 4] = 255;
    }
    let rect = portrait_rect(&pixels).ok_or("visible row")?;
    assert_eq!(rect.size(), Vec2::splat(36.));
    assert_eq!(rect.max, Vec2::splat(128.));
    Ok(())
}

#[test]
fn a_shadow_keeps_the_outline_and_clears_the_ground() {
    let mut pixels = vec![0; 128 * 128 * 4];
    pixels[..12].copy_from_slice(&[32, 32, 32, 255, 200, 90, 10, 255, 0, 0, 0, 0]);
    blacken(&mut pixels);
    assert_eq!(pixels[..12], [0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0]);
    assert!(portrait_rect(&pixels).is_some());
}
