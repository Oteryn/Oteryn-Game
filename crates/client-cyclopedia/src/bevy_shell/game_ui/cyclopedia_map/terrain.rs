//! The ground of the map: hash-pinned satellite and minimap chunks, painted off the UI thread,
//! or the tiles the player has explored where there is no such file.
use super::State;
use crate::{bevy_shell::owner::HostOwner, play::PlayView};
use bevy::{
    math::DVec2,
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future},
};
use oteryn_client_assets::{
    AssetStore,
    world::{MANIFEST_PATH, MANIFEST_SHA256},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

/// The part of the world in the map area.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Sight {
    pub centre: (i32, i32),
    pub floor: i8,
    pub zoom: i8,
    pub size: UVec2,
}
impl Sight {
    /// Pixels of a tile (`UIMinimap::setZoom`).
    pub fn scale(&self) -> f64 {
        2f64.powi(i32::from(self.zoom))
    }
    /// The world position of the upper left corner; the centre is the middle of its tile.
    pub fn origin(&self) -> DVec2 {
        DVec2::new(f64::from(self.centre.0), f64::from(self.centre.1)) + 0.5
            - self.size.as_dvec2() / (2. * self.scale())
    }
    /// Where a corner between tiles is in the map area.
    pub fn point(&self, x: f64, y: f64) -> Vec2 {
        ((DVec2::new(x, y) - self.origin()) * self.scale()).as_vec2()
    }
    pub fn tile(&self, point: Vec2) -> (i32, i32) {
        let at = (self.origin() + point.as_dvec2() / self.scale()).floor();
        (at.x as i32, at.y as i32)
    }
}

/// An RGBA picture of the map area.
pub(super) struct Canvas {
    sight: Sight,
    pixels: Vec<u8>,
}
impl Canvas {
    pub fn new(sight: Sight) -> Self {
        Self {
            sight,
            pixels: vec![0; (sight.size.x * sight.size.y * 4) as usize],
        }
    }
    /// Paints the tiles from the first corner up to the second.
    pub fn fill(&mut self, [left, top, right, bottom]: [i32; 4], color: [u8; 4]) {
        let limit = self.sight.size.as_vec2();
        let corner = |x: i32, y: i32| {
            self.sight
                .point(f64::from(x), f64::from(y))
                .ceil()
                .clamp(Vec2::ZERO, limit)
                .as_uvec2()
        };
        let (from, to) = (corner(left, top), corner(right, bottom));
        for y in from.y..to.y {
            for x in from.x..to.x {
                let at = ((y * self.sight.size.x + x) * 4) as usize;
                if let Some(pixel) = self.pixels.get_mut(at..at + 4) {
                    pixel.copy_from_slice(&color);
                }
            }
        }
    }
    pub fn image(self) -> Image {
        use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
        Image::new(
            Extent3d {
                width: self.sight.size.x,
                height: self.sight.size.y,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.pixels,
            TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        )
    }
}

/// What the ground shows: the sight, the view and the visibility of the floors below.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Look {
    pub sight: Sight,
    pub surface: bool,
    pub opacity: u8,
}

/// A chunk file: its name tells the detail and the place.
struct Chunk {
    satellite: bool,
    lod: i32,
    x: i32,
    y: i32,
    floor: i32,
    name: String,
}
/// The opened map files with the chunks read last.
struct Shelf {
    store: AssetStore,
    chunks: Vec<Chunk>,
    read: Mutex<Vec<(String, Arc<Vec<u8>>)>>,
}
const NO_FILES: &str = "Set the asset directory to load the world map";
/// A chunk has a megabyte of pixels.
const KEPT: usize = 48;

impl Shelf {
    fn open(root: &std::path::Path) -> Result<Self, String> {
        let store = AssetStore::open_pinned(
            &root.join("content/assets/files"),
            &root.join(MANIFEST_PATH),
            MANIFEST_SHA256,
        )
        .map_err(|error| error.to_string())?;
        let chunks = store.file_names().filter_map(chunk).collect();
        Ok(Self {
            store,
            chunks,
            read: Mutex::default(),
        })
    }
    fn satellite(&self, floor: i8) -> bool {
        self.chunks
            .iter()
            .any(|chunk| chunk.satellite && chunk.floor == i32::from(floor))
    }
    fn pixels(&self, name: &str) -> Result<Arc<Vec<u8>>, String> {
        let kept = || self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, data)) = kept().iter().find(|(found, _)| found == name) {
            return Ok(data.clone());
        }
        let data = self
            .store
            .map_chunk(name)
            .map_err(|error| error.to_string())?;
        let data = Arc::new(data);
        let mut read = kept();
        if read.len() >= KEPT {
            read.remove(0);
        }
        read.push((name.to_owned(), data.clone()));
        Ok(data)
    }
}

fn chunk(name: &str) -> Option<Chunk> {
    let mut fields = name.split('-');
    let satellite = match fields.next()? {
        "satellite" => true,
        "minimap" => false,
        _ => return None,
    };
    let mut number = || fields.next()?.parse::<i32>().ok();
    Some(Chunk {
        satellite,
        lod: number()?,
        x: 32 * number()?,
        y: 32 * number()?,
        floor: number()?,
        name: name.to_owned(),
    })
}

/// The picture on the screen, and how many explored tiles it shows if it is made of them.
struct Ground {
    look: Look,
    explored: Option<usize>,
    empty: bool,
    image: Handle<Image>,
}

/// A picture that is being drawn, for the look it was asked with.
type Drawing = (Look, Task<Result<Option<Image>, String>>);

#[derive(Resource, Default)]
pub struct Cache {
    pub root: Option<PathBuf>,
    opening: Option<Task<Result<Shelf, String>>>,
    shelf: Option<Arc<Shelf>>,
    pub error: Option<String>,
    task: Option<Drawing>,
    ground: Option<Ground>,
}
impl Cache {
    /// Whether the floor has a satellite view; unknown until the files are open.
    pub fn satellite(&self, floor: i8) -> Option<bool> {
        match (&self.shelf, &self.error) {
            (_, Some(_)) => Some(false),
            (Some(shelf), None) => Some(floor <= super::SEA && shelf.satellite(floor)),
            (None, None) => None,
        }
    }
    /// Why the map area is black.
    pub fn notice(&self) -> &'static str {
        match (&self.ground, &self.error) {
            (Some(Ground { empty: true, .. }), Some(error)) if error == NO_FILES => NO_FILES,
            (Some(Ground { empty: true, .. }), Some(_)) => "The map files could not be read",
            (Some(Ground { empty: true, .. }), None) => "No map artwork for this area and floor",
            _ => "",
        }
    }
    /// What the picture on the screen shows.
    #[cfg(any(test, feature = "test-support"))]
    pub fn painted(&self) -> Option<(Look, bool, &Handle<Image>)> {
        self.ground
            .as_ref()
            .map(|ground| (ground.look, ground.explored.is_some(), &ground.image))
    }
    pub fn open(&mut self) {
        if let Some(result) = self
            .opening
            .as_mut()
            .and_then(|task| block_on(future::poll_once(task)))
        {
            self.opening = None;
            match result {
                Ok(shelf) => self.shelf = Some(Arc::new(shelf)),
                Err(error) => self.error = Some(error),
            }
        }
        if self.shelf.is_some() || self.opening.is_some() || self.error.is_some() {
            return;
        }
        let root = self
            .root
            .clone()
            .or_else(|| std::env::var_os(crate::map::ASSET_DIR_ENV).map(PathBuf::from));
        if let Some(root) = root {
            self.opening =
                Some(AsyncComputeTaskPool::get().spawn(async move { Shelf::open(&root) }));
        } else {
            self.error = Some(NO_FILES.into());
        }
    }
    /// Takes the map files another picture has opened.
    pub fn share(&mut self, other: &Self) {
        if self.root.is_none() && other.root.is_some() {
            self.root.clone_from(&other.root);
        }
        if self.shelf.is_none() && other.shelf.is_some() {
            self.shelf.clone_from(&other.shelf);
            self.opening = None;
            self.error = None;
        }
    }
    /// Forgets the picture; the files stay open.
    pub fn close(&mut self) {
        self.task = None;
        self.ground = None;
        self.error = None;
        if let Some(shelf) = &self.shelf {
            shelf
                .read
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
    }
    /// Whether there is anything to forget.
    pub fn used(&self) -> bool {
        self.task.is_some() || self.ground.is_some() || self.error.is_some()
    }
    /// Draws the look beside the game, one picture at a time.
    pub fn draw(&mut self, look: Look, view: &PlayView, images: &mut Assets<Image>) {
        let finished = self
            .task
            .as_mut()
            .and_then(|(look, task)| Some((*look, block_on(future::poll_once(task))?)));
        if let Some((done, result)) = finished {
            self.task = None;
            self.ground = Some(match result {
                Ok(Some(image)) => Ground {
                    look: done,
                    explored: None,
                    empty: false,
                    image: images.add(image),
                },
                Ok(None) => explored(done, view, images),
                Err(error) => {
                    self.error = Some(error);
                    explored(done, view, images)
                }
            });
        }
        let known = view.satellite_map(|cells, _| cells.len());
        let current = self.ground.as_ref().is_some_and(|ground| {
            ground.look == look && ground.explored.is_none_or(|count| count == known)
        });
        if current || self.task.is_some() {
            return;
        }
        if self.error.is_some() {
            self.ground = Some(explored(look, view, images));
        } else if let Some(shelf) = self.shelf.clone() {
            let task = AsyncComputeTaskPool::get().spawn(async move { look.image(&shelf) });
            self.task = Some((look, task));
        }
    }
    /// Puts the picture where the sight wants it. Until the next one is ready, the last one moves
    /// and grows with the map.
    pub fn place(&self, sight: Sight, image: &mut Mut<ImageNode>, node: &mut Mut<Node>) {
        let Some(ground) = &self.ground else {
            return;
        };
        if image.image != ground.image {
            image.image = ground.image.clone();
        }
        let shown = ground.look.sight;
        let corner = shown.origin();
        let at = sight.point(corner.x, corner.y);
        let size = shown.size.as_vec2() * (sight.scale() / shown.scale()) as f32;
        let place = [px(at.x), px(at.y), px(size.x), px(size.y)];
        if [node.left, node.top, node.width, node.height] != place {
            [node.left, node.top, node.width, node.height] = place;
        }
    }
}

pub(super) fn paint(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut cache: ResMut<Cache>,
    mut images: ResMut<Assets<Image>>,
    mut nodes: Query<(&mut ImageNode, &mut Node)>,
) {
    let (Some(view), Some(play)) = (state.view, &owner.play) else {
        if cache.used() {
            cache.close();
        }
        return;
    };
    cache.open();
    let sight = state.sight();
    let Some(surface) = state
        .surface
        .filter(|_| sight.size.cmpgt(UVec2::ZERO).all())
    else {
        return;
    };
    let look = Look {
        sight,
        surface,
        opacity: if surface && sight.floor < super::SEA {
            state.separator
        } else {
            100
        },
    };
    cache.draw(look, &play.view, &mut images);
    if let Ok((mut image, mut node)) = nodes.get_mut(view.ground) {
        cache.place(sight, &mut image, &mut node);
    }
}

/// The tiles the player has seen, in the colours of the sidebar map.
fn explored(look: Look, view: &PlayView, images: &mut Assets<Image>) -> Ground {
    let sight = look.sight;
    let mut canvas = Canvas::new(sight);
    let (left, top) = sight.tile(Vec2::ZERO);
    let (right, bottom) = sight.tile(sight.size.as_vec2());
    let floor = i16::from(sight.floor);
    let mut empty = true;
    let count = view.satellite_map(|cells, _| {
        for x in left..=right {
            for (&(_, _, y), &color) in cells.range((floor, x, top)..=(floor, x, bottom)) {
                empty = false;
                let part = |step: u8| (color / step % 6) * 51;
                canvas.fill([x, y, x + 1, y + 1], [part(36), part(6), part(1), 255]);
            }
        }
        cells.len()
    });
    Ground {
        look,
        explored: Some(count),
        empty,
        image: images.add(canvas.image()),
    }
}

impl Look {
    /// The painted chunks, or nothing where no file covers the sight.
    fn image(self, shelf: &Shelf) -> Result<Option<Image>, String> {
        let scale = self.sight.scale();
        let origin = self.sight.origin();
        let [width, height] = [self.sight.size.x as i32, self.sight.size.y as i32];
        let (left, top) = self.sight.tile(Vec2::ZERO);
        let (right, bottom) = self.sight.tile(self.sight.size.as_vec2());
        let best = if scale >= 2. && self.surface {
            16
        } else if scale >= 1. {
            32
        } else {
            64
        };
        let coarser = (best * 2).min(64);
        let target = i32::from(self.sight.floor);
        let deepest = if self.surface {
            target.max(i32::from(super::SEA))
        } else {
            target
        };
        let mut chunks: Vec<&Chunk> = shelf
            .chunks
            .iter()
            .filter(|chunk| {
                let span = 16 * chunk.lod;
                chunk.satellite == self.surface
                    && (chunk.lod == best || chunk.lod == coarser)
                    && (target..=deepest).contains(&chunk.floor)
                    && (chunk.floor == target || self.opacity > 0)
                    && chunk.x <= right
                    && chunk.y <= bottom
                    && chunk.x + span > left
                    && chunk.y + span > top
            })
            .collect();
        if chunks.is_empty() {
            return Ok(None);
        }
        // From the lowest floor up, and the finer chunks over the coarser ones.
        chunks.sort_unstable_by_key(|chunk| {
            std::cmp::Reverse((chunk.floor, chunk.lod, chunk.x, chunk.y))
        });
        let mut canvas = Canvas::new(self.sight);
        let mut layer = new_floor_layer(canvas.pixels.len());
        for floor in chunks.chunk_by(|a, b| a.floor == b.floor) {
            layer.fill(0);
            for chunk in floor {
                let data = shelf.pixels(&chunk.name)?;
                let span = 16 * chunk.lod;
                let edge = |value: i32, start: f64, limit: i32| {
                    (((f64::from(value) - start) * scale).ceil() as i32).clamp(0, limit)
                };
                let texel = |pixel: i32, start: f64, first: i32| {
                    let tile = f64::from(pixel) / scale + start - f64::from(first);
                    ((tile * 32. / f64::from(chunk.lod)) as usize).min(511)
                };
                for y in edge(chunk.y, origin.y, height)..edge(chunk.y + span, origin.y, height) {
                    let row = texel(y, origin.y, chunk.y) * 512;
                    for x in edge(chunk.x, origin.x, width)..edge(chunk.x + span, origin.x, width) {
                        let from = (row + texel(x, origin.x, chunk.x)) * 4;
                        let to = ((y * width + x) * 4) as usize;
                        let (Some(ink), Some(pixel)) =
                            (data.get(from..from + 4), layer.get_mut(to..to + 4))
                        else {
                            continue;
                        };
                        let alpha = u32::from(ink[3]);
                        for channel in 0..3 {
                            pixel[channel] = ((u32::from(ink[channel]) * alpha
                                + u32::from(pixel[channel]) * (255 - alpha))
                                / 255) as u8;
                        }
                        pixel[3] = (alpha + u32::from(pixel[3]) * (255 - alpha) / 255) as u8;
                    }
                }
            }
            let opacity = if floor.first().is_some_and(|chunk| chunk.floor == target) {
                100
            } else {
                u32::from(self.opacity)
            };
            blend(&layer, &mut canvas.pixels, opacity);
        }
        Ok(Some(canvas.image()))
    }
}

fn blend(layer: &[u8], pixels: &mut [u8], opacity: u32) {
    for (ink, pixel) in layer
        .as_chunks::<4>()
        .0
        .iter()
        .zip(pixels.as_chunks_mut::<4>().0.iter_mut())
    {
        if ink[3] == 0 {
            continue;
        }
        let alpha = u32::from(ink[3]) * opacity / 100;
        for channel in 0..3 {
            pixel[channel] = (u32::from(ink[channel]) * opacity / 100
                + u32::from(pixel[channel]) * (255 - alpha) / 255)
                .min(255) as u8;
        }
        pixel[3] = 255;
    }
}

fn new_floor_layer(bytes: usize) -> Vec<u8> {
    #[cfg(any(test, feature = "test-support"))]
    FLOOR_LAYERS.set(FLOOR_LAYERS.get() + 1);
    vec![0; bytes]
}

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    static FLOOR_LAYERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn stacked_satellite_floors_share_one_layer() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let shelf = Shelf::open(&root)?;
    FLOOR_LAYERS.set(0);
    let look = Look {
        sight: Sight {
            centre: (31904, 31008),
            floor: 0,
            zoom: 2,
            size: UVec2::new(256, 256),
        },
        surface: true,
        opacity: 50,
    };
    assert!(look.image(&shelf)?.is_some());
    assert_eq!(FLOOR_LAYERS.get(), 1);
    assert!(shelf.satellite(0) && !shelf.satellite(8));
    Ok(())
}

#[test]
fn a_tile_and_its_place_in_the_map_area_agree() {
    let sight = Sight {
        centre: (100, 200),
        floor: 7,
        zoom: 1,
        size: UVec2::new(480, 400),
    };
    assert_eq!(sight.point(100., 200.), Vec2::new(239., 199.));
    assert_eq!(sight.tile(Vec2::new(240., 200.)), (100, 200));
    assert_eq!(sight.tile(Vec2::new(241.5, 198.5)), (101, 199));
}
