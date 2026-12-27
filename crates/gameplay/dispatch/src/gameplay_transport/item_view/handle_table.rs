use super::{ItemKey, ItemViewError};
use oteryn_protocol_oteryn::container_tree::MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE;
use oteryn_protocol_oteryn::item_view::{ItemHandle, MAX_LIVE_ITEM_HANDLES};
use oteryn_protocol_oteryn::world_map::MAX_MAP_VIEW_HANDLES;
use std::collections::{HashMap, hash_map::Entry};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Spatial = 0,
    Inventory = 1,
    Container = 2,
    /// Domain 14, capability 14 only.
    Tree = 3,
    /// Domain 17, capability 18 only.
    Map = 4,
}

/// A fixed, unkeyed multiply-rotate hasher (the FxHash step) for the handle table's
/// server-internal keys: handles and keys are issued by the server, never chosen by a client, and
/// the table is bounded by `ITEMV0-RL-03-*`, so a keyed hasher buys nothing here.
#[derive(Debug, Clone, Copy, Default)]
struct KeyHasher(u64);

impl KeyHasher {
    const fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.add(u64::from_le_bytes(word));
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.add(u64::from(value));
    }

    fn write_u32(&mut self, value: u32) {
        self.add(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }

    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }

    fn finish(&self) -> u64 {
        // The multiply leaves the low bits weakest; the table indexes by them.
        self.0.rotate_left(26)
    }
}

type KeyMap<K, V> = HashMap<K, V, BuildHasherDefault<KeyHasher>>;

/// One slot of the handle table: a live key, its handle and the views that hold it, one bit per
/// [`View`]. A free slot holds no view.
#[derive(Debug, Clone, Copy)]
struct Slot {
    key: ItemKey,
    handle: ItemHandle,
    views: u8,
}

/// Marks a key of the next content while [`ItemHandleTable::replace`] runs.
const NEXT: u8 = 1 << 7;

/// The session's handle table (§4.1): a slot per live key, found by key and by handle.
#[derive(Debug, Clone, Default)]
pub struct ItemHandleTable {
    last: u64,
    /// The slots of each view, without repeats, in the order the keys were first given.
    views: [Vec<u32>; 5],
    /// Capability 14 is selected: the bound is `ITEMV0-RL-03-CONTAINER-TREE`.
    container_tree: bool,
    /// Capability 230 extends only browse pages to 30 entries.
    browse_field: bool,
    /// Supplementary capability446 permits25-entry House container views.
    house_capacity_v2: bool,
    /// Capability 18 is selected: the bound adds `MAPW-RL-04`.
    map_view: bool,
    /// Capability 514 is selected: the bound adds the 18 extra domain-11 entries.
    corpse_48: bool,
    slots: Vec<Slot>,
    free: Vec<u32>,
    by_key: KeyMap<ItemKey, u32>,
    by_handle: KeyMap<ItemHandle, u32>,
}

impl ItemHandleTable {
    /// An empty table whose next handle follows `last`.
    pub fn starting_after(last: u64) -> Self {
        Self {
            last,
            ..Self::default()
        }
    }

    pub const fn with_house_container_capacity(mut self) -> Self {
        self.container_tree = true;
        self.house_capacity_v2 = true;
        self
    }
    /// The table of a session that selected capability 14.
    pub const fn with_container_tree(mut self) -> Self {
        self.container_tree = true;
        self
    }

    /// The table of a session that selected capability 18.
    pub const fn with_map_view(mut self) -> Self {
        self.map_view = true;
        self
    }

    /// The table of a session that selected capability 514.
    pub const fn with_corpse_container_48(mut self) -> Self {
        self.corpse_48 = true;
        self
    }

    pub const fn with_browse_field(mut self) -> Self {
        self.container_tree = true;
        self.browse_field = true;
        self
    }

    /// The bound of this session's live handles.
    pub const fn limit(&self) -> usize {
        let base = if self.browse_field {
            oteryn_protocol_oteryn::browse_field::MAX_LIVE_ITEM_HANDLES_BROWSE_FIELD
        } else if self.house_capacity_v2 {
            oteryn_protocol_oteryn::container_tree::MAX_LIVE_ITEM_HANDLES_HOUSE_CONTAINER_TREE
        } else if self.container_tree {
            MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE
        } else {
            MAX_LIVE_ITEM_HANDLES
        };
        let base = if self.corpse_48 {
            base + oteryn_protocol_oteryn::item_view::MAX_CORPSE_CONTAINER_48_EXTRA_HANDLES
        } else {
            base
        };
        if self.map_view {
            base + MAX_MAP_VIEW_HANDLES
        } else {
            base
        }
    }

    pub const fn last_issued(&self) -> u64 {
        self.last
    }

    /// Reserve display ordinals without adding them to the live handle table.
    pub(super) fn reserve_ordinals(&mut self, count: usize) -> Option<u64> {
        self.last = self.last.checked_add(count as u64)?;
        Some(self.last)
    }

    pub fn live(&self) -> usize {
        self.by_key.len()
    }

    /// The item a handle names; `None` is `STALE`.
    pub fn resolve(&self, handle: ItemHandle) -> Option<ItemKey> {
        let slot = *self.by_handle.get(&handle)?;
        Some(self.slots[slot as usize].key)
    }

    pub(in crate::gameplay_transport) fn resolve_ground_use(
        &self,
        handle: ItemHandle,
    ) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        let admitted = match slot.key {
            ItemKey::Entity(_) => slot.views & (1 << View::Spatial as u8) != 0,
            ItemKey::Instance(_) => slot.views & (1 << View::Map as u8) != 0,
            _ => false,
        };
        admitted.then_some(slot.key)
    }

    /// Quick Loot command 6253 names a corpse on the ground or an item shown in the open corpse.
    pub(in crate::gameplay_transport) fn resolve_quick_loot_target(
        &self,
        handle: ItemHandle,
    ) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        let contained = slot.views & (1 << View::Container as u8) != 0;
        match slot.key {
            ItemKey::Entity(_) | ItemKey::Instance(_) if contained => Some(slot.key),
            _ => self.resolve_ground_use(handle),
        }
    }

    pub(in crate::gameplay_transport) fn resolve_inventory(
        &self,
        handle: ItemHandle,
    ) -> Option<[u8; 16]> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        match slot.key {
            ItemKey::Instance(id) if slot.views & (1 << View::Inventory as u8) != 0 => Some(id),
            _ => None,
        }
    }

    pub fn handle(&self, key: &ItemKey) -> Option<ItemHandle> {
        let slot = *self.by_key.get(key)?;
        Some(self.slots[slot as usize].handle)
    }

    /// A carried instance cannot enter the map-item owner through a handle
    /// issued by its inventory or an open container.
    pub(in crate::gameplay_transport) fn resolve_on_map(
        &self,
        handle: ItemHandle,
    ) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        (slot.views & (1 << View::Map as usize) != 0).then_some(slot.key)
    }

    pub(in crate::gameplay_transport) fn resolve_for_rotate(
        &self,
        handle: ItemHandle,
    ) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        let views = (1 << View::Map as usize) | (1 << View::Tree as usize);
        (slot.views & views != 0).then_some(slot.key)
    }

    /// The keys of `view` in key order.
    /// Makes `keys` the content of `view`: an item new to every view gets the next handle, in the
    /// given order, and one that left every view is dropped. Over the bound nothing changes.
    pub fn replace(&mut self, view: View, keys: &[ItemKey]) -> Result<(), ItemViewError> {
        self.replace_undoable(view, keys).map(drop)
    }

    /// [`Self::replace`] that also returns what [`Self::rollback`] needs to take it back.
    pub(super) fn replace_undoable(
        &mut self,
        view: View,
        keys: &[ItemKey],
    ) -> Result<ReplaceUndo, ItemViewError> {
        let index = view as usize;
        let bit = 1 << index;
        let mut undo = ReplaceUndo {
            view: index,
            last: self.last,
            previous: Vec::new(),
            removed: Vec::new(),
            issued: Vec::new(),
        };
        // Mark every key of the next content; a key new to every view gets the next handle.
        let mut next = Vec::with_capacity(keys.len());
        let mut exhausted = false;
        for key in keys {
            match self.by_key.entry(*key) {
                Entry::Occupied(entry) => {
                    let slot = *entry.get();
                    let views = &mut self.slots[slot as usize].views;
                    if *views & NEXT == 0 {
                        *views |= NEXT;
                        next.push(slot);
                    }
                }
                Entry::Vacant(entry) => {
                    let Some(handle) = self.last.checked_add(1).and_then(ItemHandle::new) else {
                        exhausted = true;
                        break;
                    };
                    self.last = handle.get();
                    let fresh = Slot {
                        key: *key,
                        handle,
                        views: NEXT,
                    };
                    let slot = match self.free.pop() {
                        Some(slot) => {
                            self.slots[slot as usize] = fresh;
                            slot
                        }
                        None => {
                            self.slots.push(fresh);
                            (self.slots.len() - 1) as u32
                        }
                    };
                    entry.insert(slot);
                    self.by_handle.insert(handle, slot);
                    undo.issued.push(slot);
                    next.push(slot);
                }
            }
        }
        if exhausted {
            for slot in &next {
                self.slots[*slot as usize].views &= !NEXT;
            }
            self.drop_issued(&undo.issued);
            self.last = undo.last;
            return Err(if self.live_after(index, keys) > self.limit() {
                ItemViewError::LimitExceeded
            } else {
                ItemViewError::Exhausted
            });
        }
        // A key that left this view and is in no other is dropped.
        for slot in &self.views[index] {
            let entry = &mut self.slots[*slot as usize];
            if entry.views & NEXT != 0 {
                continue;
            }
            entry.views &= !bit;
            if entry.views == 0 {
                self.by_key.remove(&entry.key);
                self.by_handle.remove(&entry.handle);
                self.free.push(*slot);
                undo.removed.push(*slot);
            }
        }
        for slot in &next {
            let views = &mut self.slots[*slot as usize].views;
            *views = *views & !NEXT | bit;
        }
        undo.previous = std::mem::replace(&mut self.views[index], next);
        if self.by_key.len() > self.limit() {
            self.rollback(undo);
            return Err(ItemViewError::LimitExceeded);
        }
        Ok(undo)
    }

    /// The live handles after `keys` became the content of view `index`.
    fn live_after(&self, index: usize, keys: &[ItemKey]) -> usize {
        let mut live: KeyMap<ItemKey, ()> = keys.iter().map(|key| (*key, ())).collect();
        for (other, slots) in self.views.iter().enumerate() {
            if other != index {
                for slot in slots {
                    live.insert(self.slots[*slot as usize].key, ());
                }
            }
        }
        live.len()
    }

    /// Frees the slots `issued` holds, newest last.
    fn drop_issued(&mut self, issued: &[u32]) {
        for slot in issued.iter().rev() {
            let entry = &mut self.slots[*slot as usize];
            entry.views = 0;
            self.by_key.remove(&entry.key);
            self.by_handle.remove(&entry.handle);
            self.free.push(*slot);
        }
    }

    /// Takes back the [`Self::replace_undoable`] that made `undo`, which must be the last change.
    pub(super) fn rollback(&mut self, undo: ReplaceUndo) {
        let bit = 1 << undo.view;
        for slot in &self.views[undo.view] {
            self.slots[*slot as usize].views &= !bit;
        }
        // The dropped slots are the last freed and still hold their key and handle.
        self.free.truncate(self.free.len() - undo.removed.len());
        for slot in &undo.removed {
            let entry = &self.slots[*slot as usize];
            self.by_key.insert(entry.key, *slot);
            self.by_handle.insert(entry.handle, *slot);
        }
        self.drop_issued(&undo.issued);
        for slot in &undo.previous {
            self.slots[*slot as usize].views |= bit;
        }
        self.views[undo.view] = undo.previous;
        self.last = undo.last;
    }
}

/// What taking back one `replace` needs.
pub(super) struct ReplaceUndo {
    view: usize,
    last: u64,
    previous: Vec<u32>,
    removed: Vec<u32>,
    issued: Vec<u32>,
}
