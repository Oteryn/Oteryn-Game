use crate::input::{TargetKind, Targetable};
use crate::map::World;
use crate::play::{PlayView, Pushed};
use crate::scene::Scene;
use oteryn_renderer::{BatchError, TileCoord};
use oteryn_session::{EntityKind, JoinSnapshot};
use std::sync::Arc;

impl PlayView {
    pub(in crate::play) fn advance_world_animation(
        &mut self,
        now: std::time::Instant,
    ) -> Result<(), BatchError> {
        let tiles = self.local.world().animated_tiles(now);
        if !tiles.is_empty() {
            // The scene lets go of the world, so that only the changed tiles are written.
            self.scene.set_animation_world(World::vacant()?);
            self.local.world_mut().set_tiles(tiles);
            self.scene.set_animation_world(self.local.world());
        }
        Ok(())
    }

    pub fn from_join(snapshot: &JoinSnapshot) -> Result<Self, BatchError> {
        let position = snapshot.world_spatial.actor_position;
        Self::new(
            TileCoord::new(position.x, position.y),
            position.floor,
            &snapshot.world_object_overlay,
        )
    }

    pub fn with_join_scene<S: oteryn_session::SessionStream>(
        mut self,
        session: &oteryn_session::Session<S>,
    ) -> Result<Self, BatchError> {
        use crate::play::wire_frame::WireFrame;
        let map = session.world_map_snapshot();
        let frame = map.as_ref().map_or(WireFrame::Native, |map| {
            WireFrame::derive(
                WireFrame::Native,
                session.world_spatial().actor_position,
                map.header.origin,
            )
        });
        if let Some(entities) = session.world_entities() {
            self.set_own_identity(*entities.own_identity());
        }
        if let Some(map) = &map {
            self.set_live_map(map)?;
        }
        let mut appearances = session.visible_appearances();
        for entry in &mut appearances {
            entry.entity.position = frame.to_native(entry.entity.position);
        }
        self.set_presentations(appearances)?;
        self.with_entities(
            session
                .world_entities()
                .map(|entities| {
                    entities
                        .others()
                        .map(|entity| oteryn_session::WorldSpatialEntity {
                            position: frame.to_native(entity.position),
                            ..*entity
                        })
                        .collect()
                })
                .unwrap_or_default(),
        )
    }

    #[must_use]
    pub const fn scene(&self) -> &Scene {
        &self.scene
    }

    #[cfg(bevy_shell)]
    pub fn viewport_tile_position(&self, tile: TileCoord) -> oteryn_session::ActorPosition {
        self.local
            .world()
            .visible_tile_position(tile)
            .unwrap_or(oteryn_session::ActorPosition {
                x: tile.x,
                y: tile.y,
                floor: self.floor,
            })
    }

    /// The floor the camera shows.
    #[must_use]
    pub const fn floor(&self) -> i16 {
        self.floor
    }

    /// Declares an appearance a container in a test without asset files.
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn fixture_container(&mut self, appearance: u16) {
        self.scene.fixture_container(appearance);
    }

    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn prepare_item_icons<'a>(
        &mut self,
        items: impl Iterator<Item = &'a oteryn_session::ItemEntry>,
    ) -> Result<(), BatchError> {
        self.prepare_item_artwork(items.filter_map(oteryn_client_ui::item_appearance::atlas_key))
    }

    #[cfg(bevy_shell)]
    pub fn prepare_item_artwork(
        &mut self,
        items: impl Iterator<Item = (u16, u32, u32)>,
    ) -> Result<(), BatchError> {
        if self.scene.prepare_item_artwork(items)? {
            self.scene.open_cells();
            self.light_scene()?;
            self.project_presentation(tokio::time::Instant::now().into_std())?;
        }
        Ok(())
    }

    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn prime_icon_assets(&mut self, root: std::path::PathBuf) {
        self.scene.prime_visual_assets(root);
    }

    /// Draws `world` with the current own position on the start tile and the current floor on
    /// the decoded map floor.
    pub fn set_world(&mut self, world: Arc<World>) -> Result<(), BatchError> {
        if self.live_map {
            return Ok(());
        }
        self.map_floor = Some(world.center().2);
        self.local.set_world(world);
        self.anchor = TileCoord::new(0, 0);
        self.rebuild()
    }

    /// Installs a complete server window; local placement files never supply its geometry.
    pub fn set_live_map(
        &mut self,
        map: &oteryn_session::world_map::WorldMapViewSnapshot,
    ) -> Result<(), BatchError> {
        self.install_live_map(map, Self::rebuild)
    }

    // Keep installation transactional, but let a combined server push apply
    // position and appearances before the single final scene composition.
    fn install_live_map(
        &mut self,
        map: &oteryn_session::world_map::WorldMapViewSnapshot,
        finish: impl FnOnce(&mut Self) -> Result<(), BatchError>,
    ) -> Result<(), BatchError> {
        let world = self.scene.live_world(map)?;
        // The cells move along: with a second owner the next new sprite would copy all pixels.
        let cells = self.scene.take_cells();
        let mut next = self.clone();
        next.scene.put_cells(cells);
        next.show_live_window(map, world);
        let finished = finish(&mut next);
        if finished.is_ok() {
            *self = next;
            return finished;
        }
        self.scene.put_cells(next.scene.take_cells());
        self.scene.undo_live_world();
        // The old sprites stay valid unless the atlas has another size or other cells now.
        if self.scene.follow_atlas()? || self.local.world().own_atlas().is_some() {
            self.rebuild()?;
        }
        finished
    }

    fn show_live_window(
        &mut self,
        map: &oteryn_session::world_map::WorldMapViewSnapshot,
        world: World,
    ) {
        let next = self;
        next.ground_items = super::super::feature_0004_item_view_move::state::map_targets(map);
        next.scenery = super::super::feature_0004_item_view_move::state::scenery_targets(map);
        next.other_floor_items =
            super::super::feature_0004_item_view_move::state::other_floor_targets(map);
        // Incremental windows do not replace same-floor spatial observations.
        if next.floor != map.header.origin.floor {
            next.place(map.header.origin);
        }
        next.map_floor = Some(map.header.origin.floor);
        next.anchor = TileCoord::new(0, 0);
        next.local.set_world(Arc::new(world));
        next.live_map = true;
        super::super::feature_local_minimap::state::lock(&next.minimap)
            .observe_colours(map, &next.local.world().minimap_colors);
        super::super::feature_local_minimap::state::lock(&next.minimap)
            .observe_ground(map, &next.local.world().blocked_tiles);
        next.remember_minimap(map);
        if let Some(binding) = next.local.minimap_binding.clone() {
            let scope = (binding, next.scene.own_identity());
            next.scene.remember_scenery(scope, &next.local.world());
        }
    }

    pub(in crate::play) fn rebuild(&mut self) -> Result<(), BatchError> {
        #[cfg(any(test, feature = "test-support"))]
        REBUILDS.with(|count| count.set(count.get() + 1));
        let markers = self.drawn_markers().collect::<Vec<_>>();
        let target = self.scene.target();
        let entities = self
            .entities
            .iter()
            .filter(|entity| entity.position.floor == self.floor)
            .map(|entity| Targetable {
                tile: TileCoord::new(entity.position.x, entity.position.y),
                // Only a creature may be attacked; NPCs and the rest are drawn and inspected.
                kind: match entity.kind {
                    EntityKind::Corpse | EntityKind::GroundItem => TargetKind::Object,
                    _ => TargetKind::Entity,
                },
                glyph: true,
                item: super::super::feature_0004_item_view_move::state::entity_item(entity),
                entity: matches!(entity.kind, EntityKind::Player | EntityKind::Creature)
                    .then_some(entity.entity),
            })
            .chain(
                self.ground_items
                    .iter()
                    .filter(|target| target.item.is_some_and(|item| item.floor() == self.floor))
                    .copied(),
            )
            .collect::<Vec<_>>();
        self.scene.recenter_with(
            self.local.world(),
            (self.map_floor == Some(self.floor)).then_some(self.anchor),
            self.own,
            self.facing,
            &markers,
            &entities,
        )?;
        // The individual setters normally paint immediately. Nothing reads
        // their intermediate batches here. Compose once with the final atlas,
        // target, light and minimap, restoring eager painting even on error.
        self.scene.defer_sprites = true;
        let configured = self.configure_recentered_scene(target);
        self.scene.defer_sprites = false;
        configured?;
        self.project_presentation_at(tokio::time::Instant::now().into_std())
    }

    fn configure_recentered_scene(&mut self, target: Option<Targetable>) -> Result<(), BatchError> {
        self.apply_preference_scale()?;
        self.scene.scroll = self.drawn_camera().unwrap_or([0.; 2]);
        self.scene.target_frame = self.preferences().game_window.target_frame;
        let prefs = self.preferences();
        let [own, players, creatures] = prefs.hud_names;
        let names = [
            own && prefs.player_hud_enabled,
            players && prefs.other_hud_enabled,
            creatures && prefs.other_hud_enabled,
        ];
        self.scene.set_name_visibility(names);
        self.scene.set_name_options(
            self.preferences().other_hud_enabled && self.preferences().hud_marks_other,
            self.preferences().other_hud_enabled
                && self
                    .preferences()
                    .hud_npc_names
                    .unwrap_or(self.preferences().hud_names[2]),
        );
        self.scene
            .set_presentations(&self.appearances, self.floor)?;
        self.scene.retain_target(target)?;
        self.light_scene()?;
        self.scene.open_cells();
        self.project_minimap_memory();
        self.scene.set_minimap(
            self.live_map && self.preferences().panel_visible("minimap"),
            self.minimap.clone(),
            self.floor,
        )
    }

    /// Applies the latest live map window, own position, visible entities and overlay entries.
    pub fn apply_pushed(&mut self, pushed: &Pushed) -> Result<(), BatchError> {
        let before = (self.own, self.floor);
        let was_prewalk = self.prewalk.is_some();
        if pushed.motion_reset || pushed.scope_changed {
            self.walk = None;
            self.prewalk = None;
            self.steps.arriving = None;
            self.scene.reset_actor_animation();
        }
        // The map of the floor the stairs led to ends the step drawn on the old one.
        if let Some(map) = &pushed.map
            && map.header.origin.floor != self.floor
            && self.steps.arriving.take().is_some()
        {
            self.prewalk = None;
        }
        if pushed.scope_changed {
            self.server_messages.clear();
            self.message_namespace = self.message_namespace.wrapping_add(1);
            self.walk = None;
            self.prewalk = None;
            self.party_icons.clear();
            self.party_icons_refresh = None;
            {
                let mut map = super::super::feature_local_minimap::state::lock(&self.minimap);
                map.quest_marks = Default::default();
                map.quest_marks_status = None;
            }
            self.guild_emblems.clear();
            self.inputs.clear();
            self.steps.long_walk = None;
            self.steps.wanted = None;
            self.cancel_touch_controls();
            self.cursor_spell = None;
            self.in_flight = false;
            self.scene.clear_target()?;
            self.scene.forget_scenery();
            self.ground_items.clear();
            self.scenery.clear();
            self.other_floor_items.clear();
            self.entities.clear();
            self.appearances.clear();
            self.markers.clear();
            self.visuals.clear();
            self.hit_marks.attackers.clear();
            self.sounds.clear();
            self.combat_line = None;
            self.movement = Default::default();
        }
        if let Some(scope) = &pushed.activity_scope {
            self.apply_activity_scope(scope)?;
        }
        if let Some(identity) = pushed.own_identity {
            self.set_own_identity(identity);
        }
        if let Some(channel) = pushed.served_channel {
            oteryn_client_ui::channel_list::protocol::apply(&mut self.served_channel, channel);
        }
        if let Some(update) = &pushed.personal_map_marks {
            let mut map = super::super::feature_local_minimap::state::lock(&self.minimap);
            match update {
                Ok(marks) => {
                    if !map.replace_quest_marks(marks.clone()) {
                        return Err(BatchError::InvalidView);
                    }
                }
                Err(status) => {
                    map.quest_marks = Default::default();
                    map.quest_marks_status = Some(match status {
                        oteryn_session::CommandStatus::DuplicateOutcomeExpired => {
                            "Marks read expired"
                        }
                        _ => "Marks unavailable",
                    });
                }
            }
        }
        if let Some(emblems) = &pushed.guild_emblems {
            self.guild_emblems.clone_from(emblems);
        }
        self.world_clock = pushed.world_clock.or(self.world_clock);
        self.world_weather = pushed.world_weather.or(self.world_weather);
        self.apply_server_messages(&pushed.server_messages);
        if let Some(map) = &pushed.map {
            return self.install_live_map(map, |next| {
                next.finish_world_push(pushed, before, was_prewalk)
            });
        }
        self.finish_world_push(pushed, before, was_prewalk)
    }

    /// Whether the new own position is one or more steps on the same floor: the server gives a
    /// step time with them, and none with a teleport.
    fn walked(&self, pushed: &Pushed) -> bool {
        let own = |entries: &[oteryn_session::VisibleAppearance]| {
            entries
                .iter()
                .find(|entry| Some(entry.entity.entity.identity) == self.scene.own_identity())
                .and_then(|entry| entry.entity.motion)
        };
        !pushed.scope_changed
            && !pushed.motion_reset
            && pushed.own.is_some_and(|at| at.floor == self.floor)
            && pushed.appearances.as_deref().and_then(own).is_some_and(|now| {
                now.step_duration_ms != 0
                    && own(&self.appearances)
                        .is_some_and(|old| old.translation_revision != now.translation_revision)
            })
    }

    fn finish_world_push(
        &mut self,
        pushed: &Pushed,
        before: (TileCoord, i16),
        was_prewalk: bool,
    ) -> Result<(), BatchError> {
        let previous = self.walk;
        let walked = self.walked(pushed);
        if let Some(position) = pushed.own {
            if let Some((origin, predicted)) = self.prewalk {
                if position != origin
                    && (position.x != predicted.x
                        || position.y != predicted.y
                        || position.floor != origin.floor)
                {
                    self.prewalk = None;
                    self.place(position);
                }
            } else if walked {
                self.arrive(position);
            } else {
                self.place(position);
            }
        }
        if let Some(entries) = &pushed.appearances {
            if let Some(own) = entries
                .iter()
                .find(|entry| Some(entry.entity.entity.identity) == self.scene.own_identity())
                && let Some(motion) = own.entity.motion
                && self
                    .appearances
                    .iter()
                    .find(|entry| entry.entity.entity == own.entity.entity)
                    .and_then(|entry| entry.entity.motion)
                    .is_some_and(|old| old.translation_revision != motion.translation_revision)
            {
                if motion.step_duration_ms == 0 {
                    self.prewalk = None;
                    self.walk = None;
                    self.drop_walks_of_the_old_place();
                    self.place(own.entity.position);
                } else if !was_prewalk
                    && before.1 == self.floor
                    && !pushed.motion_reset
                    && !pushed.scope_changed
                {
                    self.face_confirmed_step(before.0);
                    // A step that arrives before the last one is drawn out goes on from there.
                    let now = std::time::Instant::now();
                    self.walk = self
                        .own_glide(
                            before.0,
                            self.own,
                            std::time::Duration::from_millis(u64::from(motion.step_duration_ms)),
                        )
                        .map(|glide| {
                            let glide = previous.map_or(glide, |(old, start)| {
                                glide.continuing(old, now.saturating_duration_since(start))
                            });
                            (glide, now)
                        })
                        .or(self.walk);
                }
            }
            self.appearances.clone_from(entries);
        }
        if let Some(entities) = &pushed.entities {
            let was_free = self
                .prewalk
                .filter(|(_, predicted)| !self.creature_on(*predicted))
                .filter(|(_, predicted)| {
                    pushed
                        .own
                        .is_none_or(|own| (own.x, own.y) != (predicted.x, predicted.y))
                });
            self.entities.clone_from(entities);
            // A creature took the tile the player was drawn walking to. The answer of the step
            // still decides.
            if let Some((origin, predicted)) = was_free
                && self.creature_on(predicted)
            {
                self.prewalk = None;
                self.place(origin);
            }
        }
        // Entering another world is a login, not a teleport: the keys work at once.
        self.steps.entering |= pushed.scope_changed || pushed.activity_scope.is_some();
        if (pushed.own.is_none() || !std::mem::take(&mut self.steps.entering)) && !walked {
            self.hold_after_relocation(before);
        }
        if pushed.markers_reset {
            self.markers.clear();
        }
        for entry in &pushed.markers {
            self.set_marker(entry);
        }
        let presentation_now = tokio::time::Instant::now().into_std();
        self.receive_presentation(&pushed.visuals, presentation_now);
        if pushed.own_hit_flash {
            self.hit_marks.flash = Some(presentation_now);
        }
        for attacker in &pushed.attackers {
            self.hit_marks.attackers.insert(*attacker, presentation_now);
        }
        self.rebuild()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PlayView {
    pub(crate) fn replace_test_minimap(
        &mut self,
        map: crate::play::feature_local_minimap::state::SharedMinimap,
    ) {
        self.minimap = map;
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! { static REBUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

#[cfg(any(test, feature = "test-support"))]
#[test]
fn recenter_paints_only_initial_and_composed_batches() -> Result<(), BatchError> {
    let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
    view.rebuild()?;
    assert_eq!(view.scene.sprite_passes, 2);
    assert!(!view.scene.defer_sprites);
    assert!(!view.scene.sprites().instances().is_empty());
    Ok(())
}

/// Scene rebuilds on this thread, for tests of how often one frame rebuilds.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn rebuilds() -> usize {
    REBUILDS.get()
}
