impl MapFacts for BundleFacts {
    fn base_ground_pushable(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        depths: &[u8],
        definition: NonZeroU32,
    ) -> bool {
        self.flat_ground_pushable(pos, ordinal, id, depths, definition)
    }

    fn base_ground_speed(&self, pos: TilePos, tile: TileView<'_>) -> u16 {
        self.callbacks.lock().map_or(0, |callbacks| {
            self.projected_base_ground_speed(&callbacks, pos, tile)
        })
    }
    fn phase_tile(&self, pos: TilePos) -> Result<Option<view::ComposedTile>, view::ViewError> {
        Ok(self
            .callbacks
            .lock()
            .map_err(|_| view::ViewError::MissingFacts)?
            .phase_composition(pos, self))
    }
    fn movement_item(&self, id: u64) -> Option<(TilePos, EntryId)> {
        self.callbacks.lock().ok()?.movement_item(id)
    }
    fn movement_items(&self, pos: TilePos) -> Vec<view::ComposedEntry> {
        self.callbacks
            .lock()
            .ok()
            .and_then(|s| s.movement_items.get(&pos).cloned())
            .unwrap_or_default()
    }
    fn base_text(&self, key: u64) -> Option<&str> {
        let found = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()?;
        self.placements[found].1.attrs.text.as_deref()
    }
    fn base_entry(&self, pos: TilePos, ordinal: u8, id: u32) -> Option<EntryFacts> {
        if let Some((_, facts)) = self
            .callbacks
            .lock()
            .ok()?
            .changed
            .get(&placement_key(pos, ordinal)?)
        {
            return Some(*facts);
        }
        if let Some(entry) = self.callbacks.lock().ok()?.phase_entry(pos, ordinal) {
            return entry;
        }
        let rotations = self.rotations.lock().ok()?;
        self.entry(pos, ordinal, id, None, &rotations)
    }

    fn added_entry(&self, _item: &AddedItem) -> Option<EntryFacts> {
        None
    }

    fn house_tile(&self, pos: TilePos) -> bool {
        self.houses
            .binary_search_by_key(&pos, |(tile, _)| *tile)
            .is_ok()
    }

    fn base_hidden(&self, key: u64) -> bool {
        self.callbacks
            .lock()
            .map_or(true, |s| s.hidden.contains(&key))
    }

    fn object_revision(&self, placement_key: u64) -> u64 {
        if let Ok(s) = self.callbacks.lock()
            && let Some((r, _)) = s.changed.get(&placement_key)
        {
            return *r;
        }
        if let Ok(s) = self.callbacks.lock()
            && let Some(revision) = s.phase_revision(placement_key)
        {
            return revision;
        }
        self.rotations.lock().map_or(u64::MAX, |states| {
            states.get(&placement_key).map_or_else(
                || self.doors.revision(placement_key),
                |(revision, _)| *revision,
            )
        })
    }
}

/// [`BundleFacts`] with the door states of one read ([`BundleFacts::pinned`]).
pub struct PinnedFacts<'a> {
    callbacks: Option<Arc<CallbackStates>>,
    facts: &'a BundleFacts,
    doors: DoorStates,
    rotations: Option<Arc<RotationStates>>,
}

impl MapFacts for PinnedFacts<'_> {
    fn base_ground_pushable(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
        depths: &[u8],
        definition: NonZeroU32,
    ) -> bool {
        self.facts
            .flat_ground_pushable(pos, ordinal, id, depths, definition)
    }

    fn base_ground_speed(&self, pos: TilePos, tile: TileView<'_>) -> u16 {
        self.callbacks.as_ref().map_or(0, |callbacks| {
            self.facts.projected_base_ground_speed(callbacks, pos, tile)
        })
    }
    fn phase_tile(&self, pos: TilePos) -> Result<Option<view::ComposedTile>, view::ViewError> {
        Ok(self
            .callbacks
            .as_ref()
            .ok_or(view::ViewError::MissingFacts)?
            .phase_composition(pos, self.facts))
    }
    fn movement_item(&self, id: u64) -> Option<(TilePos, EntryId)> {
        self.callbacks.as_ref()?.movement_item(id)
    }
    fn movement_items(&self, pos: TilePos) -> Vec<view::ComposedEntry> {
        self.callbacks
            .as_ref()
            .and_then(|s| s.movement_items.get(&pos).cloned())
            .unwrap_or_default()
    }
    fn base_text(&self, key: u64) -> Option<&str> {
        self.facts.base_text(key)
    }
    fn base_entry(&self, pos: TilePos, ordinal: u8, id: u32) -> Option<EntryFacts> {
        if let Some((_, facts)) = self
            .callbacks
            .as_ref()?
            .changed
            .get(&placement_key(pos, ordinal)?)
        {
            return Some(*facts);
        }
        if let Some(entry) = self.callbacks.as_ref()?.phase_entry(pos, ordinal) {
            return entry;
        }
        self.facts.entry(
            pos,
            ordinal,
            id,
            Some(&self.doors),
            self.rotations.as_deref()?,
        )
    }

    fn added_entry(&self, item: &AddedItem) -> Option<EntryFacts> {
        self.facts.added_entry(item)
    }

    fn house_tile(&self, pos: TilePos) -> bool {
        self.facts.house_tile(pos)
    }

    fn base_hidden(&self, key: u64) -> bool {
        self.callbacks
            .as_ref()
            .is_none_or(|s| s.hidden.contains(&key))
    }

    fn object_revision(&self, placement_key: u64) -> u64 {
        if let Some(s) = &self.callbacks
            && let Some((r, _)) = s.changed.get(&placement_key)
        {
            return *r;
        }
        if let Some(s) = &self.callbacks
            && let Some(revision) = s.phase_revision(placement_key)
        {
            return revision;
        }
        self.rotations.as_ref().map_or(u64::MAX, |states| {
            states.get(&placement_key).map_or_else(
                || {
                    self.facts
                        .doors
                        .revision_in(placement_key, Some(&self.doors))
                },
                |(revision, _)| *revision,
            )
        })
    }
}
