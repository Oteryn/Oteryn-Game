//! Optional interface pictures from a folder of the player's own, named by `OTERYN_LOCAL_ART`.
//! Only relative names and sizes are known here; a picture that is absent, damaged or of another
//! size leaves the built-in look. The section `icons` of `ui.json` may name another file for a
//! picture, which is drawn in the size of the first. Nothing is copied out of the folder.
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Mutex,
};

pub mod controls;
pub mod icons;
pub mod skin;

const ROOT_ENV: &str = "OTERYN_LOCAL_ART";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The widest strip is 6432x32, the largest square 522x522.
const MAX_BYTES: u64 = 4 << 20;
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 4 << 20;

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

/// The marks of NPCs, each in the upper left corner of a clear 32x32 cell: the speech bubbles of
/// one that talks, trades, travels and serves in a house, and the two quest marks "!" and "?".
pub fn npc_marks() -> [Option<Vec<u8>>; 6] {
    marks_of(&LocalArt::from_env())
}
pub const NPC_MARKS: Art = Art::new("images/creatures/hud/flags/npc-categories.png", 72, 18);
pub const QUEST_MARKS: Art = Art::new("images/creatures/hud/flags/quests.png", 264, 11);
pub fn marks_of(art: &LocalArt) -> [Option<Vec<u8>>; 6] {
    [
        (NPC_MARKS, [0, 0, 18, 18]),
        (NPC_MARKS, [18, 0, 18, 18]),
        (NPC_MARKS, [36, 0, 18, 18]),
        (NPC_MARKS, [54, 0, 18, 18]),
        (QUEST_MARKS, [18 * 11, 0, 11, 11]),
        (QUEST_MARKS, [19 * 11, 0, 11, 11]),
    ]
    .map(|(strip, part)| art.sheet([32; 2], &[(strip, part, [0; 2])])?.data)
}

/// A picture that the client uses. Its handle stays the same when its content changes, so every
/// node that draws it changes with it.
#[derive(Default)]
struct Kept {
    handle: Option<Handle<Image>>,
    shown: bool,
}
impl Kept {
    fn set(&mut self, images: &mut Assets<Image>, image: Option<Image>) {
        let Some(image) = image else {
            self.shown = false;
            return;
        };
        match &self.handle {
            Some(handle) => self.shown = images.insert(handle.id(), image).is_ok(),
            None => {
                self.handle = Some(images.add(image));
                self.shown = true;
            }
        }
    }
    fn get(&self) -> Option<&Handle<Image>> {
        self.handle.as_ref().filter(|_| self.shown)
    }
}
/// A picture put together from others.
#[derive(Default)]
struct Made {
    kept: Kept,
    from: BTreeSet<&'static str>,
    /// One of the others changed.
    old: bool,
}

/// The folder and the pictures already asked for, the missing ones included.
#[derive(Resource, Default)]
pub struct LocalArt {
    pub root: Option<PathBuf>,
    seen: HashMap<Art, Kept>,
    made: HashMap<&'static str, Made>,
    /// The icons of `slot/` names with the file that each draws.
    slots: BTreeMap<String, (String, Kept)>,
    /// The names that were read since the last made picture was begun.
    names: Mutex<BTreeSet<&'static str>>,
    /// The edited map as it was asked for, and as it is used: without files that cannot be read.
    edited: Option<[icons::Map; 2]>,
}
impl LocalArt {
    pub fn from_env() -> Self {
        let art = std::env::var_os(ROOT_ENV)
            .map(|root| Self::at(Path::new(&root)))
            .unwrap_or_default();
        #[cfg(feature = "live-ui")]
        let art = art.with_edits();
        if art.root.is_some() {
            info!("Local interface pictures are on");
        }
        art
    }
    /// What is built at the start already shows the edited icons. The watching thread reports a
    /// mistake in the file.
    #[cfg(feature = "live-ui")]
    fn with_edits(mut self) -> Self {
        use crate::bevy_shell::ui::{live_file, one_file::Section};
        if self.root.is_some()
            && let Some(Ok(map)) =
                live_file::Reader::new(live_file::source(Section::Icons), icons::read).poll()
        {
            self.adopt(map);
        }
        self
    }
    pub fn at(root: &Path) -> Self {
        Self {
            root: root.canonicalize().ok().filter(|root| root.is_dir()),
            ..default()
        }
    }
    fn map(&self) -> &icons::Map {
        match &self.edited {
            Some([_, used]) => used,
            None => icons::compiled(),
        }
    }
    /// The decoded picture, when the folder has it in the expected size. Another file that the
    /// icons name for it is brought to this size.
    pub fn read(&self, art: Art) -> Option<Image> {
        if let Ok(mut names) = self.names.lock() {
            names.insert(art.file);
        }
        let file = self.map().get(art.file).map_or(art.file, String::as_str);
        if file.is_empty() {
            return None;
        }
        if file == art.file {
            return self.decode(file, Some([art.width, art.height]));
        }
        scaled(self.decode(file, None)?, art.width, art.height)
    }
    fn decode(&self, file: &str, size: Option<[u32; 2]>) -> Option<Image> {
        let root = self.root.as_ref()?;
        let path = root.join(file).canonicalize().ok()?;
        let png = path
            .extension()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("png"));
        let about = path.metadata().ok()?;
        if !path.starts_with(root) || !png || !about.is_file() || about.len() > MAX_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        // The size stands in the header, so a wrong picture is refused before it is decoded.
        let side = |at: usize| {
            let side = bytes.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_be_bytes(side))
        };
        let [width, height] = [side(16)?, side(20)?];
        if bytes.get(..8) != Some(PNG)
            || size.is_some_and(|size| size != [width, height])
            || width.max(height) > MAX_SIDE
            || u64::from(width) * u64::from(height) > MAX_PIXELS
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
            return seen.get().cloned();
        }
        let mut kept = Kept::default();
        kept.set(images, self.read(art));
        let handle = kept.get().cloned();
        self.seen.insert(art, kept);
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
        self.seen.get(&art)?.get()
    }
    /// A picture put together from others by `build`, once per `name` until one of them changes.
    pub(super) fn made(
        &mut self,
        images: &mut Assets<Image>,
        name: &'static str,
        build: impl FnOnce(&Self) -> Option<Image>,
    ) -> Option<Handle<Image>> {
        self.root.as_ref()?;
        if let Some(made) = self.made.get(name)
            && !made.old
        {
            return made.kept.get().cloned();
        }
        if let Ok(mut names) = self.names.lock() {
            names.clear();
        }
        let image = build(self);
        let made = self.made.entry(name).or_default();
        made.from = self
            .names
            .lock()
            .map(|mut names| std::mem::take(&mut *names))
            .unwrap_or_default();
        made.old = false;
        made.kept.set(images, image);
        made.kept.get().cloned()
    }
    #[cfg(any(test, feature = "live-ui"))]
    fn has_made(&self, name: &str) -> bool {
        self.made.contains_key(name)
    }
    /// The pictures of the `slot/` names that have a file, each in its own size.
    pub(super) fn slots(&mut self, images: &mut Assets<Image>) -> Vec<(String, Handle<Image>)> {
        if self.root.is_none() {
            return Vec::new();
        }
        let wanted: Vec<(String, String)> = self
            .map()
            .iter()
            .filter(|(_, file)| !file.is_empty())
            .filter_map(|(name, file)| {
                Some((name.strip_prefix(icons::SLOT)?.to_owned(), file.clone()))
            })
            .collect();
        let mut slots = Vec::new();
        for (key, file) in wanted {
            if self.slots.get(&key).is_none_or(|(shown, _)| *shown != file) {
                let image = self.decode(&file, None);
                let slot = self.slots.entry(key.clone()).or_default();
                slot.0 = file;
                slot.1.set(images, image);
            }
            if let Some(handle) = self.slots.get(&key).and_then(|(_, kept)| kept.get()) {
                slots.push((key, handle.clone()));
            }
        }
        slots
    }
    /// Draws the pictures by another map, each in the handle that it has already. A picture that
    /// was put together is made again when it is next asked for. Returns whether anything changed.
    #[cfg(any(test, feature = "live-ui"))]
    pub(super) fn change(&mut self, images: &mut Assets<Image>, map: icons::Map) -> bool {
        let before = self.map().clone();
        self.adopt(map);
        let now = self.map();
        if *now == before {
            return false;
        }
        let changed = |name: &str| before.get(name) != now.get(name);
        let arts: Vec<Art> = self
            .seen
            .keys()
            .filter(|art| changed(art.file))
            .copied()
            .collect();
        let made: Vec<&'static str> = self
            .made
            .iter()
            .filter(|(_, made)| made.from.iter().any(|name| changed(name)))
            .map(|(name, _)| *name)
            .collect();
        for art in arts {
            let image = self.read(art);
            if let Some(kept) = self.seen.get_mut(&art) {
                kept.set(images, image);
            }
        }
        for name in made {
            if let Some(made) = self.made.get_mut(name) {
                made.old = true;
            }
        }
        true
    }
    /// Uses `map`, without the files that cannot be read: their names keep what they have now.
    #[cfg(any(test, feature = "live-ui"))]
    fn adopt(&mut self, map: icons::Map) {
        let asked = match &self.edited {
            Some([asked, _]) => asked,
            None => icons::compiled(),
        };
        if self.root.is_none() || *asked == map {
            return;
        }
        let mut used = map.clone();
        for (name, file) in &mut used {
            let present = self.map().get(name).map_or("", String::as_str);
            if file == present || file.is_empty() || file == name {
                continue;
            }
            if !name.starts_with(icons::SLOT) && !icons::compiled().contains_key(name) {
                warn!("{name} is not the name of a picture that the client draws");
            }
            if self.decode(file, None).is_none() {
                warn!("Cannot draw {file} for {name}: it is absent, damaged or too large");
                *file = present.to_owned();
            }
        }
        self.edited = Some([map, used]);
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
        Some(painted(width, height, pixels))
    }
}
fn painted(width: u32, height: u32, pixels: Vec<u8>) -> Image {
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
    image
}
/// The picture in another size, each pixel taken from the nearest one.
fn scaled(image: Image, width: u32, height: u32) -> Option<Image> {
    let [w, h] = [image.width(), image.height()];
    if [w, h] == [width, height] {
        return Some(image);
    }
    let from = image.data.as_ref()?.as_chunks::<4>().0;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let at = (y * h / height) * w + x * w / width;
            pixels.extend_from_slice(from.get(at as usize)?);
        }
    }
    Some(painted(width, height, pixels))
}
