//! Optional interface pictures from a folder of the player's own, named by `OTERYN_LOCAL_ART`.
//! Only relative names and sizes are known here; a picture that is absent, damaged or of another
//! size leaves the built-in look. Nothing is copied out of the folder.
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub mod controls;
pub mod skin;

const ROOT_ENV: &str = "OTERYN_LOCAL_ART";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The widest strip is 6432x32, the largest square 522x522.
const MAX_BYTES: u64 = 4 << 20;
const MAX_SIDE: u32 = 8192;

/// One picture of the folder with the size it must have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Art {
    pub file: &'static str,
    pub width: u32,
    pub height: u32,
}
impl Art {
    pub const fn new(file: &'static str, width: u32, height: u32) -> Self {
        Self {
            file,
            width,
            height,
        }
    }
}

/// The speech bubble of an NPC that talks, the first of the four marks, in the upper left corner of
/// a clear 32x32 cell.
pub fn npc_talk_mark() -> Option<Vec<u8>> {
    talk_mark(&LocalArt::from_env())
}
pub const NPC_MARKS: Art = Art::new("images/creatures/hud/flags/npc-categories.png", 72, 18);
pub fn talk_mark(art: &LocalArt) -> Option<Vec<u8>> {
    art.sheet([32; 2], &[(NPC_MARKS, [0, 0, 18, 18], [0; 2])])?
        .data
}

/// The folder and the pictures already asked for, the missing ones included.
#[derive(Resource, Default)]
pub struct LocalArt {
    pub root: Option<PathBuf>,
    seen: HashMap<Art, Option<Handle<Image>>>,
    made: HashMap<&'static str, Option<Handle<Image>>>,
}
impl LocalArt {
    pub fn from_env() -> Self {
        let art = std::env::var_os(ROOT_ENV)
            .map(|root| Self::at(Path::new(&root)))
            .unwrap_or_default();
        if art.root.is_some() {
            info!("Local interface pictures are on");
        }
        art
    }
    pub fn at(root: &Path) -> Self {
        Self {
            root: root.canonicalize().ok().filter(|root| root.is_dir()),
            ..default()
        }
    }
    /// The decoded picture, when the folder has it in the expected size.
    pub fn read(&self, art: Art) -> Option<Image> {
        let root = self.root.as_ref()?;
        let path = root.join(art.file).canonicalize().ok()?;
        let png = path
            .extension()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("png"));
        let about = path.metadata().ok()?;
        if !path.starts_with(root) || !png || !about.is_file() || about.len() > MAX_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        // The size stands in the header, so a wrong picture is refused before it is decoded.
        if bytes.get(..8) != Some(PNG)
            || bytes.get(16..20) != Some(&art.width.to_be_bytes()[..])
            || bytes.get(20..24) != Some(&art.height.to_be_bytes()[..])
            || art.width.max(art.height) > MAX_SIDE
        {
            return None;
        }
        let image = Image::from_buffer(
            &bytes,
            ImageType::Format(ImageFormat::Png),
            CompressedImageFormats::NONE,
            true,
            ImageSampler::nearest(),
            RenderAssetUsages::default(),
        )
        .ok()?;
        if image.texture_descriptor.format == TextureFormat::Rgba8UnormSrgb {
            return Some(image);
        }
        let mut image = image.convert(TextureFormat::Rgba8UnormSrgb)?;
        image.sampler = ImageSampler::nearest();
        Some(image)
    }
    /// The loaded picture; each file is read once.
    pub fn get(&mut self, images: &mut Assets<Image>, art: Art) -> Option<Handle<Image>> {
        self.root.as_ref()?;
        if let Some(seen) = self.seen.get(&art) {
            return seen.clone();
        }
        let handle = self.read(art).map(|image| images.add(image));
        self.seen.insert(art, handle.clone());
        handle
    }
    /// Both pictures or none, for the two states of one control.
    pub fn pair(
        &mut self,
        images: &mut Assets<Image>,
        first: Art,
        second: Art,
    ) -> Option<[Handle<Image>; 2]> {
        Some([self.get(images, first)?, self.get(images, second)?])
    }
    /// The picture if it is loaded already.
    pub fn known(&self, art: Art) -> Option<&Handle<Image>> {
        self.seen.get(&art)?.as_ref()
    }
    /// A picture put together from others by `build`, once per `name`.
    pub(super) fn made(
        &mut self,
        images: &mut Assets<Image>,
        name: &'static str,
        build: impl FnOnce(&Self) -> Option<Image>,
    ) -> Option<Handle<Image>> {
        self.root.as_ref()?;
        if let Some(made) = self.made.get(name) {
            return made.clone();
        }
        let handle = build(self).map(|image| images.add(image));
        self.made.insert(name, handle.clone());
        handle
    }
    /// A sheet of `size` in memory with each region of a picture copied to its place, or `None`
    /// when a picture is absent. A region is `[x, y, width, height]`.
    pub fn sheet(&self, size: [u32; 2], parts: &[(Art, [u32; 4], [u32; 2])]) -> Option<Image> {
        let [width, height] = size;
        let mut pixels = vec![0_u8; (width * height * 4) as usize];
        for (art, [x, y, w, h], [to_x, to_y]) in parts {
            let image = self.read(*art)?;
            let from = image.data.as_ref()?;
            if x + w > art.width || y + h > art.height || to_x + w > width || to_y + h > height {
                return None;
            }
            let run = (w * 4) as usize;
            for row in 0..*h {
                let source = (((y + row) * art.width + x) * 4) as usize;
                let target = (((to_y + row) * width + to_x) * 4) as usize;
                let line = pixels.get_mut(target..target + run)?;
                // A see-through pixel keeps what an earlier part has put there.
                for (to, from) in line
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(from.get(source..source + run)?.as_chunks::<4>().0)
                {
                    if to.last() == Some(&0) || from.last().is_some_and(|alpha| *alpha >= 128) {
                        to.copy_from_slice(from);
                    }
                }
            }
        }
        let mut image = Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.sampler = ImageSampler::nearest();
        Some(image)
    }
}
