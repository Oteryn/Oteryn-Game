// Bounded, lazy, hash-verified effect frames in the scene's existing atlas.
impl PresentationCache {
    #[cfg(bevy_shell)]
    pub(super) fn smart_item_action(
        &self,
        id: u16,
    ) -> Option<oteryn_client_ui::world_interaction::menu::Action> {
        use oteryn_client_ui::world_interaction::menu::Action;
        if id == 7535 {
            return Some(Action::Use);
        }
        #[cfg(any(test, feature = "test-support"))]
        if self.fixture_containers.contains(&id) {
            return Some(Action::Open);
        }
        let assets = self
            .assets
            .as_ref()?
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let item = assets.index.get(u32::from(id))?;
        if item.container {
            Some(Action::Open)
        } else if item.multi_use {
            Some(Action::UseWith)
        } else if item.usable {
            Some(Action::Use)
        } else if item.unpassable {
            Some(Action::Look)
        } else {
            None
        }
    }
    #[cfg(bevy_shell)]
    pub(super) fn item_pickupable(&self, id: u16) -> bool {
        self.assets.as_ref().is_some_and(|assets| {
            assets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .index
                .get(u32::from(id))
                .is_some_and(|item| item.pickupable)
        })
    }
    pub(super) fn item_multi_use(&self, id: u16) -> bool {
        self.assets.as_ref().is_some_and(|assets| assets.lock().unwrap_or_else(PoisonError::into_inner).index.get(u32::from(id)).is_some_and(|a| a.multi_use))
    }
    pub(super) fn top_effect(&self, id: u32) -> bool {
        self.assets.as_ref().is_some_and(|assets| assets.lock().unwrap_or_else(PoisonError::into_inner).index.visual(id, false).is_some_and(|effect| effect.top_effect))
    }
    /// The shortest phase for every third of the phases, and all of them together.
    pub(super) fn effect_timing(&self, id: u32) -> Option<[std::time::Duration; 2]> {
        let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
        let effect = assets.index.visual(id, false)?;
        let fallback = if effect.id == 33 { 300 } else { 75 };
        let phases = (0..effect.phases as usize)
            .map(|phase| effect.phase_ms.get(phase).copied().unwrap_or(fallback));
        let shortest = u64::from(phases.clone().min()?) * u64::from((effect.phases / 3).max(1));
        let length: u64 = phases.map(u64::from).sum();
        Some([shortest, length].map(std::time::Duration::from_millis))
    }
    pub(super) fn visual_light(&self, id: u32, missile: bool, elapsed_ms: u64) -> Option<(u8, u8)> {
        let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
        let appearance = assets.index.visual(id, missile)?;
        if !missile { appearance.phase_at(elapsed_ms)?; }
        appearance.light.filter(|(level, _)| *level > 0)
    }
    pub(super) fn visual(
        &mut self,
        id: u32,
        missile: bool,
        elapsed: u64,
        vector: [i32; 2],
    ) -> Option<Vec<Draw>> {
        let phase = if missile {
            0
        } else {
            let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(phase) = assets.index.visual(id, false)?.phase_at(elapsed) else {
                return Some(Vec::new());
            };
            phase
        };
        self.visual_frame(id, missile, phase, vector)
    }
    fn visual_frame(
        &mut self,
        id: u32,
        missile: bool,
        phase: u32,
        vector: [i32; 2],
    ) -> Option<Vec<Draw>> {
        let assets = self.assets.clone()?;
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let Assets { index, sheets } = &mut *assets;
        let appearance = index.visual(id, missile)?;
        // Cache by the resolved artwork, never by unbounded map offsets.
        let variant = if missile {
            oteryn_client_assets::missile_direction(vector)
        } else {
            appearance.effect_pattern(vector)
        };
        let key = (id, missile, phase, variant);
        if let Some(draws) = self.visuals.get(&key) {
            return Some(draws.clone());
        }
        if self.visuals.len() >= 4096 {
            return None;
        }
        let entry = index
            .resolve_visual(sheets, id, missile, phase, vector)
            .ok()?;
        let cells: Vec<_> = entry
            .cells
            .iter()
            .map(|cell| {
                sheets
                    .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)
                    .ok()
                    .map(|rgba| ([cell.offset_x, cell.offset_y], rgba))
            })
            .collect::<Option<_>>()?;
        if self.count() + cells.len() > oteryn_renderer::world::MAX_CELLS {
            return None;
        }
        let draws: Vec<_> = cells
            .into_iter()
            .map(|(offset, rgba)| self.append(&rgba).map(|cell| Draw { cell, offset }))
            .collect::<Option<_>>()?;
        self.visuals.insert(key, draws.clone());
        Some(draws)
    }

    /// What an actor without an outfit looks like, `None` when that is not known.
    pub(super) fn disguise(
        &mut self,
        look: Option<&oteryn_session::Look>,
        clock_ms: u64,
    ) -> Option<Vec<Draw>> {
        match look? {
            oteryn_session::Look::EmptyOutfit => Some(self.shimmer(clock_ms).unwrap_or_default()),
            oteryn_session::Look::Item { definition_ref } => {
                self.item_look(*definition_ref, clock_ms)
            }
            oteryn_session::Look::Outfit { .. } => None,
        }
    }

    /// An invisible actor: the poof effect without its first and last phase, over and over.
    fn shimmer(&mut self, clock_ms: u64) -> Option<Vec<Draw>> {
        let phases = {
            let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
            assets.index.visual(INVISIBLE_EFFECT, false)?.phases
        };
        let shown = u64::from(phases.saturating_sub(2).max(1));
        let phase = ((clock_ms / INVISIBLE_PHASE_MS) % shown + 1).min(u64::from(phases) - 1);
        let mut draws = self.visual_frame(INVISIBLE_EFFECT, false, phase as u32, [0; 2])?;
        for draw in &mut draws {
            draw.offset = draw.offset.map(|at| at - DISPLACEMENT);
        }
        Some(draws)
    }

    /// Notes the sprite of an item definition. The look of an actor names only the definition;
    /// items on the map and on the ground name both.
    pub(super) fn note_item(&mut self, definition: u32, appearance: u16) {
        self.item_sprites.insert(definition, appearance);
    }

    fn item_look(&mut self, definition: u32, clock_ms: u64) -> Option<Vec<Draw>> {
        let appearance = *self.item_sprites.get(&definition)?;
        let assets = self.assets.clone()?;
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let Assets { index, sheets } = &mut *assets;
        let phase = index.get(u32::from(appearance))?.looped_phase(clock_ms);
        if let Some(draws) = self.item_looks.get(&(appearance, phase)) {
            return Some(draws.clone());
        }
        if self.item_looks.len() >= 1024 {
            return None;
        }
        let placement = oteryn_client_assets::Placement::at(0, 0, 7);
        let entry = index
            .resolve_phase(sheets, u32::from(appearance), placement, phase)
            .ok()?;
        let cells = entry
            .cells
            .iter()
            .map(|cell| {
                sheets
                    .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)
                    .ok()
                    .map(|rgba| ([cell.offset_x, cell.offset_y], rgba))
            })
            .collect::<Option<Vec<_>>>()?;
        if cells.is_empty() || self.count() + cells.len() > oteryn_renderer::world::MAX_CELLS {
            return None;
        }
        let draws = cells
            .into_iter()
            .map(|(offset, rgba)| self.append(&rgba).map(|cell| Draw { cell, offset }))
            .collect::<Option<Vec<_>>>()?;
        self.item_looks.insert((appearance, phase), draws.clone());
        Some(draws)
    }

    /// The displacement of an actor's own outfit, and the one its name, its bar and the tile
    /// that paints it follow: the one of its mount.
    pub(super) fn displacements(
        &self,
        look: Option<&oteryn_session::Look>,
        mount: u32,
    ) -> [[i32; 2]; 2] {
        let outfit = |look_type: u32| {
            let assets = self.assets.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner);
            let outfit = assets.index.outfit(look_type)?;
            Some([outfit.displacement_x as i32, outfit.displacement_y as i32])
        };
        let own = match look {
            Some(oteryn_session::Look::EmptyOutfit) => return [[DISPLACEMENT; 2]; 2],
            Some(oteryn_session::Look::Outfit { look_type, .. }) => {
                outfit(*look_type).unwrap_or_default()
            }
            _ => return [[0; 2]; 2],
        };
        let mounted = (mount != 0).then(|| outfit(mount)).flatten();
        [own, mounted.unwrap_or(own)]
    }

    /// How many tiles west and north a corpse covers.
    pub(super) fn lying(&self, appearance: u16) -> [i32; 2] {
        let Some(assets) = &self.assets else {
            return [0; 2];
        };
        let assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let Assets { index, sheets } = &*assets;
        index
            .get(u32::from(appearance))
            .map_or([0; 2], |appearance| appearance.lying_over(sheets))
    }
}

/// `CONST_ME_POFF`, which stands in for an invisible actor.
const INVISIBLE_EFFECT: u32 = 13;
const INVISIBLE_PHASE_MS: u64 = 75;
/// The displacement of an actor that has no outfit.
const DISPLACEMENT: i32 = 8;
