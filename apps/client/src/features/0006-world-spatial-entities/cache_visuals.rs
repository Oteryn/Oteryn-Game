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
        let assets = self.assets.clone()?;
        let mut assets = assets.lock().unwrap_or_else(PoisonError::into_inner);
        let Assets { index, sheets } = &mut *assets;
        let appearance = index.visual(id, missile)?;
        let phase = if missile {
            0
        } else {
            let Some(phase) = appearance.phase_at(elapsed) else {
                return Some(Vec::new());
            };
            phase
        };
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
}
