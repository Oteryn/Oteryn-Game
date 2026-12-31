//! Play-view lifetime assets and atlas cells. Recentring does not reload or repack them.
use super::*;
use oteryn_client_assets::world::{MANIFEST_PATH, MANIFEST_SHA256};
use oteryn_client_assets::{AppearanceIndex, AssetStore, CELL_RGBA_BYTES, Catalog, SpriteSheets};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

struct Assets {
    index: AppearanceIndex,
    sheets: SpriteSheets,
}

/// Outfits and world items held at once.
const MAX_PRESENTATIONS: usize = 1024;

type ItemCacheKey = (u16, u32, i32, i32, i16);
type ItemDrawCache = BTreeMap<ItemCacheKey, Option<Vec<Draw>>>;

#[derive(Clone, Default)]
pub(super) struct PresentationCache {
    assets: Option<Arc<Mutex<Assets>>>,
    graphics: Option<Arc<TibiaGraphics>>,
    icon_cells: Option<HudIconCells>,
    /// The mark of an NPC from the player's own pictures, and its atlas cell.
    pub(super) npc_mark: Option<Vec<u8>>,
    npc_cell: Option<u16>,
    attempted: bool,
    pixels: Vec<u8>,
    /// By their character, fill and outline.
    glyphs: BTreeMap<(char, [u8; 3], [u8; 3]), u16>,
    outfits: BTreeMap<OutfitKey, OutfitFrame>,
    outfit_free: Vec<u16>,
    palette: Vec<[u8; 3]>,
    pub(super) starter_colours: bool,
    world_items: ItemDrawCache,
    image: Option<Arc<AtlasImage>>,
    visuals: BTreeMap<(u32, bool, u32, [i32; 2]), Vec<Draw>>,
    /// The sprites of the item definitions seen so far.
    item_sprites: BTreeMap<u32, u16>,
    item_looks: BTreeMap<(u16, u32), Vec<Draw>>,
    packed_cells: usize,
    #[cfg(bevy_shell)]
    items: BTreeMap<(u16, u32, u32), Vec<Draw>>,
    #[cfg(any(test, feature = "test-support"))]
    counts: [usize; 3], // asset loads, base unpacks, atlas packs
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
    /// Map changes invalidate slots, but retain the verified index and decoded sheets.
    pub(super) fn reset_atlas(&mut self) {
        self.pixels.clear();
        self.glyphs.clear();
        self.outfits.clear();
        self.outfit_free.clear();
        self.visuals.clear();
        self.item_looks.clear();
        self.icon_cells = None;
        self.npc_cell = None;
        #[cfg(bevy_shell)]
        self.items.clear();
        self.world_items.clear();
        self.image = None;
        self.packed_cells = 0;
    }

    /// Items of tiles left behind stay cached, so the owner starts afresh at half the budget.
    pub(super) fn crowded(&self) -> bool {
        self.outfits.len() + self.world_items.len() >= MAX_PRESENTATIONS / 2
            || self.count() >= oteryn_renderer::world::MAX_CELLS / 2
    }

    pub(super) fn begin(&mut self, base: &AtlasImage, root: Option<PathBuf>) {
        if self.pixels.is_empty() {
            self.pixels = unpack(base);
            #[cfg(any(test, feature = "test-support"))]
            {
                self.counts[1] += 1;
            }
        }
        if !self.attempted {
            self.attempted = true;
            if self.npc_mark.is_none() {
                self.npc_mark = crate::play::npc_mark();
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
        if self.icon_cells.is_none() {
            self.icon_cells = self.append_icons();
        }
        if self.npc_cell.is_none()
            && let Some(mark) = self.npc_mark.take()
        {
            self.npc_cell = self.append(&mark);
            self.npc_mark = Some(mark);
        }
    }

    fn count(&self) -> usize {
        self.pixels.len() / (32 * 32 * 4)
    }

    fn append(&mut self, pixels: &[u8]) -> Option<u16> {
        let count = self.count();
        if count >= oteryn_renderer::world::MAX_CELLS {
            return None;
        }
        self.pixels.extend_from_slice(pixels);
        Some(count as u16)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn outfit(
        &mut self,
        look: Option<&oteryn_session::Look>,
        direction: u32,
    ) -> Vec<Draw> {
        self.animated_outfit(look, direction, (0, None), 0, None)
    }

    pub(super) fn animated_outfit(
        &mut self,
        look: Option<&oteryn_session::Look>,
        direction: u32,
        (elapsed_ms, foot): (u64, Option<u32>),
        mount: u32,
        actor: Option<oteryn_session::EntityRef>,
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
        let key = actor.map_or((None, Some(style)), |actor| (Some(actor), None));
        let stamp = (phase, mount_phase, moving);
        if let Some(frame) = self.outfits.get(&key)
            && frame.stamp == stamp
            && frame.style == style
        {
            return frame.draws.clone();
        }
        // Animation reuses this style's atlas cells rather than retaining every
        // phase of every visible outfit for the lifetime of the connection.
        if self.outfits.len() + self.world_items.len() >= MAX_PRESENTATIONS
            && !self.outfits.contains_key(&key)
        {
            return marker();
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
        let (mut slots, retired) = self.outfits.remove(&key).map_or_else(
            || (Vec::new(), Vec::new()),
            |frame| {
                if frame.style == style {
                    (frame.cells, Vec::new())
                } else {
                    (Vec::new(), frame.cells)
                }
            },
        );
        let draws = resolved
            .and_then(|cells| {
                if self.count()
                    + cells
                        .len()
                        .saturating_sub(slots.len() + self.outfit_free.len())
                    > oteryn_renderer::world::MAX_CELLS
                {
                    return None;
                }
                cells
                    .into_iter()
                    .enumerate()
                    .map(|(index, (offset, rgba))| {
                        let cell = if let Some(cell) = slots.get(index).copied() {
                            let at = usize::from(cell) * CELL_RGBA_BYTES;
                            self.pixels[at..at + CELL_RGBA_BYTES].copy_from_slice(&rgba);
                            self.image = None;
                            cell
                        } else {
                            let cell = if let Some(cell) = self.outfit_free.pop() {
                                let at = usize::from(cell) * CELL_RGBA_BYTES;
                                self.pixels[at..at + CELL_RGBA_BYTES].copy_from_slice(&rgba);
                                self.image = None;
                                cell
                            } else {
                                self.append(&rgba)?
                            };
                            slots.push(cell);
                            cell
                        };
                        Some(Draw { cell, offset })
                    })
                    .collect()
            })
            .unwrap_or_else(marker);
        self.outfit_free.extend(retired);
        self.outfits.insert(
            key,
            OutfitFrame {
                style,
                stamp,
                cells: slots,
                draws: draws.clone(),
            },
        );
        draws
    }

    pub(super) fn world_item(
        &mut self,
        appearance: std::num::NonZeroU16,
        position: oteryn_session::ActorPosition,
        count: u32,
    ) -> Option<Vec<Draw>> {
        let key = (
            appearance.get(),
            count,
            position.x,
            position.y,
            position.floor,
        );
        if let Some(draws) = self.world_items.get(&key) {
            return draws.clone();
        }
        // Same presentation-cache budget as outfits; this never hides a target.
        if self.outfits.len() + self.world_items.len() >= MAX_PRESENTATIONS {
            return None;
        }
        let resolved = self.assets.as_ref().and_then(|assets| {
            let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
            let Assets { index, sheets } = &mut *assets;
            let mut placement = oteryn_client_assets::Placement::at(
                position.x,
                position.y,
                i32::from(position.floor),
            );
            placement.count = count;
            let id = u32::from(appearance.get());
            let phase = index.get(id)?.looped_phase(0);
            let entry = index.resolve_phase(sheets, id, placement, phase).ok()?;
            if entry.cells.is_empty() {
                return None;
            }
            entry
                .cells
                .iter()
                .map(|cell| {
                    sheets
                        .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)
                        .ok()
                        .map(|rgba| ([cell.offset_x, cell.offset_y], rgba))
                })
                .collect::<Option<Vec<_>>>()
        });
        let draws = resolved.and_then(|cells| {
            if self.count() + cells.len() > oteryn_renderer::world::MAX_CELLS {
                return None;
            }
            cells
                .into_iter()
                .map(|(offset, rgba)| self.append(&rgba).map(|cell| Draw { cell, offset }))
                .collect()
        });
        self.world_items.insert(key, draws.clone());
        draws
    }

    pub(super) fn retain_outfit_actors(&mut self, entries: &[oteryn_session::VisibleAppearance]) {
        let free = &mut self.outfit_free;
        self.outfits.retain(|(actor, _), frame| {
            let retained =
                actor.is_none_or(|actor| entries.iter().any(|entry| entry.entity.entity == actor));
            if !retained {
                free.extend_from_slice(&frame.cells);
            }
            retained
        });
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
            let cell = if let Some(cell) = self.glyphs.get(&(character, colour, outline)) {
                *cell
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

    pub(super) fn image(&mut self) -> Result<Arc<AtlasImage>, BatchError> {
        let count = self.count();
        if self.image.is_none() || self.packed_cells != count {
            self.image = Some(Arc::new(oteryn_renderer::world::atlas_from_cells(
                self.pixels.clone(),
                count,
            )?));
            self.packed_cells = count;
            #[cfg(any(test, feature = "test-support"))]
            {
                self.counts[2] += 1;
            }
        }
        self.image.clone().ok_or(BatchError::InvalidAtlas)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn counts(&self) -> [usize; 3] {
        self.counts
    }
}

fn marker() -> Vec<Draw> {
    vec![Draw {
        cell: MARKER_CELL,
        offset: [0, 0],
    }]
}

fn unpack(atlas: &AtlasImage) -> Vec<u8> {
    let px = atlas.cell_px() as usize;
    let columns = atlas.width() as usize / px;
    let mut cells = Vec::new();
    for index in 0..atlas.cell_count() as usize {
        for y in 0..px {
            let at =
                (((index / columns) * px + y) * atlas.width() as usize + index % columns * px) * 4;
            cells.extend_from_slice(&atlas.rgba()[at..at + px * 4]);
        }
    }
    cells
}

include!("cache_graphics.rs");
include!("cache_visuals.rs");
include!("cache_outfits.rs");

#[cfg(any(test, feature = "test-support"))]
mod outfit_tests {
    use super::*;
    #[test]
    fn actor_motion_same_outfit_keeps_independent_pixels_and_recycles_frame_cells()
    -> Result<(), BatchError> {
        fn pixels(cache: &PresentationCache, draws: &[Draw]) -> Vec<u8> {
            draws
                .iter()
                .flat_map(|draw| {
                    let at = usize::from(draw.cell) * CELL_RGBA_BYTES;
                    cache.pixels[at..at + CELL_RGBA_BYTES].iter().copied()
                })
                .collect()
        }
        let mut cache = PresentationCache::default();
        let world = World::builtin()?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        cache.begin(world.atlas(), Some(root));
        let look = oteryn_session::Look::Outfit {
            look_type: 128,
            colours: [0; 4],
            addons: 0,
        };
        let actor = |tag| oteryn_session::EntityRef {
            identity: [tag; 16],
            generation: 1,
        };
        let fast = cache.animated_outfit(Some(&look), 2, (100, Some(1)), 0, Some(actor(1)));
        let fast_pixels = pixels(&cache, &fast);
        let slow = cache.animated_outfit(Some(&look), 2, (100, Some(4)), 0, Some(actor(2)));
        assert_eq!(pixels(&cache, &fast), fast_pixels);
        assert_ne!(pixels(&cache, &slow), fast_pixels);
        for foot in 1..=8 {
            cache.animated_outfit(Some(&look), 2, (0, Some(foot)), 0, Some(actor(1)));
        }
        let cells = cache.count();
        for step in 0..400 {
            let gait = (u64::from(step) * 50, Some(step % 8 + 1));
            let draws = cache.animated_outfit(Some(&look), 2, gait, 0, Some(actor(1)));
            assert!(draws.iter().any(|draw| draw.cell > MARKER_CELL));
        }
        assert_eq!(cache.count(), cells);
        cache.retain_outfit_actors(&[]);
        cache.animated_outfit(Some(&look), 2, (0, Some(1)), 0, Some(actor(3)));
        assert_eq!(cache.count(), cells);
        Ok(())
    }
    /// A mount without artwork is left out; its rider stays visible.
    #[test]
    fn an_unknown_mount_leaves_the_rider_visible() -> Result<(), BatchError> {
        let mut cache = PresentationCache::default();
        let world = World::builtin()?;
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        cache.begin(world.atlas(), Some(root));
        let look = oteryn_session::Look::Outfit {
            look_type: 128,
            colours: [0; 4],
            addons: 0,
        };
        let mut drawn = |mount| {
            let draws = cache.animated_outfit(Some(&look), 2, (0, None), mount, None);
            draws
                .iter()
                .map(|draw| {
                    let at = usize::from(draw.cell) * CELL_RGBA_BYTES;
                    (draw.offset, cache.pixels[at..at + CELL_RGBA_BYTES].to_vec())
                })
                .collect::<Vec<_>>()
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
        cache.begin(world.atlas(), Some(root));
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
        let pixels = |draws: &[Draw]| {
            draws
                .iter()
                .flat_map(|draw| {
                    let at = usize::from(draw.cell) * CELL_RGBA_BYTES;
                    cache.pixels[at..at + CELL_RGBA_BYTES].iter().copied()
                })
                .collect::<Vec<_>>()
        };
        assert!(
            pixels(&plain) != pixels(&coloured),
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
        cache.begin(World::builtin()?.atlas(), Some(root));
        Ok(cache)
    }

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
        let draws = cache.world_item(id, at, 1).ok_or(BatchError::InvalidView)?;
        let shown: Vec<_> = draws
            .iter()
            .map(|draw| {
                let from = usize::from(draw.cell) * CELL_RGBA_BYTES;
                cache.pixels[from..from + CELL_RGBA_BYTES].to_vec()
            })
            .collect();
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
            .collect();
        assert!(shown == expected);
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
        let draws = cache.animated_outfit(Some(&look), 2, (0, None), mount, None);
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
