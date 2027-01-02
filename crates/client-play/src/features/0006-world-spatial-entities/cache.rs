//! Play-view lifetime assets and atlas cells. A new map window keeps both.
use super::*;
use oteryn_client_assets::world::{MANIFEST_PATH, MANIFEST_SHA256};
use oteryn_client_assets::{
    AppearanceIndex, AssetStore, CELL_RGBA_BYTES, Catalog, DrawCell, SpriteSheets,
};
use oteryn_renderer::{CellStore, PlaceError};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

struct Assets {
    index: AppearanceIndex,
    sheets: SpriteSheets,
}

/// Entries of one kind held at once. An entry is small; the store bounds the pixels.
const MAX_PRESENTATIONS: usize = 4096;

/// Finished draws and the pass that last used them.
type Drawn<K> = BTreeMap<K, (u64, Vec<Draw>)>;
/// An appearance and its phase, a count and a position.
type ItemCacheKey = ((u16, u32), u32, i32, i32, i16);

#[derive(Clone, Default)]
pub(super) struct PresentationCache {
    assets: Option<Arc<Mutex<Assets>>>,
    graphics: Option<Arc<TibiaGraphics>>,
    icon_cells: Option<HudIconCells>,
    /// The marks of NPCs from the player's own pictures, and their atlas cells.
    pub(super) npc_marks: crate::play::NpcMarks,
    /// It moves with the cells from scene to scene.
    pub(super) fog: fog::Fog,
    npc_cells: [Option<u16>; 4],
    attempted: bool,
    store: Option<CellStore>,
    /// The atlas the store began with, if it was not the builtin one.
    base: Option<Arc<AtlasImage>>,
    /// By their character, fill and outline.
    glyphs: BTreeMap<(char, [u8; 3], [u8; 3]), u16>,
    /// Every phase of a look has cells of its own, which all actors with that look share.
    outfits: Drawn<OutfitKey>,
    palette: Vec<[u8; 3]>,
    pub(super) starter_colours: bool,
    /// Without draws when there is no artwork.
    world_items: Drawn<ItemCacheKey>,
    visuals: Drawn<(u32, bool, u32, [i32; 2])>,
    /// The sprites of the item definitions seen so far.
    item_sprites: BTreeMap<u32, u16>,
    item_looks: Drawn<(u16, u32)>,
    #[cfg(bevy_shell)]
    items: Drawn<((u16, u32, u32), u32)>,
    /// The phase each item of a window shows now.
    #[cfg(bevy_shell)]
    item_phases: BTreeMap<(u16, u32, u32), u32>,
    #[cfg(any(test, feature = "test-support"))]
    counts: [usize; 2], // asset loads, stores opened
    /// Appearances a fixture without asset files declares as containers.
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub(super) fixture_containers: std::collections::BTreeSet<u16>,
    /// Generated bundles carry their own entry pins.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) graphics_pins: Option<oteryn_client_assets::tibia_graphics::GraphicsPins>,
}

impl std::fmt::Debug for PresentationCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct(tr!("PresentationCache"))
            .field("glyphs", &self.glyphs.len())
            .field("outfits", &self.outfits.len())
            .finish_non_exhaustive()
    }
}

impl PresentationCache {
    /// The cells of the session. They start anew only for a world with an atlas of its own.
    pub(super) fn open(&mut self, world: &World) -> &mut CellStore {
        let same = match (&self.base, world.own_atlas()) {
            (Some(base), Some(own)) => Arc::ptr_eq(base, own),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.store = None;
            self.base = world.own_atlas().cloned();
            self.glyphs.clear();
            self.outfits.clear();
            self.visuals.clear();
            self.item_looks.clear();
            self.fog.clear();
            self.icon_cells = None;
            self.npc_cells = [None; 4];
            #[cfg(bevy_shell)]
            {
                self.items.clear();
                self.item_phases.clear();
            }
            self.world_items.clear();
        }
        #[cfg(any(test, feature = "test-support"))]
        if self.store.is_none() {
            self.counts[1] += 1;
        }
        self.store
            .get_or_insert_with(|| CellStore::new(world.atlas()))
    }

    pub(super) fn atlas(&self) -> Option<&AtlasImage> {
        self.store.as_ref().map(CellStore::atlas)
    }

    #[cfg(any(test, bevy_shell))]
    pub(super) fn revision(&self) -> u64 {
        self.store.as_ref().map_or(0, CellStore::revision)
    }

    #[cfg(bevy_shell)]
    pub(super) fn changed_since(&self, seen: u64) -> impl Iterator<Item = u16> {
        self.store
            .iter()
            .flat_map(move |store| store.changed_since(seen))
    }

    #[cfg(bevy_shell)]
    pub(super) fn revision_of(&self, draws: &[Draw]) -> u64 {
        self.store.as_ref().map_or(0, |store| {
            store.revision_of(draws.iter().map(|draw| draw.cell))
        })
    }

    pub(super) fn undo_world(&mut self) {
        if let Some(store) = &mut self.store {
            store.undo_world();
        }
    }

    /// Drops the entries whose cells the store gave to other sprites.
    pub(super) fn forget_evicted(&mut self) {
        let gone: BTreeSet<_> = match &mut self.store {
            Some(store) => store.take_evicted().into_iter().collect(),
            None => return,
        };
        if gone.is_empty() {
            return;
        }
        self.glyphs.retain(|_, cell| !gone.contains(cell));
        forget(&mut self.outfits, &gone);
        forget(&mut self.world_items, &gone);
        forget(&mut self.visuals, &gone);
        forget(&mut self.item_looks, &gone);
        self.fog.forget_cells(&gone);
        #[cfg(bevy_shell)]
        forget(&mut self.items, &gone);
    }

    /// Gives the remembered scenery around the player its cells. Without room for all of it there
    /// is only mist.
    pub(super) fn draw_fog(&mut self, around: fog::Around) {
        if self.fog.follows(&around) {
            if let Some(store) = &mut self.store {
                for draw in self.fog.drawn().iter() {
                    store.touch(draw.cell);
                }
            }
            return;
        }
        let Some(assets) = self.assets.clone() else {
            return;
        };
        let cells = self.fog.around(&around);
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let draws = self.place(&mut assets.sheets, &cells).unwrap_or_default();
        self.fog.show(around, draws);
    }

    /// The draws of some sprite cells, decoding only the sprites that have no cell yet.
    fn place(
        &mut self,
        sheets: &mut SpriteSheets,
        cells: &[DrawCell],
    ) -> Result<Vec<Draw>, PlaceError> {
        let store = self.store.as_mut().ok_or(PlaceError::Full)?;
        let slots = store.place(cells, |(sprite, x, y)| sheets.cell_rgba(sprite, x, y).ok());
        self.forget_evicted();
        Ok(cells
            .iter()
            .zip(slots?)
            .map(|(from, cell)| Draw {
                cell,
                offset: [from.offset_x, from.offset_y],
            })
            .collect())
    }

    pub(super) fn begin(&mut self, world: &World, root: Option<PathBuf>) {
        self.open(world);
        self.load(root);
        if self.icon_cells.is_none() {
            self.icon_cells = self.append_icons();
        }
        for index in 0..self.npc_cells.len() {
            if self.npc_cells[index].is_none()
                && let Some(mark) = self.npc_marks[index].take()
            {
                self.npc_cells[index] = self.append_kept(&mark);
                self.npc_marks[index] = Some(mark);
            }
        }
    }

    /// Reads the asset files once.
    pub(super) fn load(&mut self, root: Option<PathBuf>) {
        if !self.attempted {
            self.attempted = true;
            #[cfg(bevy_shell)]
            if self.npc_marks.iter().all(Option::is_none) {
                self.npc_marks = crate::play::npc_marks();
            }
            #[cfg(not(any(test, feature = "test-support")))]
            let pins = oteryn_client_assets::tibia_graphics::GraphicsPins::default();
            #[cfg(any(test, feature = "test-support"))]
            let pins = self.graphics_pins.clone().unwrap_or_default();
            self.graphics = root.as_ref().and_then(|root| {
                TibiaGraphics::load_pinned(&root.join("content/assets/files"), &pins)
                    .ok()
                    .map(Arc::new)
            });
            if self.graphics.is_none() {
                self.graphics = own_graphics(&pins);
            }
            self.assets = root.and_then(|root| {
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.counts[0] += 1;
                }
                let store = AssetStore::open_pinned(
                    &root.join("content/assets/files"),
                    &root.join(MANIFEST_PATH),
                    MANIFEST_SHA256,
                )
                .ok()?;
                let catalog = Catalog::load(&store).ok()?;
                let index = AppearanceIndex::load(&store, &catalog).ok()?;
                Some(Arc::new(Mutex::new(Assets {
                    index,
                    sheets: SpriteSheets::new(store, catalog),
                })))
            });
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    fn count(&self) -> usize {
        self.store.as_ref().map_or(0, CellStore::cells)
    }

    /// The pixels of some draws, one cell after another.
    #[cfg(any(test, feature = "test-support"))]
    fn pixels(&self, draws: &[Draw]) -> Vec<u8> {
        let Some(store) = &self.store else {
            return Vec::new();
        };
        draws
            .iter()
            .flat_map(|draw| store.pixels(draw.cell))
            .collect()
    }

    fn append(&mut self, pixels: &[u8]) -> Option<u16> {
        let cell = self.store.as_mut()?.append(pixels);
        self.forget_evicted();
        cell
    }

    /// A cell for as long as the store lives.
    fn append_kept(&mut self, pixels: &[u8]) -> Option<u16> {
        let cell = self.append(pixels)?;
        self.store.as_mut()?.keep(cell);
        Some(cell)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn outfit(
        &mut self,
        look: Option<&oteryn_session::Look>,
        direction: u32,
    ) -> Vec<Draw> {
        self.animated_outfit(look, direction, (0, None), 0)
    }

    pub(super) fn animated_outfit(
        &mut self,
        look: Option<&oteryn_session::Look>,
        direction: u32,
        (elapsed_ms, foot): (u64, Option<u32>),
        mount: u32,
    ) -> Vec<Draw> {
        if matches!(look, Some(oteryn_session::Look::EmptyOutfit)) {
            return Vec::new();
        }
        let Some(oteryn_session::Look::Outfit {
            look_type,
            colours,
            addons,
        }) = look
        else {
            return marker();
        };
        let moving = foot.is_some();
        let (phase, mount_phase) = self.assets.as_ref().map_or((0, 0), |assets| {
            let assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
            (
                assets
                    .index
                    .outfit_preview(*look_type, moving)
                    .map_or(0, |a| outfit_phase(a.phases, &a.phase_ms, elapsed_ms, foot)),
                assets
                    .index
                    .outfit_preview(mount, moving)
                    .map_or(0, |a| outfit_phase(a.phases, &a.phase_ms, elapsed_ms, foot)),
            )
        });
        let style = (*look_type, direction, *colours, *addons, mount);
        let key = (style, (phase, mount_phase, moving));
        if let Some(draws) = drawn(&mut self.outfits, &mut self.store, &key) {
            return draws;
        }
        let resolved = self.assets.as_ref().and_then(|assets| {
            let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
            let colours = match colours.map(|index| self.palette.get(usize::from(index)).copied()) {
                [Some(head), Some(body), Some(legs), Some(feet)] => Some([head, body, legs, feet]),
                _ => None,
            };
            // A mount without artwork is left out; its rider is drawn on foot.
            let mount_cells = (mount != 0)
                .then(|| {
                    outfit_cells(
                        &mut assets,
                        mount,
                        direction,
                        0,
                        None,
                        (mount_phase, moving, false),
                    )
                })
                .flatten();
            let mounted = mount_cells.is_some();
            let mut cells = mount_cells.unwrap_or_default();
            let mut rider = outfit_cells(
                &mut assets,
                *look_type,
                direction,
                *addons,
                colours,
                (phase, moving, mounted),
            )?;
            if mounted {
                // The displacement of the mount moves both and replaces the one of the rider.
                let displacement = |look_type| {
                    assets
                        .index
                        .outfit_preview(look_type, moving)
                        .map_or([0; 2], |outfit| {
                            [outfit.displacement_x as i32, outfit.displacement_y as i32]
                        })
                };
                let [mount, own] = [displacement(mount), displacement(*look_type)];
                for (at, _) in &mut cells {
                    *at = [at[0] - mount[0], at[1] - mount[1]];
                }
                for (at, _) in &mut rider {
                    *at = [at[0] + own[0] - mount[0], at[1] + own[1] - mount[1]];
                }
            }
            cells.extend(rider);
            Some(cells)
        });
        let Some(cells) = resolved else {
            remember(&mut self.outfits, &self.store, key, marker());
            return marker();
        };
        // Room for all of them first: a cell of this frame must not make way for the next one.
        let room = self
            .store
            .as_mut()
            .is_some_and(|store| store.make_room(cells.len()));
        self.forget_evicted();
        let draws = cells
            .into_iter()
            .filter(|_| room)
            .map(|(offset, rgba)| self.append(&rgba).map(|cell| Draw { cell, offset }))
            .collect::<Option<Vec<_>>>()
            .filter(|_| room);
        let Some(draws) = draws else {
            return marker();
        };
        remember(&mut self.outfits, &self.store, key, draws.clone());
        draws
    }

    pub(super) fn world_item(
        &mut self,
        appearance: std::num::NonZeroU16,
        position: oteryn_session::ActorPosition,
        count: u32,
        clock_ms: u64,
    ) -> Option<Vec<Draw>> {
        let phase = self.item_phase(appearance.get(), clock_ms);
        let key = (
            (appearance.get(), phase),
            count,
            position.x,
            position.y,
            position.floor,
        );
        if let Some(draws) = drawn(&mut self.world_items, &mut self.store, &key) {
            return (!draws.is_empty()).then_some(draws);
        }
        let draws = self.resolve_world_item(appearance, position, count, phase);
        // Without room it is tried again; without artwork it is not.
        if draws != Err(PlaceError::Full) {
            let known = draws.clone().unwrap_or_default();
            remember(&mut self.world_items, &self.store, key, known);
        }
        draws.ok()
    }

    fn resolve_world_item(
        &mut self,
        appearance: std::num::NonZeroU16,
        position: oteryn_session::ActorPosition,
        count: u32,
        phase: u32,
    ) -> Result<Vec<Draw>, PlaceError> {
        let assets = self.assets.clone().ok_or(PlaceError::Unreadable)?;
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let Assets { index, sheets } = &mut *assets;
        let mut placement =
            oteryn_client_assets::Placement::at(position.x, position.y, i32::from(position.floor));
        placement.count = count;
        let id = u32::from(appearance.get());
        let entry = index
            .resolve_phase(sheets, id, placement, phase)
            .map_err(|_| PlaceError::Unreadable)?;
        if entry.cells.is_empty() {
            return Err(PlaceError::Unreadable);
        }
        self.place(sheets, &entry.cells)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn name(&mut self, name: &str, health: u8) -> NameLabel {
        self.actor_name(name, false, health, false)
    }
    /// The name of a fiendish creature has a golden outline.
    pub(super) fn actor_name(
        &mut self,
        name: &str,
        covered: bool,
        health: u8,
        fiendish: bool,
    ) -> NameLabel {
        let colour = if covered {
            [96, 96, 96]
        } else {
            match health {
                93.. => [0, 188, 0],
                61..=92 => [80, 161, 80],
                31..=60 => [161, 161, 0],
                9..=30 => [191, 10, 10],
                4..=8 => [145, 15, 15],
                _ => [133, 12, 12],
            }
        };
        let outline = if fiendish { [0xee, 0x84, 0x13] } else { [0; 3] };
        self.text(name, colour, outline)
    }
    pub(super) fn text(&mut self, text: &str, colour: [u8; 3], outline: [u8; 3]) -> NameLabel {
        let graphics = self.graphics.clone();
        let mut label = NameLabel::default();
        for character in text.chars() {
            let glyph = graphics
                .as_deref()
                .and_then(|graphics| graphics.font().glyph(character));
            let known = self.glyphs.get(&(character, colour, outline)).copied();
            let cell = if let Some(cell) = known {
                if let Some(store) = &mut self.store {
                    store.touch(cell);
                }
                cell
            } else {
                let pixels = glyph.map_or_else(
                    || {
                        let mut pixels = oteryn_renderer::name_text::glyph_rgba(character);
                        for pixel in pixels.as_chunks_mut::<4>().0 {
                            if pixel[3] == 255 {
                                pixel[..3].copy_from_slice(&colour);
                            }
                        }
                        pixels
                    },
                    |glyph| glyph_cell(glyph, colour, outline),
                );
                let Some(cell) = self.append(&pixels) else {
                    break;
                };
                self.glyphs.insert((character, colour, outline), cell);
                cell
            };
            label.push(cell, glyph);
        }
        label
    }

    /// Asset loads, opened stores and texture sizes.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn counts(&self) -> [usize; 3] {
        let [loads, stores] = self.counts;
        let layouts = self.store.as_ref().map_or(0, CellStore::layouts);
        [loads, stores, layouts]
    }
}

fn marker() -> Vec<Draw> {
    vec![Draw {
        cell: MARKER_CELL,
        offset: [0, 0],
    }]
}

/// Known draws, noted as used in this pass.
fn drawn<K: Ord>(
    entries: &mut Drawn<K>,
    store: &mut Option<CellStore>,
    key: &K,
) -> Option<Vec<Draw>> {
    let (used, draws) = entries.get_mut(key)?;
    if let Some(store) = store {
        *used = store.pass();
        for draw in draws.iter() {
            store.touch(draw.cell);
        }
    }
    Some(draws.clone())
}

/// Notes new draws. When there are too many, the half that was used least recently goes; what
/// is still on the screen is only looked up again.
fn remember<K: Ord>(entries: &mut Drawn<K>, store: &Option<CellStore>, key: K, draws: Vec<Draw>) {
    if entries.len() >= MAX_PRESENTATIONS {
        let mut stamps: Vec<_> = entries.values().map(|(used, _)| *used).collect();
        stamps.sort_unstable();
        let middle = stamps[stamps.len() / 2];
        entries.retain(|_, (used, _)| *used > middle);
    }
    let pass = store.as_ref().map_or(0, CellStore::pass);
    entries.insert(key, (pass, draws));
}

fn forget<K: Ord>(entries: &mut Drawn<K>, gone: &BTreeSet<u16>) {
    entries.retain(|_, (_, draws)| !draws.iter().any(|draw| gone.contains(&draw.cell)));
}

include!("cache_graphics.rs");
include!("cache_visuals.rs");
include!("cache_outfits.rs");

#[cfg(any(test, feature = "test-support"))]
mod outfit_tests {
    use super::*;
    const LOOK: oteryn_session::Look = oteryn_session::Look::Outfit {
        look_type: 128,
        colours: [0; 4],
        addons: 0,
    };

    /// Every step of a walk keeps its cells, so only the first cycle writes into the atlas.
    #[test]
    fn a_second_walk_cycle_changes_no_cell() -> Result<(), BatchError> {
        let mut cache = with_artwork()?;
        let mut steps = Vec::new();
        for foot in 1..=8 {
            let draws = cache.animated_outfit(Some(&LOOK), 2, (0, Some(foot)), 0);
            assert!(draws.iter().any(|draw| draw.cell > MARKER_CELL));
            steps.push((cache.pixels(&draws), draws));
        }
        assert!(steps[0].0 != steps[3].0, "the legs move");
        let (cells, revision) = (cache.count(), cache.revision());
        for step in 0..400_u32 {
            let gait = (u64::from(step) * 50, Some(step % 8 + 1));
            let draws = cache.animated_outfit(Some(&LOOK), 2, gait, 0);
            let (pixels, first) = &steps[step as usize % 8];
            assert_eq!(&draws, first);
            assert!(&cache.pixels(&draws) == pixels);
        }
        assert_eq!((cache.count(), cache.revision()), (cells, revision));
        Ok(())
    }

    /// Two actors of one look in different steps do not disturb each other, and in the same step
    /// they are the same cells.
    #[test]
    fn actors_of_one_look_share_their_cells() -> Result<(), BatchError> {
        let mut cache = with_artwork()?;
        let first = cache.animated_outfit(Some(&LOOK), 2, (0, Some(1)), 0);
        let pixels = cache.pixels(&first);
        let ahead = cache.animated_outfit(Some(&LOOK), 2, (0, Some(4)), 0);
        assert!(cache.pixels(&ahead) != pixels);
        assert!(cache.pixels(&first) == pixels);
        let (cells, revision) = (cache.count(), cache.revision());
        let second = cache.animated_outfit(Some(&LOOK), 2, (0, Some(1)), 0);
        assert_eq!(second, first);
        assert_eq!((cache.count(), cache.revision()), (cells, revision));
        Ok(())
    }

    /// A mount without artwork is left out; its rider stays visible.
    #[test]
    fn an_unknown_mount_leaves_the_rider_visible() -> Result<(), BatchError> {
        let mut cache = PresentationCache::default();
        let world = World::builtin()?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        cache.begin(&world, Some(root));
        let look = oteryn_session::Look::Outfit {
            look_type: 128,
            colours: [0; 4],
            addons: 0,
        };
        let mut drawn = |mount| {
            let draws = cache.animated_outfit(Some(&look), 2, (0, None), mount);
            let places: Vec<_> = draws.iter().map(|draw| draw.offset).collect();
            (places, cache.pixels(&draws))
        };
        let on_foot = drawn(0);
        assert!(on_foot == drawn(u32::MAX), "the rider is drawn on foot");
        Ok(())
    }
    #[test]
    fn spatial_outfit_cache_composes_colours_addons_and_reuses_exact_looks()
    -> Result<(), BatchError> {
        let mut cache = PresentationCache::default();
        let world = World::builtin()?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        cache.begin(&world, Some(root));
        cache.set_palette(&[[255, 0, 0], [0, 0, 255]]);
        let look = |colours, addons| oteryn_session::Look::Outfit {
            look_type: 128,
            colours,
            addons,
        };
        let plain = cache.outfit(Some(&look([0; 4], 0)), 2);
        let coloured = cache.outfit(Some(&look([1; 4], 0)), 2);
        assert_ne!(
            plain[0].cell, coloured[0].cell,
            "colours need distinct atlas cells"
        );
        assert!(
            cache.pixels(&plain) != cache.pixels(&coloured),
            "outfit pixels must use the selected palette colours"
        );
        let added = cache.outfit(Some(&look([1; 4], 3)), 2);
        assert!(
            added.len() > coloured.len(),
            "selected addons must be drawn"
        );
        let count = cache.count();
        let repeated = cache.outfit(Some(&look([1; 4], 3)), 2);
        assert_eq!(repeated[0].cell, added[0].cell);
        assert_eq!(cache.count(), count);
        assert!(
            cache
                .outfit(Some(&oteryn_session::Look::EmptyOutfit), 2)
                .is_empty()
        );
        Ok(())
    }

    fn with_artwork() -> Result<PresentationCache, BatchError> {
        let mut cache = PresentationCache::default();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        cache.begin(&World::builtin()?, Some(root));
        Ok(cache)
    }

    /// The lit torch of `decay_to.lua`.
    const LIT_TORCH: u16 = 2921;

    /// `Creature::draw`: effect 13 without its first and last phase, 75 ms for each.
    #[test]
    fn an_invisible_actor_shimmers_without_an_end() -> Result<(), BatchError> {
        let mut cache = with_artwork()?;
        let look = oteryn_session::Look::EmptyOutfit;
        let mut cells = |clock: u64| -> Option<Vec<u16>> {
            let draws = cache.disguise(Some(&look), clock)?;
            Some(draws.iter().map(|draw| draw.cell).collect())
        };
        let first = cells(0).ok_or(BatchError::InvalidView)?;
        assert!(!first.is_empty());
        assert_eq!(cells(74), Some(first.clone()));
        assert_ne!(cells(75), Some(first.clone()));
        let again = (2..40).find(|phase| cells(phase * 75).as_ref() == Some(&first));
        assert!(again.is_some(), "the shimmer starts over");
        Ok(())
    }

    /// The look of an actor names the definition of the item; its sprite comes from the world.
    #[test]
    fn an_actor_disguised_as_an_item_looks_like_that_item() -> Result<(), BatchError> {
        let mut cache = with_artwork()?;
        let look = oteryn_session::Look::Item { definition_ref: 42 };
        assert!(cache.disguise(Some(&look), 0).is_none(), "not seen yet");
        cache.note_item(42, 39529);
        let draws = cache
            .disguise(Some(&look), 0)
            .ok_or(BatchError::InvalidView)?;
        assert!(!draws.is_empty() && draws.iter().all(|draw| draw.cell > MARKER_CELL));
        Ok(())
    }

    /// An object whose animation runs a counted number of times shows its last phase.
    #[test]
    fn a_counted_animation_rests_on_its_last_phase() -> Result<(), BatchError> {
        const COUNTED: u16 = 4010;
        let mut cache = with_artwork()?;
        let at = oteryn_session::ActorPosition {
            x: 0,
            y: 0,
            floor: 7,
        };
        let id = std::num::NonZeroU16::new(COUNTED).ok_or(BatchError::InvalidView)?;
        let draws = cache
            .world_item(id, at, 1, 0)
            .ok_or(BatchError::InvalidView)?;
        let shown = cache.pixels(&draws);
        let assets = cache.assets.clone().ok_or(BatchError::InvalidView)?;
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let Assets { index, sheets } = &mut *assets;
        let phases = index
            .get(u32::from(COUNTED))
            .ok_or(BatchError::InvalidView)?
            .phases;
        assert!(phases > 1);
        let last = index
            .resolve_phase(
                sheets,
                u32::from(COUNTED),
                oteryn_client_assets::Placement::at(0, 0, 7),
                phases - 1,
            )
            .map_err(|_| BatchError::InvalidView)?;
        let expected: Vec<_> = last
            .cells
            .iter()
            .filter_map(|cell| {
                sheets
                    .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)
                    .ok()
            })
            .flatten()
            .collect();
        assert!(shown == expected);
        Ok(())
    }

    /// What lies on the ground burns on: its picture follows the clock.
    #[test]
    fn a_dropped_torch_burns() -> Result<(), BatchError> {
        let mut cache = with_artwork()?;
        let torch = std::num::NonZeroU16::new(LIT_TORCH).ok_or(BatchError::InvalidView)?;
        let at = oteryn_session::ActorPosition {
            x: 0,
            y: 0,
            floor: 7,
        };
        let mut pictures = std::collections::BTreeSet::new();
        for clock_ms in (0..2_000).step_by(20) {
            let draws = cache
                .world_item(torch, at, 1, clock_ms)
                .ok_or(BatchError::InvalidView)?;
            pictures.insert(draws.iter().map(|draw| draw.cell).collect::<Vec<_>>());
        }
        assert!(pictures.len() > 1, "{pictures:?}");
        Ok(())
    }

    /// Every item a character can carry moves in a slot or a container window as its data says,
    /// the lit torch among them.
    #[cfg(bevy_shell)]
    #[test]
    fn every_animated_item_moves_in_a_window() -> Result<(), BatchError> {
        let mut cache = with_artwork()?;
        let assets = cache.assets.clone().ok_or(BatchError::InvalidView)?;
        let (mut animated, mut still) = (Vec::new(), Vec::new());
        for id in 100..=u16::MAX {
            // The moments at which the item shows another sprite than at first.
            let changes: Vec<u64> = {
                let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
                let Assets { index, sheets } = &mut *assets;
                let Some(item) = index.get(u32::from(id)).filter(|item| item.pickupable) else {
                    continue;
                };
                let mut cells = |clock_ms| {
                    let phase = item.looped_phase(clock_ms);
                    let at = oteryn_client_assets::Placement::at(0, 0, 0);
                    let entry = index.resolve_phase(sheets, u32::from(id), at, phase);
                    entry.ok().map(|entry| {
                        let cells = entry.cells.iter();
                        cells
                            .filter_map(|cell| {
                                sheets
                                    .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)
                                    .ok()
                            })
                            .collect::<Vec<_>>()
                    })
                };
                let mut clock_ms = 0;
                let starts = item.phase_ms.iter().map(|ms| {
                    clock_ms += u64::from(*ms);
                    clock_ms - u64::from(*ms)
                });
                let first = cells(0);
                starts.filter(|start| cells(*start) != first).collect()
            };
            let Some(change) = changes.first() else {
                continue;
            };
            let key = (id, 1, 0);
            let mut picture = |clock_ms| {
                if let Some(store) = &mut cache.store {
                    store.begin_pass();
                }
                cache.prepare_item(key, clock_ms);
                cache.item(key).map(|draws| cache.pixels(draws))
            };
            let first = picture(0);
            if first.is_none() || first == picture(*change) {
                still.push(id);
            }
            animated.push(id);
        }
        assert!(
            animated.contains(&LIT_TORCH) && still.is_empty(),
            "{still:?}"
        );
        Ok(())
    }

    /// The mount's displacement moves both and stands in for the one of the rider.
    #[test]
    fn a_mounted_rider_follows_the_displacement_of_the_mount() -> Result<(), BatchError> {
        let mut cache = with_artwork()?;
        let assets = cache.assets.clone().ok_or(BatchError::InvalidView)?;
        let displacement = |look_type| {
            let assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
            assets
                .index
                .outfit_preview(look_type, false)
                .map(|look| [look.displacement_x as i32, look.displacement_y as i32])
        };
        let rider = 128;
        let own = displacement(rider).ok_or(BatchError::InvalidView)?;
        let mount = (368..=700)
            .find(|id| displacement(*id).is_some_and(|mount| mount != own))
            .ok_or(BatchError::InvalidView)?;
        let shift = displacement(mount).ok_or(BatchError::InvalidView)?;
        let look = oteryn_session::Look::Outfit {
            look_type: rider,
            colours: [0; 4],
            addons: 0,
        };
        let draws = cache.animated_outfit(Some(&look), 2, (0, None), mount);
        let on_grid = |draw: Option<&Draw>, times: i32| {
            draw.is_some_and(|draw| {
                [0, 1].map(|axis| (draw.offset[axis] + times * shift[axis]) % 32) == [0; 2]
            })
        };
        assert!(on_grid(draws.first(), 2), "the mount: {draws:?}, {shift:?}");
        assert!(on_grid(draws.last(), 1), "the rider: {draws:?}, {shift:?}");
        assert_eq!(cache.displacements(Some(&look), mount), [own, shift]);
        Ok(())
    }
}

#[cfg(bevy_shell)]
include!("cache_items.rs");
