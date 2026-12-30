//! Reserve a whole set of volatile outputs before the offering transaction.
//! An existing live field keeps its original expiry on a repeat visit.
use super::*;

pub struct OfferingFields<'a> {
    callbacks: &'a Mutex<Arc<CallbackStates>>,
    entries: BTreeMap<TilePos, EntryId>,
    facts: EntryFacts,
}

impl BundleFacts {
    pub fn reserve_offering_fields(
        &self,
        positions: impl Iterator<Item = TilePos>,
        appearance: u16,
    ) -> Option<OfferingFields<'_>> {
        let mut facts = self.movement_item_facts(appearance)?;
        if facts.pickupable
            || crate::content::npc_catalogue::walk_terrain::damaging_field(u32::from(appearance))
                != Some(true)
        {
            return None;
        }
        facts.bound = true;
        let mut states = self.callbacks.lock().ok()?;
        let mut sequence = states.movement_sequence;
        let mut entries = BTreeMap::new();
        for pos in positions {
            if self.house_tile(pos) || states.position_reserved(pos) {
                return None;
            }
            if states.movement_items.get(&pos).is_some_and(|items| {
                items
                    .iter()
                    .any(|item| item.facts.appearance_id == appearance)
            }) {
                continue;
            }
            sequence = sequence.checked_add(1)?;
            if entries.insert(pos, EntryId::callback(sequence)?).is_some() {
                return None;
            }
        }
        if !states.has_capacity(2 * entries.len()) {
            return None;
        }
        let state = Arc::make_mut(&mut states);
        state.movement_sequence = sequence;
        state.reserved_positions.extend(entries.keys().copied());
        state.scene_reserved_capacity += entries.len();
        Some(OfferingFields {
            callbacks: &self.callbacks,
            entries,
            facts,
        })
    }
}

impl OfferingFields<'_> {
    fn release(&mut self, state: &mut CallbackStates, due: Option<u64>) {
        state.scene_reserved_capacity -= self.entries.len();
        for (pos, id) in std::mem::take(&mut self.entries) {
            state.reserved_positions.remove(&pos);
            if let Some(expiry) = due {
                state
                    .movement_items
                    .entry(pos)
                    .or_default()
                    .push(view::ComposedEntry {
                        source: view::EntrySource::Added(id),
                        facts: self.facts,
                    });
                state.timed_movement_items.insert((expiry, id.get()), pos);
            }
        }
    }

    pub fn publish(mut self, due: u64) {
        let mut states = self
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.release(Arc::make_mut(&mut states), Some(due));
    }
}

impl Drop for OfferingFields<'_> {
    fn drop(&mut self) {
        if !self.entries.is_empty() {
            let mut states = self
                .callbacks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.release(Arc::make_mut(&mut states), None);
        }
    }
}
