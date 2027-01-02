//! Live names and exact session appearance references projected into scene sprites.
use super::creature_icons::{CreatureIcon, CreatureIcons};
use super::*;
use oteryn_client_ui::forge_creature::ForgeMarker;
use oteryn_session::{EntityDetail, VisibleAppearance};

// Resolve only published NPC names when the session lacks a lookup. An
// explicit wire look always wins, including invisibility and disguises.
type NpcLook = (&'static str, (u32, [u16; 4], u8));
static NPC_LOOKS: &[NpcLook] = include!(concat!(env!("OUT_DIR"), "/npc_looks.rs"));

fn npc_look(name: &str) -> Option<oteryn_session::Look> {
    let mut key = String::with_capacity(name.len());
    let mut separator = false;
    for c in name.bytes() {
        if c.is_ascii_alphanumeric() {
            if separator && !key.is_empty() {
                key.push('_');
            }
            separator = false;
            key.push(char::from(c.to_ascii_lowercase()));
        } else {
            separator = true;
        }
    }
    let i = NPC_LOOKS
        .binary_search_by(|(name, _)| name.cmp(&key.as_str()))
        .ok()?;
    let (look_type, colours, addons) = NPC_LOOKS[i].1;
    Some(oteryn_session::Look::Outfit {
        look_type,
        colours,
        addons,
    })
}

/// `NPC_COLOR` of OTClient (`creatureinformation.lua`), for a name in sight.
const NPC_NAME: [u8; 3] = [0x66, 0xcc, 0xff];

/// NPCs have no health to lose.
fn dead(entity: &oteryn_session::WorldSpatialEntity) -> bool {
    entity.kind != oteryn_session::EntityKind::Npc
        && matches!(
            entity.detail,
            EntityDetail::Actor {
                health_percent: 0,
                ..
            } | EntityDetail::ActorWithIcons {
                health_percent: 0,
                ..
            }
        )
}

impl Scene {
    pub(crate) fn set_starter_colours(&mut self, starter: bool) -> bool {
        std::mem::replace(&mut self.cache.starter_colours, starter) != starter
    }

    #[cfg(bevy_shell)]
    pub fn container_flag(&self, appearance: u16) -> Option<bool> {
        self.cache.container_flag(appearance)
    }

    #[cfg(bevy_shell)]
    pub fn stackable_flag(&self, appearance: u16) -> Option<bool> {
        self.cache.stackable_flag(appearance)
    }

    /// `None` when the item is not in the appearance data.
    #[cfg(bevy_shell)]
    pub fn item_flags(&self, appearance: u16) -> Option<ItemFlags> {
        self.cache.item_flags(appearance)
    }

    #[cfg(bevy_shell)]
    pub fn item_rotatable(&self, appearance: u16) -> bool {
        self.cache.item_rotatable(appearance)
    }

    #[cfg(bevy_shell)]
    pub fn smart_item_action(
        &self,
        id: u16,
    ) -> Option<oteryn_client_ui::world_interaction::menu::Action> {
        self.cache.smart_item_action(id)
    }
    #[cfg(bevy_shell)]
    pub(crate) fn item_pickupable(&self, id: u16) -> bool {
        self.cache.item_pickupable(id)
    }
    pub(crate) fn item_multi_use(&mut self, id: u16) -> bool {
        self.cache
            .load(std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from));
        self.cache.item_multi_use(id)
    }

    pub(crate) fn set_outfit_palette(&mut self, palette: &[[u8; 3]]) -> bool {
        self.cache.set_palette(palette)
    }

    pub(crate) fn set_label_scale(&mut self, percentage: u16) {
        self.label_scale = percentage;
    }
    /// Whether a look passes over this map item (`ignoreLook` of the appearance data).
    pub(crate) fn look_ignored(&self, item: crate::play::GroundItem) -> bool {
        matches!(item, crate::play::GroundItem::Map { item, .. }
            if self.cache.look_ignored(item.appearance_id))
    }

    pub fn own_identity(&self) -> Option<[u8; 16]> {
        self.own_identity
    }
    pub(crate) fn set_name_options(&mut self, marks: bool, npc_names: bool) {
        self.name_marks = marks;
        self.npc_names = npc_names;
    }

    /// Tibia's game font and the atlas cells of its HUD flags, once the bundle loaded.
    pub fn hud_graphics(
        &self,
    ) -> (
        Option<Arc<oteryn_client_assets::tibia_graphics::TibiaGraphics>>,
        Option<super::HudIconCells>,
    ) {
        self.cache.hud_graphics()
    }

    /// The atlas cells of the marks of NPCs that the player has pictures of.
    pub(crate) fn npc_cells(&self) -> [Option<u16>; 4] {
        self.cache.npc_cells()
    }

    pub(crate) fn set_name_visibility(&mut self, visibility: [bool; 3]) {
        self.name_visibility = visibility;
    }
    pub(crate) fn actor_covered(&self, tile: TileCoord) -> bool {
        let floor = self.world.center().2;
        (self.world.first_visible_floor..floor).any(|upper| {
            let shift = i32::from(floor) - i32::from(upper);
            tile.x
                .checked_add(shift)
                .zip(tile.y.checked_add(shift))
                .is_some_and(|(x, y)| self.world.covering_tiles.contains(&(upper, x, y)))
        })
    }
    #[cfg(bevy_shell)]
    pub fn battle_portrait(&self, target: oteryn_session::EntityRef) -> &[Draw] {
        let draws = if Some(target.identity) == self.own_identity {
            self.own_draws.as_deref()
        } else {
            self.actor_draws
                .iter()
                .find(|d| d.entity == target)
                .map(|d| d.draws.as_slice())
        };
        draws
            .filter(|d| d.iter().all(|cell| cell.cell != MARKER_CELL))
            .unwrap_or_default()
    }
    pub fn name_count(&self) -> usize {
        self.names.len()
    }

    /// Position relative to the actual visible name, fenced by entity generation.
    #[cfg(bevy_shell)]
    pub fn typing_position(
        &self,
        indicator: &oteryn_client_ui::player_typing::TypingIndicator,
    ) -> Option<[f32; 2]> {
        let index = self.name_entities.iter().position(|entity| {
            entity.identity == indicator.identity && entity.generation == indicator.generation.get()
        })?;
        let scale = f32::from(self.label_scale) / 100.;
        let width = self.names.get(index)?.1.width * scale;
        let [left, top] = self.name_information(index)?.name;
        Some([left + width + 2., (top - 4.).max(0.)])
    }

    pub fn set_own_identity(&mut self, identity: [u8; 16]) {
        self.own_identity = Some(identity);
    }

    /// The world of a server window, with its sprites among the cells of this scene.
    pub(crate) fn live_world(
        &mut self,
        map: &oteryn_session::world_map::WorldMapViewSnapshot,
    ) -> Result<World, BatchError> {
        let store = self.cache.open(World::vacant()?.as_ref());
        store.settle_world();
        let world = World::from_live_map(map, Some(store))?;
        self.cache.forget_evicted();
        Ok(world)
    }

    /// Keeps the cells of the world before the last [`Self::live_world`] again.
    pub(crate) fn undo_live_world(&mut self) {
        self.cache.undo_world();
    }

    /// Recenter while retaining assets and all atlas cells.
    pub(crate) fn recenter_with(
        &mut self,
        world: Arc<World>,
        anchor: Option<TileCoord>,
        own: TileCoord,
        facing: StepDir,
        markers: &[TileCoord],
        entities: &[Targetable],
    ) -> Result<(), BatchError> {
        let same_world = Arc::ptr_eq(&world, &self.world);
        let mut next = Self::unpainted(world, anchor, own, facing, markers, entities)?;
        next.cache = std::mem::take(&mut self.cache);
        next.cache.open(&next.world);
        if !same_world {
            for (definition, appearance) in &next.world.item_sprites {
                next.cache.note_item(*definition, *appearance);
            }
        }
        next.stack_depth = self.stack_depth;
        next.own_identity = self.own_identity;
        next.drome_hazards = std::mem::take(&mut self.drome_hazards);
        next.actor_clocks = self.actor_clocks.clone();
        *self = next;
        self.follow_atlas()?;
        self.rebuild_sprites()
    }

    pub fn set_presentations(
        &mut self,
        entries: &[VisibleAppearance],
        floor: i16,
    ) -> Result<(), BatchError> {
        self.set_presentations_from(
            entries,
            floor,
            std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from),
        )
    }

    fn set_presentations_from(
        &mut self,
        entries: &[VisibleAppearance],
        floor: i16,
        root: Option<std::path::PathBuf>,
    ) -> Result<(), BatchError> {
        self.sample_appearances(entries, floor, root)?;
        self.rebuild_sprites()
    }

    /// Resample animation without rebuilding the tile window or painting sprites twice.
    /// `true` when the atlas has a new size. The caller then composes the frame.
    pub(crate) fn sample_actor_frame(
        &mut self,
        entries: &[VisibleAppearance],
        floor: i16,
    ) -> Result<bool, BatchError> {
        let root = std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from);
        self.sample_appearances(entries, floor, root)
    }

    fn creature_icon(&mut self, category: u8, id: u8, count: u16) -> CreatureIcon {
        CreatureIcon {
            category,
            id,
            count: (count > 0).then(|| self.cache.text(&count.to_string(), [255; 3], [0; 3])),
        }
    }

    fn sample_appearances(
        &mut self,
        entries: &[VisibleAppearance],
        floor: i16,
        root: Option<std::path::PathBuf>,
    ) -> Result<bool, BatchError> {
        self.actor_draws.clear();
        self.object_draws.clear();
        self.own_draws = None;
        self.own_anchor = [0; 2];
        self.lying.clear();
        self.names.clear();
        self.creature_icons.clear();
        self.name_entities.clear();
        self.cache.open(&self.world).begin_pass();
        if !entries.is_empty() {
            self.cache.begin(&self.world, root);
        }
        self.actor_clocks
            .entries
            .retain(|entity, _| entries.iter().any(|entry| entry.entity.entity == *entity));
        // Bevy fades the retained terrain and objects in the same floor pass.
        #[cfg(bevy_shell)]
        let object_floors = self.world.all_draw_floors();
        #[cfg(not(bevy_shell))]
        let object_floors = self.world.draw_floors();
        let now = self.actor_clocks.now;
        let clock_ms = now
            .saturating_duration_since(World::animation_epoch(now))
            .as_millis() as u64;
        for entry in entries {
            let entity = oteryn_client_ui::native_creature_icons::project(&entry.entity);
            if let EntityDetail::ObjectWithAppearance {
                item_definition_ref,
                quantity,
                appearance_id,
                item_handle,
            } = entity.detail
            {
                if !matches!(
                    entity.kind,
                    oteryn_session::EntityKind::Corpse | oteryn_session::EntityKind::GroundItem
                ) || entity.entity.generation != 0
                    || item_definition_ref == 0
                    || quantity == 0
                    || item_handle.is_none()
                {
                    continue;
                }
                self.cache
                    .note_item(item_definition_ref, appearance_id.get());
                let shift = i32::from(floor) - i32::from(entity.position.floor);
                let draw_floor = if shift == 0 {
                    i32::from(floor)
                } else {
                    i32::from(self.world.center().2) - shift
                };
                if let (Ok(draw_floor), Some(x), Some(y)) = (
                    i16::try_from(draw_floor),
                    entity.position.x.checked_sub(shift),
                    entity.position.y.checked_sub(shift),
                ) && (shift == 0 || object_floors.contains(&draw_floor))
                    && let Some(draws) =
                        self.cache
                            .world_item(appearance_id, entity.position, quantity, clock_ms)
                {
                    let projected = oteryn_session::ActorPosition {
                        x,
                        y,
                        floor: draw_floor,
                    };
                    let lying = self.cache.lying(appearance_id.get());
                    if lying != [0; 2] {
                        self.lying.push((projected, lying));
                    }
                    self.object_draws
                        .push((projected, item_definition_ref, draws));
                }
                continue;
            }
            if !matches!(
                entity.detail,
                EntityDetail::Actor { .. } | EntityDetail::ActorWithIcons { .. }
            ) {
                continue;
            }
            let is_own = self.own_identity == Some(entity.entity.identity);
            let draw_floor = self
                .world
                .center()
                .2
                .saturating_add(entity.position.floor.saturating_sub(floor));
            if !is_own
                && entity.position.floor != floor
                && !self.world.draw_floors().contains(&draw_floor)
            {
                continue;
            }
            let tile = if is_own {
                self.own
            } else {
                let shift = i32::from(floor) - i32::from(entity.position.floor);
                TileCoord::new(
                    entity.position.x.saturating_sub(shift),
                    entity.position.y.saturating_sub(shift),
                )
            };
            let direction = if is_own {
                oteryn_client_ui::diagonal_movement::facing(self.facing)
            } else {
                match entity.detail {
                    EntityDetail::Actor { direction, .. }
                    | EntityDetail::ActorWithIcons { direction, .. } => match direction {
                        oteryn_session::StepDirection::North => 0,
                        oteryn_session::StepDirection::East
                        | oteryn_session::StepDirection::NorthEast
                        | oteryn_session::StepDirection::SouthEast => 1,
                        oteryn_session::StepDirection::South => 2,
                        _ => 3,
                    },
                    _ => 0,
                }
            };
            let (gait, offset) = self.actor_clocks.sample(entity, is_own);
            let direction = if !is_own {
                self.actor_clocks
                    .entries
                    .get(&entity.entity)
                    .and_then(|clock| clock.heading)
                    .unwrap_or(direction)
            } else {
                direction
            };
            let mount = entity.motion.map_or(0, |motion| motion.mount_look_type);
            let fallback = match entry.look.as_ref() {
                None if entity.kind == oteryn_session::EntityKind::Npc => entity
                    .display_name
                    .as_ref()
                    .and_then(|n| n.as_str().ok())
                    .and_then(npc_look),
                Some(oteryn_session::Look::Outfit {
                    look_type: id @ (128 | 136),
                    colours,
                    addons: 0,
                }) if is_own && self.cache.starter_colours && *colours == [0; 4] => {
                    Some(oteryn_session::Look::Outfit {
                        look_type: *id,
                        colours: [95, 39, 49, 116],
                        addons: 0,
                    })
                }
                _ => None,
            };
            let look = fallback.as_ref().or(entry.look.as_ref());
            let [displacement, anchor] = self.cache.displacements(look, mount);
            let phases = self.cache.walking_phases(look, mount);
            let gait = (
                gait.0,
                self.actor_clocks.legs(entity.entity, is_own, phases),
            );
            let mut draws = match self.cache.disguise(look, clock_ms) {
                Some(draws) => draws,
                None => self.cache.animated_outfit(look, direction, gait, mount),
            };
            if !is_own {
                for draw in &mut draws {
                    draw.offset[0] += offset[0].round() as i32;
                    draw.offset[1] += offset[1].round() as i32;
                }
            }
            if is_own {
                self.own_draws = Some(draws);
                self.own_anchor = anchor;
            } else {
                let stride = self.actor_clocks.step(entity.entity).map_or_else(
                    || painter::Stride::standing(tile),
                    |step| painter::Stride::walking(tile, step, offset, anchor),
                );
                self.actor_draws.push(ActorDraw {
                    residual: offset.map(|x| x - x.round()),
                    entity: entity.entity,
                    floor: draw_floor,
                    tile,
                    stride,
                    displacement,
                    anchor,
                    dead: dead(entity),
                    draws,
                });
            }
            if entity.position.floor != floor {
                continue;
            }
            // No health can precede the removal delta: the actor is gone with its label and bar.
            if !is_own && dead(entity) {
                continue;
            }
            let name_group = if is_own {
                0
            } else if entity.kind == oteryn_session::EntityKind::Player {
                1
            } else {
                2
            };
            let name_visible = if entity.kind == oteryn_session::EntityKind::Npc {
                self.npc_names
            } else {
                self.name_visibility[name_group]
            };
            if self.view.contains(tile) {
                let mut marker = None;
                oteryn_client_ui::forge_creature::protocol::replace(
                    &mut marker,
                    entity.kind == oteryn_session::EntityKind::Creature && self.name_marks,
                    entry.forge_stacks,
                );
                let mut icons = Vec::new();
                match marker {
                    Some(ForgeMarker::Influenced(stacks)) => {
                        icons.push(self.creature_icon(1, 4, u16::from(stacks)));
                    }
                    Some(ForgeMarker::Fiendish) => icons.push(self.creature_icon(1, 5, 0)),
                    None => {}
                }
                if let EntityDetail::ActorWithIcons { icons: sent, .. } = entity.detail
                    && (is_own || self.name_marks)
                {
                    for icon in sent.iter() {
                        icons.push(self.creature_icon(icon.category, icon.id, icon.count));
                    }
                }
                if !icons.is_empty() {
                    self.creature_icons.push(CreatureIcons {
                        entity: entity.entity,
                        tile,
                        icons,
                    });
                }
                if name_visible
                    && let Some(name) = oteryn_client_ui::creature_health_hidden::name(entity)
                    && !name.is_empty()
                {
                    let covered = self.actor_covered(tile);
                    let health = match entity.detail {
                        EntityDetail::Actor { health_percent, .. }
                        | EntityDetail::ActorWithIcons { health_percent, .. } => health_percent,
                        _ => 100,
                    };
                    let name = if entity.kind == oteryn_session::EntityKind::Npc
                        && !covered
                        && health == 100
                    {
                        self.cache.text(name, NPC_NAME, [0; 3])
                    } else {
                        self.cache.actor_name(
                            name,
                            covered,
                            health,
                            marker == Some(ForgeMarker::Fiendish),
                        )
                    };
                    self.names.push((tile, name));
                    self.name_entities.push(entity.entity);
                }
            }
        }
        // Last, so that the fog takes no cell from anything alive.
        self.follow_fog();
        self.follow_atlas()
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/scene.rs"]
mod tests;

#[cfg(bevy_shell)]
impl Scene {
    /// Declares an appearance a container in a test without asset files.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_container(&mut self, appearance: u16) {
        self.cache.fixture_containers.insert(appearance);
    }

    /// Puts letters into the atlas, as the names of actors do.
    #[cfg(any(test, feature = "test-support"))]
    pub fn write_letters(&mut self, text: &str) -> Result<bool, BatchError> {
        self.cache.text(text, [255; 3], [0; 3]);
        self.follow_atlas()
    }

    pub fn item_artwork(&self, key: (u16, u32, u32)) -> Option<&[Draw]> {
        self.cache.item(key)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn item_icon(&self, item: &oteryn_session::ItemEntry) -> Option<&[Draw]> {
        self.item_artwork(oteryn_client_ui::item_appearance::atlas_key(item)?)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn prepare_item_icons<'a>(
        &mut self,
        items: impl Iterator<Item = &'a oteryn_session::ItemEntry>,
    ) -> Result<bool, BatchError> {
        self.prepare_item_artwork(items.filter_map(oteryn_client_ui::item_appearance::atlas_key))
    }

    pub fn prepare_item_artwork(
        &mut self,
        items: impl Iterator<Item = (u16, u32, u32)>,
    ) -> Result<bool, BatchError> {
        let mut items = items.peekable();
        if items.peek().is_none() {
            return Ok(false);
        }
        // begin retains the already loaded asset index and sprite sheets.
        self.cache.begin(
            &self.world,
            std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from),
        );
        let now = std::time::Instant::now();
        let clock_ms = now
            .saturating_duration_since(World::animation_epoch(now))
            .as_millis() as u64;
        for item in items {
            self.cache.prepare_item(item, clock_ms);
        }
        let resized = self.follow_atlas()?;
        if resized {
            self.rebuild_sprites()?;
        }
        Ok(resized)
    }
}
