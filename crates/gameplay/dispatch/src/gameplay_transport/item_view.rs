//! ITEM-VIEW-1b: the server side of ITEM-MOVE-WIRE-0 §4 for one GameSession.
//!
//! - **Handles (§4.1).** Every item a session sees carries a handle from one counter per
//!   `GameSessionId`: monotonic, never reused. A handle is live while its item is in at least one
//!   of the session's views (domain 1 objects, domain 9, domain 11); when it leaves every view the
//!   entry is dropped, and an item that returns gets a new handle. Live handles are bounded by
//!   `ITEMV0-RL-03`. A handle is only a number from the counter: it never exposes an
//!   ItemInstanceId, placement key or row, which stay in the server-internal [`ItemKey`].
//! - **Views and revisions (§4.2).** Domain 9 shows the main backpack slot and its direct entries
//!   from `read_character_backpack`; domain 11 the one open corpse. Each delta carries the whole
//!   view. Revisions are monotonic per GameSession: every snapshot is above any revision the
//!   session has seen, and a revision advances before its write, so one that may have reached the
//!   client is never reused.
//! - **Continuity.** [`ItemViewContinuity`] (the handle counter, the two high-water revisions and
//!   the open corpse) travels in the session continuity on reconnect and channel transfer. The
//!   table itself does not: the next snapshot reissues fresh handles from the carried counter,
//!   and every older handle resolves to `STALE`.
//! - **Opening (§4.3).** `USE` with an item target opens a corpse in reach and writes nothing;
//!   [`corpse_open`] decides reach and the closing triggers.
//! - **Container tree (BAGS-WIRE-1).** With capability 14 the table has a fourth view, the
//!   containers and entries of domain 14 ([`super::container_view`]), and its bound is
//!   `ITEMV0-RL-03-CONTAINER-TREE`. Domain 14 carries its own high-water revision.
//! - **Map view (MAP-WIRE-2).** With capability 18 the table has a fifth view, the handle-bearing
//!   entries of domain 17 within `MAPW-RL-04` ([`super::world_map`]), and its bound adds 1,024:
//!   `ITEMV0-RL-03-MAP-VIEW`.
//! - **Taking (ITEM-MOVE-1).** Command 9 takes an entry of the open corpse ([`super::item_move`]);
//!   after the commit the corpse's domain 11 delta and the domain 9 delta follow.
//! - **Equipment (EQUIP-WIRE-1).** With capability 12 domain 9 also shows the occupied equipment
//!   slots in ascending slot order, each item with its handle; without it domain 9 never carries
//!   equipment.

#![cfg_attr(not(test), allow(dead_code))]

#[path = "corpse_open.rs"]
pub mod corpse_open;

use super::container_view::ViewCommandWindow;
use super::world_spatial::{
    ActorPosition, ENTITY_IDENTITY_BYTES, EntityDetail, WorldSpatialEntity,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CharacterBackpack;
pub use corpse_open::{CloseTrigger, OpenDecision, UseItemTarget};
use oteryn_protocol_oteryn::container_tree::{
    DELTA_TYPE_CONTAINER_VIEWS_V1, MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE,
    SNAPSHOT_TYPE_CONTAINER_VIEWS_V1, STATE_DOMAIN_CONTAINER_VIEWS,
};
use oteryn_protocol_oteryn::item_view::{
    CharacterInventory, DELTA_TYPE_CHARACTER_INVENTORY_V1, DELTA_TYPE_OPEN_CONTAINER_V1,
    EquipmentSlot, EquippedItem, ItemEntry, ItemHandle, MAX_LIVE_ITEM_HANDLES, OpenContainer,
    SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1, SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
    STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
    encode_character_inventory_with_appearances, encode_open_container_for,
};
use oteryn_protocol_oteryn::world_map::MAX_MAP_VIEW_HANDLES;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasherDefault, Hasher};
use std::num::NonZeroU32;
use tokio::time::Instant;

/// The server-internal identity of one viewed item. Never on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKey {
    /// A domain-1 object (a corpse or a ground item) by its channel-wide `EntityIdentity`.
    Entity([u8; ENTITY_IDENTITY_BYTES]),
    /// A live item instance: the main backpack, its entries and a corpse's entries, and a Ground
    /// item of the map view.
    Instance([u8; 16]),
    /// An interactive base entry of the map view, never an ItemInstance.
    /// Captured source-container handles permit observation; pickup still checks physical facts.
    MapBase {
        bundle_digest: [u8; 32],
        placement_key: u64,
        reset_epoch: u64,
    },
    /// An overlay-added volatile item of the map view, by its overlay entry id.
    MapAdded(u64),
    /// The current Character's read-only depot locker Inbox view.
    Inbox,
    /// A handle disclosed by an Inbox container view.
    InboxEntry([u8; 16]),
    /// An ephemeral tile browse view. It never names a durable item instance.
    BrowseField { x: i32, y: i32, floor: i16 },
}

/// One item of a view, with its server-internal key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewItem {
    pub appearance_id: u16,
    pub key: ItemKey,
    pub item_definition_ref: NonZeroU32,
    pub count: NonZeroU32,
    pub sub_type: u32,
}

/// Matches the world map's content-key binding, including provisional donor keys.
pub(super) fn appearance_of(definition: &TypedDefinitionRef) -> u16 {
    let key = &definition.production_key;
    crate::map::view::appearance_id(key, crate::map::palette_appearance(key).map(u32::from))
}

/// Domain 9's content: the main backpack slot and its direct entries in display order, and under
/// capability 12 the occupied equipment slots in ascending slot order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InventoryItems {
    pub main_backpack: Option<ViewItem>,
    pub entries: Vec<ViewItem>,
    pub equipment: Vec<(EquipmentSlot, ViewItem)>,
}

/// Domain 9's content from `read_character_backpack` (`durability/item_transfer.rs`).
/// `definition_ref` names each stored definition's wire `item_definition_ref`; `None` when a
/// definition has none or a stack is empty, which fails closed.
pub fn inventory_from_backpack(
    backpack: Option<&CharacterBackpack>,
    definition_ref: impl Fn(&TypedDefinitionRef) -> Option<NonZeroU32>,
) -> Option<InventoryItems> {
    let Some(backpack) = backpack else {
        return Some(InventoryItems::default());
    };
    let item = |item: &crate::durability::item_transfer::InventoryItem| {
        Some(ViewItem {
            appearance_id: appearance_of(&item.definition),
            key: ItemKey::Instance(item.item_instance_id),
            item_definition_ref: definition_ref(&item.definition)?,
            count: NonZeroU32::new(item.quantity)?,
            // I10a: a filled fluid container shows its fluid as the client sub-type.
            sub_type: backpack
                .fluids
                .get(&item.item_instance_id)
                .copied()
                .map_or(0, u32::from),
        })
    };
    Some(InventoryItems {
        main_backpack: Some(item(&backpack.backpack)?),
        entries: backpack
            .entries
            .iter()
            .map(|entry| item(&entry.item))
            .collect::<Option<_>>()?,
        equipment: Vec::new(),
    })
}

/// What the Channel owner observes for the item target of one `USE`: the actor's position and the
/// target, read together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTargetObservation {
    pub actor: ActorPosition,
    pub target: UseItemTarget<Vec<ViewItem>>,
}

/// The item view part of one GameSession's continuity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemViewContinuity {
    /// The last handle issued in this GameSession (0: none yet).
    pub handle_counter: u64,
    /// The highest domain 9 revision the session may have seen.
    pub inventory_revision: u64,
    /// The highest domain 11 revision the session may have seen.
    pub container_revision: u64,
    /// The open corpse. A reconnect snapshot reopens it only if it is still in reach.
    pub open_corpse: Option<ItemKey>,
    /// The highest domain 14 revision the session may have seen (capability 14). The views
    /// themselves close on every reconnect and transfer.
    pub views_revision: u64,
    /// `BAGS0-RL-04`: the GameSession's recent view commands (capability 14).
    pub view_commands: ViewCommandWindow,
    /// Proof of the last plain USE binding, retained across a rebuilt item view.
    pub(super) last_plain_use: Option<(u64, ItemHandle, [u8; 16])>,
}

impl ItemViewContinuity {
    pub(super) fn plain_use_binding(self, command_id: u64, handle: ItemHandle) -> Option<[u8; 16]> {
        let (original_command, original_handle, instance) = self.last_plain_use?;
        (original_command == command_id && original_handle == handle).then_some(instance)
    }

    /// A channel transfer closes the open corpse (§4.3) and carries the rest.
    pub const fn across_channel_transfer(self) -> Self {
        Self {
            open_corpse: None,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemViewError {
    /// More than `ITEMV0-RL-03` (with capability 14, `ITEMV0-RL-03-CONTAINER-TREE`) live handles;
    /// the view is left unchanged.
    LimitExceeded,
    /// The handle counter or a revision would wrap.
    Exhausted,
    /// The view does not encode (a bound or a repeated item).
    Encode,
}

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
pub struct KeyHasher(u64);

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

    pub fn live(&self) -> usize {
        self.by_key.len()
    }

    /// The item a handle names; `None` is `STALE`.
    pub fn resolve(&self, handle: ItemHandle) -> Option<ItemKey> {
        let slot = *self.by_handle.get(&handle)?;
        Some(self.slots[slot as usize].key)
    }

    pub(super) fn resolve_ground_use(&self, handle: ItemHandle) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        let admitted = match slot.key {
            ItemKey::Entity(_) => slot.views & (1 << View::Spatial as u8) != 0,
            ItemKey::Instance(_) => slot.views & (1 << View::Map as u8) != 0,
            _ => false,
        };
        admitted.then_some(slot.key)
    }

    /// Quick Loot command 6253 names a corpse on the ground or an item shown in the open corpse.
    pub(super) fn resolve_quick_loot_target(&self, handle: ItemHandle) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        let contained = slot.views & (1 << View::Container as u8) != 0;
        match slot.key {
            ItemKey::Entity(_) | ItemKey::Instance(_) if contained => Some(slot.key),
            _ => self.resolve_ground_use(handle),
        }
    }

    pub(super) fn resolve_inventory(&self, handle: ItemHandle) -> Option<[u8; 16]> {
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
    pub(super) fn resolve_on_map(&self, handle: ItemHandle) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        (slot.views & (1 << View::Map as usize) != 0).then_some(slot.key)
    }

    pub(super) fn resolve_for_rotate(&self, handle: ItemHandle) -> Option<ItemKey> {
        let slot = &self.slots[*self.by_handle.get(&handle)? as usize];
        let views = (1 << View::Map as usize) | (1 << View::Tree as usize);
        (slot.views & views != 0).then_some(slot.key)
    }

    /// The keys of `view` in key order.
    fn keys_of(&self, view: View) -> Vec<ItemKey> {
        let mut keys: Vec<ItemKey> = self.views[view as usize]
            .iter()
            .map(|slot| self.slots[*slot as usize].key)
            .collect();
        keys.sort_unstable();
        keys
    }

    /// Makes `keys` the content of `view`: an item new to every view gets the next handle, in the
    /// given order, and one that left every view is dropped. Over the bound nothing changes.
    pub fn replace(&mut self, view: View, keys: &[ItemKey]) -> Result<(), ItemViewError> {
        self.replace_undoable(view, keys).map(drop)
    }

    /// [`Self::replace`] that also returns what [`Self::rollback`] needs to take it back.
    fn replace_undoable(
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
    fn rollback(&mut self, undo: ReplaceUndo) {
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
struct ReplaceUndo {
    view: usize,
    last: u64,
    previous: Vec<u32>,
    removed: Vec<u32>,
    issued: Vec<u32>,
}

/// One domain of a snapshot: id, revision, snapshot type and payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemViewSnapshotDomain {
    pub domain_id: u32,
    pub revision: u64,
    pub snapshot_type: u32,
    pub payload: Vec<u8>,
}

/// One whole-view delta, emitted after the change it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemViewDelta {
    pub(super) npc_purchase_command_ids: Vec<u64>,
    pub domain_id: u32,
    pub from: u64,
    pub to: u64,
    pub delta_type: u32,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OpenCorpse {
    key: ItemKey,
    position: ActorPosition,
}

/// One connection's view of domains 9 and 11 and its handle table.
#[derive(Debug, Clone)]
pub struct SessionItemView {
    table: ItemHandleTable,
    inventory_revision: u64,
    container_revision: u64,
    views_revision: u64,
    view_commands: ViewCommandWindow,
    last_plain_use: Option<(u64, ItemHandle, [u8; 16])>,

    inventory: InventoryItems,
    /// A post-commit display read is retried on the existing visibility cadence.
    pub(super) inventory_refresh_pending: bool,
    pub(super) corpse_refresh_pending: bool,
    pending_npc_purchase_command_ids: Vec<u64>,
    pub(super) item_deadline_epoch: u64,
    open: Option<OpenCorpse>,
    open_entries: Vec<ViewItem>,
    /// The open corpse carried from the previous connection until the snapshot decides it.
    carried_open: Option<ItemKey>,
    /// Capability 12 is selected: domain 9 shows the equipment.
    equip_drop: bool,
    appearances: bool,
    /// Capability 514 is selected: domain 11 shows up to 48 corpse entries, otherwise 30.
    corpse_48: bool,
    /// WRITE-1: the last depot box opened by this connection. Observation data only:
    /// a text compositor must recheck locker reach and custody under its retained lane.
    /// Like container-tree views, this is deliberately absent from continuity.
    pub(super) open_depot: Option<(u16, u8)>,
    /// Exact native instances on the last shown depot page, never guessed from ordinals.
    /// These are historical selection data; writing must revalidate under its own lane.
    pub(super) depot_items: Vec<(u64, [u8; 16])>,
    /// Capability 510: scope of the last page's opaque withdrawal ordinals.
    pub(super) depot_selection: Option<(u16, u8, u32)>,
    /// A move reused a displayed ordinal. Only an explicit browse starts a fresh selection.
    pub(super) depot_withdraw_needs_browse: bool,
}

impl SessionItemView {
    /// The view of a new connection: no live handle, the counter and revisions carried.
    pub fn resume(continuity: ItemViewContinuity) -> Self {
        Self {
            table: ItemHandleTable::starting_after(continuity.handle_counter),
            inventory_revision: continuity.inventory_revision,
            container_revision: continuity.container_revision,
            views_revision: continuity.views_revision,
            view_commands: continuity.view_commands,
            last_plain_use: continuity.last_plain_use,

            inventory: InventoryItems::default(),
            inventory_refresh_pending: false,
            corpse_refresh_pending: false,
            pending_npc_purchase_command_ids: Vec::new(),
            item_deadline_epoch: 0,
            open: None,
            open_entries: Vec::new(),
            carried_open: continuity.open_corpse,
            equip_drop: false,
            appearances: false,
            corpse_48: false,
            open_depot: None,
            depot_items: Vec::new(),
            depot_selection: None,
            depot_withdraw_needs_browse: false,
        }
    }

    /// Reserve display ordinals from the session's non-reusing handle counter.
    /// They never enter the generic item-handle lookup table.
    pub(super) fn reserve_depot_ordinals(&mut self, entries: usize) -> Option<u64> {
        self.table.last = self.table.last.checked_add(entries as u64)?;
        Some(self.table.last)
    }

    pub fn continuity(&self) -> ItemViewContinuity {
        ItemViewContinuity {
            handle_counter: self.table.last_issued(),
            inventory_revision: self.inventory_revision,
            container_revision: self.container_revision,
            open_corpse: self.open.map(|open| open.key).or(self.carried_open),
            views_revision: self.views_revision,
            view_commands: self.view_commands,
            last_plain_use: self.last_plain_use,
        }
    }

    /// `BAGS0-RL-04`: whether one more view command of this GameSession fits the window.
    pub fn admit_view_command(&mut self, now: Instant) -> bool {
        self.view_commands.admit(now)
    }

    /// Capability 14 is selected: the handle bound becomes `ITEMV0-RL-03-CONTAINER-TREE`.
    pub fn with_container_tree(mut self) -> Self {
        self.table = self.table.with_container_tree();
        self
    }

    pub fn with_house_container_capacity(mut self) -> Self {
        self.table = self.table.with_house_container_capacity();
        self
    }
    pub fn with_browse_field(mut self) -> Self {
        self.table = self.table.with_browse_field();
        self
    }

    /// Capability 12 is selected: domain 9 shows the occupied equipment slots.
    pub const fn with_equip_drop(mut self) -> Self {
        self.equip_drop = true;
        self
    }

    pub const fn with_appearances(mut self) -> Self {
        self.appearances = true;
        self
    }

    pub const fn appearances(&self) -> bool {
        self.appearances
    }

    /// Capability 514 is selected: domain 11 shows up to 48 corpse entries.
    pub fn with_corpse_container_48(mut self) -> Self {
        self.corpse_48 = true;
        self.table = self.table.with_corpse_container_48();
        self
    }

    /// The corpse entries this session is shown: a session without capability 514 sees only the
    /// first 30, so it can neither receive nor take an entry beyond the legacy bound.
    fn shown_entries(&self, mut entries: Vec<ViewItem>) -> Vec<ViewItem> {
        entries.truncate(
            oteryn_protocol_oteryn::item_view::max_open_container_entries(self.corpse_48),
        );
        entries
    }

    pub const fn equip_drop(&self) -> bool {
        self.equip_drop
    }

    /// Whether `key` is the main backpack shown in domain 9.
    pub fn is_main_backpack(&self, key: &ItemKey) -> bool {
        self.inventory
            .main_backpack
            .is_some_and(|backpack| backpack.key == *key)
    }

    /// Whether `key` is a direct entry of the main backpack shown in domain 9.
    pub fn is_backpack_entry(&self, key: &ItemKey) -> bool {
        self.backpack_definition(key).is_some()
    }

    pub(super) fn backpack_definition(&self, key: &ItemKey) -> Option<NonZeroU32> {
        self.inventory
            .entries
            .iter()
            .find(|entry| entry.key == *key)
            .map(|entry| entry.item_definition_ref)
    }

    /// The slot domain 9 shows `key` in, if it is equipped.
    pub fn equipped_slot(&self, key: &ItemKey) -> Option<EquipmentSlot> {
        self.inventory
            .equipment
            .iter()
            .find(|(_, item)| item.key == *key)
            .map(|(slot, _)| *slot)
    }

    /// The item domain 9 shows in `slot`.
    pub fn equipped_item(&self, slot: EquipmentSlot) -> Option<ItemKey> {
        self.inventory
            .equipment
            .iter()
            .find(|(shown, _)| *shown == slot)
            .map(|(_, item)| item.key)
    }

    /// Capability 18 is selected: the handle bound adds `MAPW-RL-04` (`ITEMV0-RL-03-MAP-VIEW`).
    pub fn with_map_view(mut self) -> Self {
        self.table = self.table.with_map_view();
        self
    }

    /// Makes `keys` the handle-bearing entries of domain 17 and returns what `encode` builds from
    /// the updated table. When the keys are over the bound or the view does not encode, the table
    /// is left unchanged.
    pub fn map_view<T>(
        &mut self,
        keys: &[ItemKey],
        encode: impl FnOnce(&ItemHandleTable) -> Result<T, ItemViewError>,
    ) -> Result<T, ItemViewError> {
        let undo = self.table.replace_undoable(View::Map, keys)?;
        encode(&self.table).inspect_err(|_| self.table.rollback(undo))
    }

    /// The domain 14 snapshot of a new connection: no view open, above any revision the session
    /// has seen.
    pub fn views_snapshot(&mut self) -> Result<ItemViewSnapshotDomain, ItemViewError> {
        self.table.replace(View::Tree, &[])?;
        Ok(ItemViewSnapshotDomain {
            domain_id: STATE_DOMAIN_CONTAINER_VIEWS,
            revision: advance(&mut self.views_revision)?,
            snapshot_type: SNAPSHOT_TYPE_CONTAINER_VIEWS_V1,
            payload: Vec::new(),
        })
    }

    /// Makes `keys` the content of domain 14 and returns its whole-view delta, with the payload
    /// `encode` builds from the updated table. When the keys are over the bound or the views do
    /// not encode, nothing changes.
    pub fn tree_delta(
        &mut self,
        keys: &[ItemKey],
        encode: impl FnOnce(&ItemHandleTable) -> Result<Vec<u8>, ItemViewError>,
    ) -> Result<ItemViewDelta, ItemViewError> {
        let undo = self.table.replace_undoable(View::Tree, keys)?;
        let payload = match encode(&self.table) {
            Ok(payload) => payload,
            Err(error) => {
                self.table.rollback(undo);
                return Err(error);
            }
        };
        let from = self.views_revision;
        let to = match advance(&mut self.views_revision) {
            Ok(to) => to,
            Err(error) => {
                self.table.rollback(undo);
                return Err(error);
            }
        };
        Ok(ItemViewDelta {
            npc_purchase_command_ids: Vec::new(),
            domain_id: STATE_DOMAIN_CONTAINER_VIEWS,
            from,
            to,
            delta_type: DELTA_TYPE_CONTAINER_VIEWS_V1,
            payload,
        })
    }

    pub const fn table(&self) -> &ItemHandleTable {
        &self.table
    }

    /// The corpse carried from the previous connection, which the snapshot reopens only if it is
    /// still in reach.
    pub const fn carried_open_corpse(&self) -> Option<ItemKey> {
        self.carried_open
    }

    /// The item a handle names; `None` is `STALE`.
    pub fn resolve(&self, handle: ItemHandle) -> Option<ItemKey> {
        self.table.resolve(handle)
    }

    /// Item definition in the published inventory or open corpse.
    pub(super) fn projected_definition(&self, key: ItemKey) -> Option<NonZeroU32> {
        self.inventory
            .main_backpack
            .iter()
            .chain(&self.inventory.entries)
            .chain(self.inventory.equipment.iter().map(|(_, item)| item))
            .chain(&self.open_entries)
            .find(|item| item.key == key)
            .map(|item| item.item_definition_ref)
    }

    pub(super) fn remember_plain_use(&mut self, command_id: u64, handle: ItemHandle) {
        if self
            .last_plain_use
            .is_none_or(|(original, _, _)| command_id > original)
            && let Some(ItemKey::Instance(instance)) = self.resolve(handle)
        {
            self.last_plain_use = Some((command_id, handle, instance));
        }
    }

    /// The domain 1 objects of a spatial snapshot or delta: each gets its handle (§4.1).
    pub fn attach_spatial_handles(
        &mut self,
        entities: &mut [WorldSpatialEntity],
    ) -> Result<(), ItemViewError> {
        let keys: Vec<ItemKey> = entities
            .iter()
            .filter(|entity| {
                matches!(
                    entity.detail,
                    EntityDetail::Object { .. } | EntityDetail::ObjectWithAppearance { .. }
                )
            })
            .map(|entity| ItemKey::Entity(entity.entity.identity))
            .collect();
        self.table.replace(View::Spatial, &keys)?;
        for entity in entities {
            let key = ItemKey::Entity(entity.entity.identity);
            if let EntityDetail::Object { item_handle, .. }
            | EntityDetail::ObjectWithAppearance { item_handle, .. } = &mut entity.detail
            {
                *item_handle = self.table.handle(&key);
            }
        }
        Ok(())
    }

    /// The domain 9 and 11 snapshot of a new connection, each above any revision the session has
    /// seen. `reopen` is the observation of [`Self::carried_open_corpse`]: it is shown again only
    /// while it is a corpse in reach; otherwise domain 11 is empty.
    pub fn snapshot(
        &mut self,
        inventory: InventoryItems,
        reopen: Option<ItemTargetObservation>,
    ) -> Result<[ItemViewSnapshotDomain; 2], ItemViewError> {
        let carried = self.carried_open.take();
        let inventory_payload = self.set_inventory(inventory)?;
        let (open, entries) = match (carried, reopen) {
            (
                Some(key),
                Some(ItemTargetObservation {
                    actor,
                    target: UseItemTarget::Corpse { position, contents },
                }),
            ) if corpse_open::within_reach(actor, position) => {
                (Some(OpenCorpse { key, position }), contents)
            }
            _ => (None, Vec::new()),
        };
        let container_payload = self.set_container(open, entries)?;
        let inventory_revision = advance(&mut self.inventory_revision)?;
        let container_revision = advance(&mut self.container_revision)?;
        Ok([
            ItemViewSnapshotDomain {
                domain_id: STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: inventory_revision,
                snapshot_type: SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                payload: inventory_payload,
            },
            ItemViewSnapshotDomain {
                domain_id: STATE_DOMAIN_OPEN_CONTAINER,
                revision: container_revision,
                snapshot_type: SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                payload: container_payload,
            },
        ])
    }

    pub(super) fn defer_move_projection(&mut self) {
        self.inventory_refresh_pending = true;
        self.corpse_refresh_pending = self.open.is_some();
    }

    pub(super) fn npc_purchase_attribution_full(&self) -> bool {
        self.pending_npc_purchase_command_ids.len()
            >= oteryn_protocol_oteryn::MAX_NPC_PURCHASE_COMMAND_IDS
    }

    pub(super) fn record_npc_purchase(&mut self, command_id: u64) {
        self.pending_npc_purchase_command_ids.push(command_id);
    }

    /// The domain 9 delta after a durable commit that may have changed the backpack; `None` when
    /// the view is unchanged and no committed NPC purchase needs attribution.
    pub fn inventory_committed(
        &mut self,
        inventory: InventoryItems,
    ) -> Result<Option<ItemViewDelta>, ItemViewError> {
        if inventory == self.inventory && self.pending_npc_purchase_command_ids.is_empty() {
            return Ok(None);
        }
        let payload = self.set_inventory(inventory)?;
        let from = self.inventory_revision;
        let to = advance(&mut self.inventory_revision)?;
        Ok(Some(ItemViewDelta {
            npc_purchase_command_ids: std::mem::take(&mut self.pending_npc_purchase_command_ids),
            domain_id: STATE_DOMAIN_CHARACTER_INVENTORY,
            from,
            to,
            delta_type: DELTA_TYPE_CHARACTER_INVENTORY_V1,
            payload,
        }))
    }

    /// The open corpse's key while its handle is also present in the world-map view.
    pub(super) fn open_map_corpse(&self) -> Option<ItemKey> {
        let key = self.open?.key;
        self.table.resolve_on_map(self.table.handle(&key)?)
    }

    /// The open corpse when `key` is one of its entries; `None` for any other item.
    pub fn open_corpse_of(&self, key: &ItemKey) -> Option<ItemKey> {
        let open = self.open?;
        self.open_entries
            .iter()
            .any(|item| item.key == *key)
            .then_some(open.key)
    }

    /// The domain 11 delta after a durable commit that may have changed the open corpse,
    /// decided on the Channel owner's observation of it: the corpse in reach shows its contents
    /// now; gone, out of reach or not observed, it closes. `None` when nothing is open or the view
    /// is unchanged.
    pub fn open_corpse_committed(
        &mut self,
        observation: Option<ItemTargetObservation>,
    ) -> Result<Option<ItemViewDelta>, ItemViewError> {
        let Some(open) = self.open else {
            return Ok(None);
        };
        let (next, entries) = match observation {
            Some(ItemTargetObservation {
                actor,
                target: UseItemTarget::Corpse { position, contents },
            }) if corpse_open::within_reach(actor, position) => (
                Some(OpenCorpse {
                    key: open.key,
                    position,
                }),
                contents,
            ),
            _ => (None, Vec::new()),
        };
        let entries = self.shown_entries(entries);
        if next == self.open && entries == self.open_entries {
            return Ok(None);
        }
        self.container_delta(next, entries).map(Some)
    }

    /// One `USE` with an item target (§4.3), decided on the Channel owner's observation of the key
    /// the handle resolved to. Opening another corpse replaces the open one; the domain 11 delta
    /// follows the `COMMITTED` result. Nothing is written.
    pub fn open(
        &mut self,
        key: ItemKey,
        observation: ItemTargetObservation,
    ) -> Result<(OpenDecision, Option<ItemViewDelta>), ItemViewError> {
        let decision = corpse_open::decide_open(observation.actor, &observation.target);
        let UseItemTarget::Corpse { position, contents } = observation.target else {
            return Ok((decision, None));
        };
        if decision != OpenDecision::Open {
            return Ok((decision, None));
        }
        let delta = self.container_delta(Some(OpenCorpse { key, position }), contents)?;
        Ok((decision, Some(delta)))
    }

    /// Closes the open corpse when `trigger` closes it (§4.3): the domain 11 delta to an empty
    /// view, or `None` when nothing closed.
    pub fn close(
        &mut self,
        trigger: &CloseTrigger<ItemKey>,
    ) -> Result<Option<ItemViewDelta>, ItemViewError> {
        let Some(open) = self.open else {
            return Ok(None);
        };
        if !corpse_open::closes(&open.key, open.position, trigger) {
            return Ok(None);
        }
        self.container_delta(None, Vec::new()).map(Some)
    }

    fn container_delta(
        &mut self,
        open: Option<OpenCorpse>,
        entries: Vec<ViewItem>,
    ) -> Result<ItemViewDelta, ItemViewError> {
        let payload = self.set_container(open, entries)?;
        let from = self.container_revision;
        let to = advance(&mut self.container_revision)?;
        Ok(ItemViewDelta {
            npc_purchase_command_ids: Vec::new(),
            domain_id: STATE_DOMAIN_OPEN_CONTAINER,
            from,
            to,
            delta_type: DELTA_TYPE_OPEN_CONTAINER_V1,
            payload,
        })
    }

    fn set_inventory(&mut self, inventory: InventoryItems) -> Result<Vec<u8>, ItemViewError> {
        let keys: Vec<ItemKey> = inventory
            .main_backpack
            .iter()
            .chain(&inventory.entries)
            .chain(inventory.equipment.iter().map(|(_, item)| item))
            .map(|item| item.key)
            .collect();
        let undo = self.table.replace_undoable(View::Inventory, &keys)?;
        let encode = || {
            let entry = |item: &ViewItem| self.entry(item);
            let view = CharacterInventory {
                main_backpack: inventory.main_backpack.as_ref().map(entry).transpose()?,
                entries: inventory
                    .entries
                    .iter()
                    .map(entry)
                    .collect::<Result<_, _>>()?,
                equipment: inventory
                    .equipment
                    .iter()
                    .map(|(slot, item)| {
                        Ok(EquippedItem {
                            slot: *slot,
                            item: entry(item)?,
                        })
                    })
                    .collect::<Result<_, _>>()?,
            };
            encode_character_inventory_with_appearances(&view, self.equip_drop, self.appearances)
                .map_err(|_| ItemViewError::Encode)
        };
        match encode() {
            Ok(payload) => {
                self.inventory = inventory;
                Ok(payload)
            }
            Err(error) => {
                self.table.rollback(undo);
                Err(error)
            }
        }
    }

    fn set_container(
        &mut self,
        open: Option<OpenCorpse>,
        entries: Vec<ViewItem>,
    ) -> Result<Vec<u8>, ItemViewError> {
        let entries = self.shown_entries(entries);
        let keys: Vec<ItemKey> = open
            .iter()
            .map(|open| open.key)
            .chain(entries.iter().map(|item| item.key))
            .collect();
        let previous = self.table.keys_of(View::Container);
        self.table.replace(View::Container, &keys)?;
        let view = OpenContainer {
            container_handle: open.and_then(|open| self.table.handle(&open.key)),
            entries: entries
                .iter()
                .map(|item| self.entry(item))
                .collect::<Result<_, _>>()?,
        };
        match encode_open_container_for(&view, self.appearances, self.corpse_48) {
            Ok(payload) => {
                self.open = open;
                self.open_entries = entries;
                Ok(payload)
            }
            Err(_) => {
                let _ = self.table.replace(View::Container, &previous);
                Err(ItemViewError::Encode)
            }
        }
    }

    fn entry(&self, item: &ViewItem) -> Result<ItemEntry, ItemViewError> {
        Ok(ItemEntry {
            appearance_id: item.appearance_id,
            handle: self.table.handle(&item.key).ok_or(ItemViewError::Encode)?,
            item_definition_ref: item.item_definition_ref,
            count: item.count,
            sub_type: item.sub_type,
        })
    }
}

/// Advances one revision before its write (FND-02 §15).
fn advance(revision: &mut u64) -> Result<u64, ItemViewError> {
    *revision = revision.checked_add(1).ok_or(ItemViewError::Exhausted)?;
    Ok(*revision)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_view_tests.rs"]
mod tests;
