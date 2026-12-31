//! MAP-DOOR-1: production doors of a bundle World (decision
//! `OTERYN_GAME_WORLD_INTERACTION0_DOORS_LEVERS_FIELDS_AND_WORLD_CLOCK_DECISION` §4, MAP track
//! packets §1.2).
//!
//! A placed door uses a closed/open pair or a key-door triple from the Game-owned door
//! registry ([`super::door_registry`]). Its state is scope-ephemeral and per Channel: a
//! restart restores the authored closed/locked predicate. [`DoorBook`] keeps the current
//! locked, closed or open appearance beside the immutable base, with a transition count
//! as its object revision and a matching solid predicate.
//!
//! Key doors also admit their source action binding. Direct USE refuses locked appearances
//! and the reserved bindings 101/1001; matching key USE-WITH can unlock or lock them.
//! Level and quest doors retain their own predicates. Registered open counterparts retain
//! their authored pose; house doors stay outside this book.

oteryn_gameplay_world_change::content_constants! {
    "../../../../../content/movement/walkback.json",
    containers: [u16; 11],
    actions: [u16; 8],
    furniture: (u16,u16),
    lock_actions: [u16; 2],
}

const LOCK_ACTION: u16 = FACTS.lock_actions[0];
const ALT_LOCK_ACTION: u16 = FACTS.lock_actions[1];

#[path = "door/key_use_observation.rs"]
mod key_use_observation;

const KEY_OPENING_PENDING: u64 = 3;
pub use key_use_observation::{KeyDoorOpening, KeyDoorOpeningDecision};

pub use super::door_registry::open_of;
use super::overlay::TilePos;
use super::view::EntryFacts;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The palette key of the open item that pairs with the closed door `key` (the key names Item id
/// `closed` as its trailing digits): the same key with `open` in place of `closed`.
pub fn open_key(key: &str, closed: u32, open: u32) -> Option<String> {
    let prefix = key.strip_suffix(closed.to_string().as_str())?;
    Some(format!("{prefix}{open}"))
}

/// What a bundle palette Item entry is as a door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteDoor {
    /// Not a plain closed door.
    No,
    /// A plain closed door whose open item the item index does not serve: it stays sealed.
    Sealed,
    /// A qualified closed or locked door and the facts of its open item.
    Pair {
        open: EntryFacts,
        closed_solid: bool,
        open_solid: bool,
        key_door: bool,
        key_forms: Option<[EntryFacts; 2]>,
        locked: bool,
        close_pose: Option<EntryFacts>,
        starts_open: bool,
    },
}

/// A per-player prerequisite supplied by an open source door or by quest furniture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorEntryRequirement {
    MissingAction,
    Level(u32),
    Storage(u16),
    /// Quest furniture that a player may touch but never stand on.
    WalkBack,
}

/// Whether furniture `appearance` sends a player back who steps on it (Crystal
/// data-global/scripts/movements/others/walkback.lua). A plain container is walkable; one that the
/// map binds to a quest by a unique id or by one of the special actions is not.
pub(super) fn walks_back(
    appearance: u16,
    action: Option<u16>,
    quest_bound: impl FnOnce() -> bool,
) -> bool {
    if FACTS.containers.contains(&appearance) {
        action.is_some_and(|id| FACTS.actions.contains(&id)) || quest_bound()
    } else {
        (FACTS.furniture.0..=FACTS.furniture.1).contains(&appearance)
    }
}

#[derive(Debug)]
struct Door {
    /// The bundle placement key of the closed door entry.
    key: u64,
    key_forms: Option<[EntryFacts; 2]>,
    close_pose: Option<EntryFacts>,
    /// Crystal action id carried by the placed door; key items must match it exactly.
    action: Option<u16>,
    required_level: Option<u32>,
    required_storage: Option<u16>,
    closed_solid: bool,
    open_solid: bool,
    open: EntryFacts,
    initial_state: u64,
    /// Upper bits count transitions; low bits: 0 unlocked closed, 1 open, 2 locked.
    /// One atomic word pins the visible pose and wire revision together.
    state: AtomicU64,
}

impl Door {
    fn meets_level(&self, actor_level: u32) -> bool {
        self.required_level
            .is_none_or(|required| actor_level >= required)
    }

    fn solid(&self) -> bool {
        match self.state.load(Ordering::Acquire) & 3 {
            1 => self.open_solid,
            KEY_OPENING_PENDING => true,
            _ => self.closed_solid,
        }
    }
}

/// The state of every door of a [`DoorBook`] at one read ([`DoorBook::snapshot`]), in the book's
/// order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoorStates(Arc<[u64]>);

/// A closed authored door of one of the ordinary, non-quest families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthoredClosedDoor {
    Plain,
    KeyUnlocked,
    KeyLocked,
}

/// The outcome of one `USE` on a door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorUse {
    /// The door changed state; `revision` is its new object revision and `open` its new state.
    Toggled { revision: u64, open: bool },
    /// `expected_revision` is not the door's current one.
    Stale,
    /// Direct use cannot open a locked key door.
    Locked,
    /// The door is open and an actor stands on its tile.
    Occupied,
}

/// The doors of one Channel's bundle World, ascending by placement key.
#[derive(Debug, Default)]
pub struct DoorBook {
    doors: Vec<Door>,
    sealed: usize,
    /// Bumped after every committed transition; keys the shared snapshot.
    version: AtomicU64,
    /// The last snapshot and the version it was read at, shared by every session's read.
    cached: Mutex<Option<(u64, DoorStates)>>,
}

impl DoorBook {
    /// Every door in its authored state, for another Channel of the same map.
    pub(super) fn for_channel(&self) -> Self {
        let mut copy = self.activity_region(|_| true);
        copy.sealed = self.sealed;
        copy
    }

    /// A private activity starts from authored door states, never the origin's
    /// mutable Channel door poses or revision counters.
    pub(super) fn activity_copy(&self, inside: impl Fn(TilePos) -> bool) -> Self {
        let mut result = Self::default();
        for door in &self.doors {
            if !super::view::placement_of(door.key).is_some_and(|(pos, _)| inside(pos)) {
                continue;
            }
            result.doors.push(Door {
                key: door.key,
                key_forms: door.key_forms,
                close_pose: door.close_pose,
                action: door.action,
                required_level: door.required_level,
                required_storage: door.required_storage,
                closed_solid: door.closed_solid,
                open_solid: door.open_solid,
                open: door.open,
                initial_state: door.initial_state,
                state: AtomicU64::new(door.initial_state),
            });
        }
        result
    }

    /// Private activities start from the authored pose, never another scope's toggles.
    pub(super) fn activity_region(&self, inside: impl Fn(TilePos) -> bool) -> Self {
        let doors = self
            .doors
            .iter()
            .filter(|door| super::view::placement_of(door.key).is_some_and(|(pos, _)| inside(pos)))
            .map(|door| Door {
                key: door.key,
                key_forms: door.key_forms,
                close_pose: door.close_pose,
                action: door.action,
                required_level: door.required_level,
                required_storage: door.required_storage,
                closed_solid: door.closed_solid,
                open_solid: door.open_solid,
                open: door.open,
                state: AtomicU64::new(door.initial_state),
                initial_state: door.initial_state,
            })
            .collect();
        Self {
            doors,
            ..Self::default()
        }
    }
    #[allow(clippy::too_many_arguments, reason = "one authored door record")]
    pub fn push(
        &mut self,
        key: u64,
        closed_solid: bool,
        open_solid: bool,
        open: EntryFacts,
        locked: bool,
        action: Option<u16>,
        required_level: Option<u32>,
        required_storage: Option<u16>,
    ) {
        self.doors.push(Door {
            key,
            key_forms: None,
            close_pose: None,
            action,
            required_level,
            required_storage,
            closed_solid,
            open_solid,
            open,
            initial_state: if locked { 2 } else { 0 },
            state: AtomicU64::new(if locked { 2 } else { 0 }),
        });
    }

    /// Qualified locked and unlocked closed appearances for the last registered key door.
    pub(super) fn set_key_forms(&mut self, forms: Option<[EntryFacts; 2]>) {
        if let Some(door) = self.doors.last_mut() {
            door.key_forms = forms;
        }
    }

    pub(super) fn set_close_pose(&mut self, closed: Option<EntryFacts>, starts_open: bool) {
        if let Some(door) = self.doors.last_mut() {
            door.close_pose = closed;
            if starts_open {
                door.initial_state = 1;
                door.state = AtomicU64::new(1);
            }
        }
    }

    pub fn push_sealed(&mut self) {
        self.sealed += 1;
    }

    pub fn finish(&mut self) {
        self.doors.sort_unstable_by_key(|door| door.key);
        self.doors.shrink_to_fit();
    }

    /// The doors a player can use.
    pub fn len(&self) -> usize {
        self.doors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.doors.is_empty()
    }

    /// The plain closed doors that stay sealed because their open item is not served.
    pub fn sealed(&self) -> usize {
        self.sealed
    }

    fn find(&self, key: u64) -> Option<&Door> {
        self.position(key).map(|found| &self.doors[found])
    }

    fn position(&self, key: u64) -> Option<usize> {
        self.doors.binary_search_by_key(&key, |door| door.key).ok()
    }

    /// Every door's state, each read once, for one map composition (Codex 4239177726): the
    /// composition picks a door's facts and later reads its object revision, after the runtime
    /// lock is released, so both must come from the same value or a concurrent `USE` could pair
    /// a closed appearance with an open revision. One `u64` per door.
    pub fn snapshot(&self) -> DoorStates {
        // One shared snapshot per version: sessions reading between transitions clone an Arc
        // instead of each walking every door. A transition racing the build leaves the cached
        // version stale, so the next read rebuilds.
        let version = self.version.load(Ordering::Acquire);
        let Ok(mut cached) = self.cached.lock() else {
            return self.read_states();
        };
        match cached.as_ref() {
            Some((at, states)) if *at == version => states.clone(),
            _ => {
                let states = self.read_states();
                *cached = Some((version, states.clone()));
                states
            }
        }
    }

    fn read_states(&self) -> DoorStates {
        DoorStates(
            self.doors
                .iter()
                .map(|door| door.state.load(Ordering::Acquire))
                .collect(),
        )
    }

    /// The state of placement `key`: from `pinned` when given, else the live state.
    fn state(&self, key: u64, pinned: Option<&DoorStates>) -> Option<(&Door, u64)> {
        let found = self.position(key)?;
        let door = &self.doors[found];
        let state = match pinned {
            Some(states) => *states.0.get(found)?,
            None => door.state.load(Ordering::Acquire),
        };
        Some((door, state))
    }

    /// Whether placement `key` is a door a player can use.
    pub fn contains(&self, key: u64) -> bool {
        self.find(key).is_some()
    }

    /// The prerequisite of a closed door whose source USE also enters the doorway.
    pub fn opening_requirement(&self, key: u64) -> Option<DoorEntryRequirement> {
        let (door, state) = self.state(key, None)?;
        if state & 3 != 0 {
            return None;
        }
        door.required_level
            .map(DoorEntryRequirement::Level)
            .or_else(|| door.required_storage.map(DoorEntryRequirement::Storage))
    }

    /// Check the closed native door's registered replacement pose.
    pub fn opens_as(&self, key: u64, appearance: u16) -> bool {
        self.find(key)
            .is_some_and(|door| door.open.appearance_id == appearance)
    }

    /// The object revision of placement `key`: 0 for every entry that is no door.
    pub fn revision(&self, key: u64) -> u64 {
        self.revision_in(key, None)
    }

    /// [`Self::revision`], read from `pinned` when given.
    pub fn revision_in(&self, key: u64, pinned: Option<&DoorStates>) -> u64 {
        self.state(key, pinned).map_or(0, |(_, state)| state >> 2)
    }

    /// `entry`, the closed facts of placement `key`, or the open item's facts while the door is
    /// open; the door's state is read from `pinned` when given.
    pub fn facts(&self, key: u64, entry: EntryFacts, pinned: Option<&DoorStates>) -> EntryFacts {
        match self.state(key, pinned) {
            Some((door, state)) => {
                let face = if state & 3 == 1 {
                    door.open
                } else {
                    let closed = if state >> 2 == 0 {
                        entry
                    } else {
                        door.close_pose.unwrap_or(entry)
                    };
                    door.key_forms.map_or(closed, |forms| {
                        forms[usize::from(matches!(state & 3, 2 | KEY_OPENING_PENDING))]
                    })
                };
                EntryFacts {
                    definition: face.definition,
                    terrain_kind: face.terrain_kind,
                    appearance_id: face.appearance_id,
                    blocks_projectile: face.blocks_projectile,
                    ..entry
                }
            }
            _ => entry,
        }
    }

    pub fn open_at(&self, key: u64) -> bool {
        self.state(key, None)
            .is_some_and(|(_, state)| state & 3 == 1)
    }

    /// Whether a door entry of `pos` is solid in its current state.
    pub fn blocks(&self, pos: TilePos) -> bool {
        self.blocks_except(pos, None)
    }

    pub(super) fn blocks_except(&self, pos: TilePos, except: Option<u64>) -> bool {
        self.blocks_unless(pos, u32::MAX, |key| Some(key) == except)
    }

    pub(super) fn blocks_unless(
        &self,
        pos: TilePos,
        actor_level: u32,
        projected: impl Fn(u64) -> bool,
    ) -> bool {
        let Some(tile) = super::view::placement_key(pos, 0) else {
            return false;
        };
        let start = self.doors.partition_point(|door| door.key < tile);
        self.doors[start..]
            .iter()
            .take_while(|door| door.key <= tile | 0xFF)
            .any(|door| !projected(door.key) && (door.solid() || !door.meets_level(actor_level)))
    }

    /// Classifies the original placement, independently of channel toggles.
    pub fn authored_closed(&self, key: u64) -> Option<AuthoredClosedDoor> {
        let door = self.find(key)?;
        if !door.closed_solid
            || door.open_solid
            || door.required_level.is_some()
            || door.required_storage.is_some()
        {
            return None;
        }
        match (door.initial_state, door.key_forms.is_some(), door.action) {
            (0, false, None) => Some(AuthoredClosedDoor::Plain),
            (0, true, Some(LOCK_ACTION | ALT_LOCK_ACTION)) | (2, true, _) => {
                Some(AuthoredClosedDoor::KeyLocked)
            }
            (0, true, _) => Some(AuthoredClosedDoor::KeyUnlocked),
            _ => None,
        }
    }

    /// Whether any door entry of `pos` exists.
    pub fn at(&self, pos: TilePos) -> bool {
        let Some(tile) = super::view::placement_key(pos, 0) else {
            return false;
        };
        let start = self.doors.partition_point(|door| door.key < tile);
        self.doors
            .get(start)
            .is_some_and(|door| door.key <= tile | 0xFF)
    }

    /// The placement keys of every door, ascending.
    pub fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.doors.iter().map(|door| door.key)
    }

    /// Refuses a locked door, or opens/closes placement `key` when `expected_revision` is its current
    /// revision. `occupied` is whether an actor stands on the door's tile: it keeps an open door
    /// from closing. The change is one compare-and-swap, so concurrent `USE`s of a revision
    /// commit once. `None` when `key` is no door.
    pub fn toggle(
        &self,
        key: u64,
        expected_revision: u64,
        occupied: bool,
        actor_level: u32,
        quest_storage_met: bool,
    ) -> Option<DoorUse> {
        let door = self.find(key)?;
        let current = door.state.load(Ordering::Acquire);
        if current >> 2 != expected_revision {
            return Some(DoorUse::Stale);
        }
        if matches!(current & 3, 2 | KEY_OPENING_PENDING)
            || (current & 3 == 0
                && door.required_level.is_none()
                && door.required_storage.is_none()
                && matches!(door.action, Some(LOCK_ACTION | ALT_LOCK_ACTION)))
        {
            return Some(DoorUse::Locked);
        }
        if !door.meets_level(actor_level) {
            return Some(DoorUse::Locked);
        }
        if door.required_storage.is_some() && !quest_storage_met {
            return Some(DoorUse::Locked);
        }
        let closing = current & 3 == 1;
        if closing && occupied {
            return Some(DoorUse::Occupied);
        }
        let revision = (current >> 2)
            .checked_add(1)
            .filter(|r| *r <= u64::MAX >> 2)?;
        let next = (revision << 2) | u64::from(!closing);
        Some(
            match door
                .state
                .compare_exchange(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    self.version.fetch_add(1, Ordering::AcqRel);
                    DoorUse::Toggled {
                        revision,
                        open: !closing,
                    }
                }
                Err(_) => DoorUse::Stale,
            },
        )
    }

    /// Applies a Crystal key action id to a key door. A matching key toggles the lock and the
    /// visible open state in one revision; a wrong key changes nothing.
    pub fn use_key(&self, key: u64, expected_revision: u64, action: u16) -> Option<DoorUse> {
        self.use_key_if(key, expected_revision, action, false, |_| {
            KeyDoorOpeningDecision::Open
        })
    }

    fn use_key_if(
        &self,
        key: u64,
        expected_revision: u64,
        action: u16,
        occupied: bool,
        before_open: impl FnOnce(KeyDoorOpening) -> KeyDoorOpeningDecision,
    ) -> Option<DoorUse> {
        let door = self.find(key)?;
        let current = door.state.load(Ordering::Acquire);
        if current >> 2 != expected_revision {
            return Some(DoorUse::Stale);
        }
        if current & 3 == KEY_OPENING_PENDING
            || action == 0
            || door.action != Some(action)
            || door.required_level.is_some()
            || door.required_storage.is_some()
            || door.key_forms.is_none()
        {
            return Some(DoorUse::Locked);
        }
        let opening = current & 3 == 2;
        if !opening && occupied {
            return Some(DoorUse::Occupied);
        }
        let revision = (current >> 2)
            .checked_add(1)
            .filter(|r| *r <= u64::MAX >> 2)?;
        let pose = if opening {
            match before_open(KeyDoorOpening::new(key, action, revision)) {
                KeyDoorOpeningDecision::Open => 1,
                KeyDoorOpeningDecision::Hold => KEY_OPENING_PENDING,
                KeyDoorOpeningDecision::Refuse => return Some(DoorUse::Stale),
            }
        } else {
            2
        };
        let next = (revision << 2) | pose;
        Some(
            match door
                .state
                .compare_exchange(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    self.version.fetch_add(1, Ordering::AcqRel);
                    DoorUse::Toggled {
                        revision,
                        open: opening,
                    }
                }
                Err(_) => DoorUse::Stale,
            },
        )
    }
}

/// One top-level item remaining on a door tile after a player step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorTileItem<T> {
    pub item: T,
    pub movable: bool,
    pub corpse: bool,
}

/// Step-out closing plan for a vacant level or quest doorway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoorStepOut<T> {
    Nothing,
    Close {
        item_moves: Vec<(T, TilePos)>,
        closed_id: u16,
    },
}

/// Query the east tile first, then the south tile if east cannot be entered.
pub fn door_step_out_destination(
    position: TilePos,
    mut enterable: impl FnMut(TilePos) -> bool,
) -> Option<TilePos> {
    position
        .x
        .checked_add(1)
        .map(|x| TilePos { x, ..position })
        .filter(|&tile| enterable(tile))
        .or_else(|| {
            position
                .y
                .checked_add(1)
                .map(|y| TilePos { y, ..position })
                .filter(|&tile| enterable(tile))
        })
}

/// Close a vacant doorway. Relocation requires an enterable destination. When
/// both exits are blocked, existing item custody remains on the doorway.
pub fn door_step_out<T: Copy>(
    open_id: u16,
    position: TilePos,
    creature_present: bool,
    destination: Option<TilePos>,
    items: &[DoorTileItem<T>],
) -> DoorStepOut<T> {
    let Some(closed_id) =
        super::door_registry::closed_of(u32::from(open_id)).and_then(|id| u16::try_from(id).ok())
    else {
        return DoorStepOut::Nothing;
    };
    let closed = u32::from(closed_id);
    if (position.x == u16::MAX && destination.is_none() && !items.is_empty())
        || creature_present
        || super::door_registry::level_door_of(closed)
            .or_else(|| super::door_registry::quest_door_of(closed))
            != Some(u32::from(open_id))
    {
        return DoorStepOut::Nothing;
    }
    let item_moves = destination.map_or_else(Vec::new, |to| {
        items
            .iter()
            .filter(|item| item.movable && !item.corpse)
            .map(|item| (item.item, to))
            .collect()
    });
    DoorStepOut::Close {
        item_moves,
        closed_id,
    }
}

#[cfg(test)]
mod step_out_tests {
    use super::*;

    #[test]
    fn step_out_uses_every_nonconsecutive_registry_pair() {
        for (closed, open) in [
            (30033, 30035),
            (30034, 30036),
            (30037, 30039),
            (30038, 30040),
            (5749, 5748),
            (28658, 28885),
            (28659, 28886),
            (39351, 39353),
            (39352, 39354),
        ] {
            assert_eq!(
                door_step_out::<u8>(open, AT, false, None, &[]),
                DoorStepOut::Close {
                    item_moves: vec![],
                    closed_id: closed
                }
            );
        }
    }

    const AT: TilePos = TilePos {
        x: 6,
        y: 7,
        floor: -7,
    };

    #[test]
    fn creature_on_door_prevents_closing_and_item_moves() {
        assert_eq!(
            door_step_out(
                5114,
                AT,
                true,
                Some(TilePos { x: 7, ..AT }),
                &[DoorTileItem {
                    item: 1,
                    movable: true,
                    corpse: false
                }]
            ),
            DoorStepOut::Nothing
        );
    }

    #[test]
    fn empty_quest_and_level_doors_close() {
        for open in [5114, 5112] {
            assert_eq!(
                door_step_out::<u8>(open, AT, false, None, &[]),
                DoorStepOut::Close {
                    item_moves: vec![],
                    closed_id: open - 1
                }
            );
        }
    }

    #[test]
    fn items_move_east_or_south_before_close() {
        let items = [
            DoorTileItem {
                item: 1,
                movable: true,
                corpse: false,
            },
            DoorTileItem {
                item: 2,
                movable: true,
                corpse: false,
            },
        ];
        for (east, destination) in [
            (true, TilePos { x: 7, ..AT }),
            (false, TilePos { y: 8, ..AT }),
        ] {
            let destination_choice = door_step_out_destination(AT, |tile| east || tile.x == AT.x);
            assert_eq!(
                door_step_out(5114, AT, false, destination_choice, &items),
                DoorStepOut::Close {
                    item_moves: vec![(1, destination), (2, destination)],
                    closed_id: 5113
                }
            );
        }
    }

    #[test]
    fn corpse_and_immovable_items_stay() {
        assert_eq!(
            door_step_out(
                5114,
                AT,
                false,
                None,
                &[
                    DoorTileItem {
                        item: 1,
                        movable: true,
                        corpse: true
                    },
                    DoorTileItem {
                        item: 2,
                        movable: false,
                        corpse: false
                    }
                ]
            ),
            DoorStepOut::Close {
                item_moves: vec![],
                closed_id: 5113
            }
        );
    }

    #[test]
    fn ordinary_door_does_not_self_close() {
        assert_eq!(
            door_step_out::<u8>(1630, AT, false, None, &[]),
            DoorStepOut::Nothing
        );
    }

    #[test]
    fn destination_overflow_never_wraps() {
        let position = TilePos { x: u16::MAX, ..AT };
        let destination = door_step_out_destination(position, |tile| tile.y == position.y);
        assert_eq!(destination, None);
        assert_eq!(
            door_step_out(
                5114,
                position,
                false,
                destination,
                &[DoorTileItem {
                    item: 1,
                    movable: true,
                    corpse: false
                }]
            ),
            DoorStepOut::Nothing
        );
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;
    use oteryn_protocol_oteryn::world_map::MapDefinition;

    fn open_facts() -> EntryFacts {
        EntryFacts {
            definition: MapDefinition::Item(std::num::NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 1630,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        }
    }

    #[test]
    fn matching_key_toggles_and_wrong_or_reserved_keys_do_not() {
        for door_action in [None, Some(101), Some(1001), Some(4322)] {
            let mut doors = DoorBook::default();
            doors.push(7, true, false, open_facts(), true, door_action, None, None);
            doors.set_key_forms(Some([open_facts(); 2]));
            doors.finish();
            assert_eq!(doors.use_key(7, 0, 4321), Some(DoorUse::Locked));
            assert_eq!(doors.revision(7), 0);
        }

        let mut doors = DoorBook::default();
        doors.push(7, true, false, open_facts(), true, Some(4321), None, None);
        doors.set_key_forms(Some([open_facts(); 2]));
        doors.finish();
        assert_eq!(
            doors.use_key(7, 0, 4321),
            Some(DoorUse::Toggled {
                revision: 1,
                open: true,
            })
        );
        assert!(!doors.blocks(TilePos {
            x: 0,
            y: 0,
            floor: 0
        }));
        assert_eq!(doors.use_key(7, 0, 4321), Some(DoorUse::Stale));
    }

    #[test]
    fn a_held_key_opening_is_open_only_after_its_commit() {
        for committed in [true, false] {
            let mut doors = DoorBook::default();
            doors.push(7, true, false, open_facts(), true, Some(4321), None, None);
            doors.set_key_forms(Some([open_facts(); 2]));
            doors.finish();
            let (_, opening) =
                doors.use_key_with_opening(7, 0, 4321, false, |_| KeyDoorOpeningDecision::Hold);
            assert!(opening.is_some() && !doors.open_at(7));
            if let Some(opening) = opening {
                doors.settle_key_opening(opening, committed);
            }
            assert_eq!(doors.open_at(7), committed);
        }
    }

    #[test]
    fn key_opened_door_can_close_then_open_without_the_key() {
        let mut doors = DoorBook::default();
        doors.push(7, true, false, open_facts(), true, Some(4321), None, None);
        doors.set_key_forms(Some([open_facts(); 2]));
        doors.finish();
        assert!(matches!(
            doors.use_key(7, 0, 4321),
            Some(DoorUse::Toggled { open: true, .. })
        ));
        assert_eq!(
            doors.toggle(7, 1, false, 1, false),
            Some(DoorUse::Toggled {
                revision: 2,
                open: false
            })
        );
        assert_eq!(
            doors.toggle(7, 2, false, 1, false),
            Some(DoorUse::Toggled {
                revision: 3,
                open: true
            })
        );
        assert_eq!(
            doors.use_key(7, 3, 4321),
            Some(DoorUse::Toggled {
                revision: 4,
                open: false
            })
        );
        assert_eq!(doors.toggle(7, 4, false, 1, false), Some(DoorUse::Locked));
    }

    #[test]
    fn reserved_binding_does_not_turn_an_authored_closed_door_into_a_locked_door() {
        for action in [101, 1001] {
            let mut doors = DoorBook::default();
            doors.push(
                7,
                true,
                false,
                open_facts(),
                false,
                Some(action),
                None,
                None,
            );
            doors.set_key_forms(Some([
                EntryFacts {
                    appearance_id: 1629,
                    ..open_facts()
                },
                EntryFacts {
                    appearance_id: 1628,
                    ..open_facts()
                },
            ]));
            doors.finish();
            assert_eq!(doors.facts(7, open_facts(), None).appearance_id, 1629);
            assert_eq!(doors.toggle(7, 0, false, 1, false), Some(DoorUse::Locked));
            assert_eq!(
                doors.use_key(7, 0, action),
                Some(DoorUse::Toggled {
                    revision: 1,
                    open: false
                })
            );
            assert_eq!(doors.facts(7, open_facts(), None).appearance_id, 1628);
            assert_eq!(
                doors.use_key(7, 1, action),
                Some(DoorUse::Toggled {
                    revision: 2,
                    open: true
                })
            );
            assert_eq!(
                doors.toggle(7, 2, false, 1, false),
                Some(DoorUse::Toggled {
                    revision: 3,
                    open: false
                })
            );
            assert_eq!(doors.toggle(7, 3, false, 1, false), Some(DoorUse::Locked));
        }
    }

    #[test]
    fn a_key_cannot_bypass_a_quest_or_level_door() {
        for (level, storage) in [(Some(50), None), (None, Some(4321))] {
            let mut doors = DoorBook::default();
            doors.push(
                7,
                true,
                false,
                open_facts(),
                false,
                Some(4321),
                level,
                storage,
            );
            doors.set_key_forms(Some([open_facts(); 2]));
            doors.finish();
            assert_eq!(doors.use_key(7, 0, 4321), Some(DoorUse::Locked));
            assert_eq!(doors.revision(7), 0);
        }
    }

    #[test]
    fn authored_level_and_quest_actions_keep_their_own_predicates()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::{
            boot::tests::bundle_with_items,
            facts::{BundleFacts, ItemDefinition},
        };
        for (appearance, action, level, storage_met, opens) in [
            (1646, None, 1, false, false),
            (1646, Some(0), 1, false, false),
            (1646, Some(1001), 0, false, false),
            (1646, Some(1001), 1, false, true),
            (1646, Some(999), 0, false, true),
            (1642, None, 1, true, false),
            (1642, Some(0), 1, true, false),
            (1642, Some(1001), 1, false, false),
            (1642, Some(1001), 1, true, true),
            (5745, Some(10089), 1, false, false),
            (5745, Some(10089), 1, true, true),
            (51285, Some(10089), 1, false, false),
            (51285, Some(10089), 1, true, true),
            (51287, Some(10089), 1, false, false),
            (51287, Some(10089), 1, true, true),
        ] {
            let key = format!("oteryn:item.tibia.i{appearance}");
            let (bytes, _) = bundle_with_items(&key, "oteryn:item.tibia.i1000");
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            for tile in data.sectors.iter_mut().flat_map(|sector| &mut sector.tiles) {
                if tile.x == 6 {
                    tile.items.last_mut().ok_or("door")?.attrs.action = action;
                }
            }
            let mut facts = BundleFacts::palette(&data.manifest, |name| {
                let is_closed = name == key;
                Some(ItemDefinition {
                    reference: std::num::NonZeroU32::new(if is_closed { 1 } else { 2 })?,
                    solid: Some(is_closed),
                    blocks_projectile: is_closed,
                    pickupable: false,
                    door: is_closed,
                })
            })
            .map_err(|e| format!("{e:?}"))?;
            let mut blocked = Default::default();
            for sector in &data.sectors {
                facts.push(&data.manifest, sector, &mut blocked);
            }
            let result = facts.doors().toggle(
                crate::map::boot::tests::door_key(),
                0,
                false,
                level,
                storage_met,
            );
            assert_eq!(
                matches!(result, Some(DoorUse::Toggled { .. })),
                opens,
                "{appearance} {action:?} level={level} storage={storage_met}: {result:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn quest_door_requires_its_durable_storage_predicate() {
        let mut doors = DoorBook::default();
        doors.push(
            7,
            true,
            false,
            open_facts(),
            false,
            Some(4500),
            None,
            Some(4500),
        );
        doors.set_key_forms(Some([open_facts(); 2]));
        doors.finish();
        assert_eq!(
            doors.toggle(7, 0, false, u32::MAX, false),
            Some(DoorUse::Locked)
        );
        assert_eq!(doors.revision(7), 0);
        assert_eq!(
            doors.toggle(7, 0, false, u32::MAX, true),
            Some(DoorUse::Toggled {
                revision: 1,
                open: true,
            })
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_key_replaces_the_trailing_item_id() {
        assert_eq!(
            open_key("oteryn:item.tibia.i1629", 1629, 1630).as_deref(),
            Some("oteryn:item.tibia.i1630")
        );
        assert_eq!(
            open_key("donor:crystalserver@x:item/1629", 1629, 1630).as_deref(),
            Some("donor:crystalserver@x:item/1630")
        );
        assert_eq!(open_key("oteryn:item.tibia.i1628", 1629, 1630), None);
    }
}

#[cfg(test)]
#[path = "door/key_use_observation_tests.rs"]
mod key_use_observation_tests;

#[cfg(test)]
mod walk_back_tests {
    use super::walks_back;

    #[test]
    fn quest_furniture_sends_a_player_back_and_plain_furniture_does_not() {
        for chest in [2431, 2433, 2469, 2472, 2480] {
            assert!(walks_back(chest, None, || true), "{chest} with a unique id");
            assert!(
                walks_back(chest, Some(11557), || false),
                "{chest} by action"
            );
            assert!(!walks_back(chest, None, || false), "plain {chest}");
            assert!(
                !walks_back(chest, Some(2001), || false),
                "{chest} of a reward"
            );
        }
        assert!(walks_back(21427, None, || false));
        // A crate is not in the donor's list.
        assert!(!walks_back(2471, None, || true));
    }
}

#[cfg(test)]
mod authored_open_tests {
    use super::*;
    use crate::map::facts::{BundleFacts, ItemDefinition};
    use crate::map::view::MapFacts;

    #[test]
    fn a_player_cannot_enter_the_tile_of_a_quest_chest() -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::foundation::WorldId::decode(&[
            1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1,
        ])
        .map_err(|e| format!("{e:?}"))?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|a| a.native_gameplay())
            .ok_or("native")?;
        let (chest, coin) = ("oteryn:item.tibia.i2472", "oteryn:item.tibia.i1000");
        let palette_id = |key: &str| {
            crate::map::boot::native_item_definition(Some(native), key)
                .map(|definition| definition.reference.get() - 1)
                .ok_or_else(|| format!("Item identity {key}"))
        };
        let at = TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        for (unique, enters) in [(None, true), (Some(6138), false)] {
            let (bytes, _) = crate::map::boot::tests::bundle_with_item_ids(
                (chest, palette_id(chest)?),
                (coin, palette_id(coin)?),
            );
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            for tile in data.sectors.iter_mut().flat_map(|sector| &mut sector.tiles) {
                if tile.x == 6 {
                    tile.items.last_mut().ok_or("chest")?.attrs.unique = unique;
                }
            }
            let mut facts = BundleFacts::palette(&data.manifest, |key| {
                crate::map::boot::native_item_definition(Some(native), key)
            })
            .map_err(|e| format!("{e:?}"))?;
            let mut blocked = Default::default();
            for sector in &data.sectors {
                facts.push(&data.manifest, sector, &mut blocked);
            }
            facts.finish();
            // The tile itself stays open: a monster may still stand there.
            assert!(!blocked.contains(&at));
            assert_eq!(!facts.blocks_player_entry(at, |_| false), enters);
        }
        Ok(())
    }

    #[test]
    fn crystal_door_poses_load_with_collision_and_toggle_through_the_door_book()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::foundation::WorldId::decode(&[
            1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1,
        ])
        .map_err(|e| format!("{e:?}"))?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let native = controller
            .active()
            .and_then(|a| a.native_gameplay())
            .ok_or("native")?;
        let coin = "oteryn:item.tibia.i1000";
        let palette_id = |key: &str| {
            crate::map::boot::native_item_definition(Some(native), key)
                .map(|definition| definition.reference.get() - 1)
                .ok_or_else(|| format!("Item identity {key}"))
        };
        let at = TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        let load = |appearance, action| {
            let key = format!("oteryn:item.tibia.i{appearance}");
            let id = palette_id(&key)?;
            let (bytes, _) = crate::map::boot::tests::bundle_with_item_ids(
                (&key, id),
                (coin, palette_id(coin)?),
            );
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            for tile in data.sectors.iter_mut().flat_map(|sector| &mut sector.tiles) {
                if tile.x == 6 {
                    tile.items.last_mut().ok_or("door")?.attrs.action = action;
                }
            }
            let mut facts = BundleFacts::palette(&data.manifest, |key| {
                crate::map::boot::native_item_definition(Some(native), key)
            })
            .map_err(|e| format!("{e:?}"))?;
            let mut blocked = Default::default();
            for sector in &data.sectors {
                facts.push(&data.manifest, sector, &mut blocked);
            }
            facts.finish();
            Ok::<_, Box<dyn std::error::Error>>((facts, id, blocked.contains(&at)))
        };
        let placement = crate::map::view::placement_key(at, 1).ok_or("placement")?;
        // These open appearances are registered to the level-door action.
        for (open, closed) in [
            (30035, 30049),
            (30036, 30050),
            (30039, 30051),
            (30040, 30052),
        ] {
            let (facts, id, statically_blocked) = load(open, None)?;
            assert_eq!(
                facts.doors().toggle(placement, 0, false, 100, true),
                None,
                "open level-door pose {open}"
            );
            assert_eq!(
                facts
                    .base_entry(at, 1, id)
                    .ok_or("open level-door pose")?
                    .appearance_id,
                open
            );
            assert!(
                !statically_blocked && !facts.doors().blocks(at),
                "open level door {open} must keep its physical collision"
            );
            assert!(
                facts.blocks_player_entry(at, |requirement| {
                    assert_eq!(requirement, DoorEntryRequirement::MissingAction);
                    false
                }),
                "open level door {open} without action must refuse player entry"
            );
            let (facts, id, _) = load(closed, None)?;
            assert_eq!(
                facts.doors().toggle(placement, 0, false, 100, true),
                None,
                "disabled ordinary-door pose {closed}"
            );
            assert_eq!(
                facts
                    .base_entry(at, 1, id)
                    .ok_or("disabled door pose")?
                    .appearance_id,
                closed
            );
        }
        for (closed, open, locked) in [
            (8255, 8256, false),
            (8257, 8258, false),
            (8357, 8358, false),
            (8359, 8360, false),
            (11705, 11708, false),
            (11714, 11716, false),
            (18025, 18026, false),
            (22502, 22503, false),
            (22504, 22505, false),
            (24903, 28520, false),
            (30833, 30837, false),
            (30834, 30837, false),
            (30835, 30838, false),
            (30836, 30838, false),
            (30849, 30853, false),
            (30850, 30854, false),
            (30851, 30855, false),
            (30852, 30856, false),
            (31494, 31496, false),
            (31495, 31497, false),
            (39660, 39666, false),
            (39661, 39667, false),
            (48495, 48497, false),
            (48496, 48498, false),
            (48499, 48501, false),
            (48500, 48502, false),
            (48520, 48524, false),
            (48522, 48526, false),
            (48528, 48530, false),
            (48529, 48531, false),
            (49678, 49682, false),
            (49679, 49682, false),
            (49680, 49683, false),
            (49681, 49683, false),
            (49684, 49688, false),
            (49685, 49688, false),
            (49686, 49689, false),
            (49687, 49689, false),
            (33632, 33636, false),
            (33633, 33636, true),
            (33634, 33637, false),
            (33635, 33637, true),
            (39934, 39938, false),
            (39935, 39938, true),
            (39936, 39939, false),
            (39937, 39939, true),
            (49732, 49735, false),
            (49731, 49735, true),
            (49734, 49736, false),
            (49733, 49736, true),
        ] {
            let (facts, id, _) = load(closed, locked.then_some(4321))?;
            assert!(facts.doors().contains(placement), "closed {closed}");
            assert_eq!(facts.doors().blocks(at), closed != 18025, "closed {closed}");
            let projectile = !matches!(closed, 18025 | 39934..=39937 | 49684..=49686);
            let entry = facts.base_entry(at, 1, id).ok_or("closed pose")?;
            assert_eq!(entry.appearance_id, closed);
            assert_eq!(entry.blocks_projectile, projectile, "closed {closed}");
            assert_eq!(
                facts.doors().toggle(placement, 0, false, 100, true),
                Some(if locked {
                    DoorUse::Locked
                } else {
                    DoorUse::Toggled {
                        revision: 1,
                        open: true,
                    }
                }),
                "closed {closed}"
            );
            if locked {
                assert_eq!(
                    facts.doors().use_key(placement, 0, 1234),
                    Some(DoorUse::Locked)
                );
                assert_eq!(
                    facts.doors().use_key(placement, 0, 4321),
                    Some(DoorUse::Toggled {
                        revision: 1,
                        open: true
                    })
                );
                assert_eq!(
                    facts
                        .base_entry(at, 1, id)
                        .ok_or("key opened pose")?
                        .appearance_id,
                    open
                );
            } else {
                let entry = facts.base_entry(at, 1, id).ok_or("open pose")?;
                assert_eq!(entry.appearance_id, open);
                assert!(!entry.blocks_projectile);
                assert!(!facts.doors().blocks(at));
                assert_eq!(
                    facts.doors().toggle(placement, 1, false, 100, true),
                    Some(DoorUse::Toggled {
                        revision: 2,
                        open: false
                    })
                );
                let expected = match closed {
                    30834 => 30833,
                    30836 => 30835,
                    49679 => 49678,
                    49681 => 49680,
                    49685 => 49684,
                    49687 => 49686,
                    _ => closed,
                };
                let closed_again = facts.base_entry(at, 1, id).ok_or("closed again")?;
                assert_eq!(closed_again.appearance_id, expected);
                assert_eq!(
                    closed_again.blocks_projectile,
                    !matches!(expected, 18025 | 39934..=39937 | 49684..=49686),
                    "closed after use {closed}",
                );
            }
        }
        // An authored open pose has no prior closed state. Use the first Crystal
        // custom pair when the placement has no action.
        for (open, closed) in [
            (18026, 18025),
            (28520, 24903),
            (30837, 30833),
            (30838, 30835),
            (48524, 48520),
            (49682, 49678),
            (49683, 49680),
            (49688, 49684),
            (49689, 49686),
        ] {
            let (facts, id, _) = load(open, None)?;
            assert!(!facts.doors().blocks(at), "open {open}");
            assert_eq!(
                facts.doors().toggle(placement, 0, false, 100, true),
                Some(DoorUse::Toggled {
                    revision: 1,
                    open: false
                }),
                "open {open}"
            );
            assert_eq!(
                facts
                    .base_entry(at, 1, id)
                    .ok_or("closed pose")?
                    .appearance_id,
                closed
            );
            assert_eq!(facts.doors().blocks(at), closed != 18025, "closed {closed}");
        }
        Ok(())
    }

    #[test]
    fn authored_open_doors_boot_open_and_close_to_registered_pose()
    -> Result<(), Box<dyn std::error::Error>> {
        for (closed, open, action) in [
            (1629, 1630, None),
            (1640, 1641, None),
            (1632, 1633, Some(4321)),
            (30033, 30035, Some(1050)),
            (5749, 5748, Some(4500)),
        ] {
            let key = format!("oteryn:item.tibia.i{open}");
            let (bytes, _) =
                crate::map::boot::tests::bundle_with_items(&key, "oteryn:item.tibia.i1000");
            let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
            for tile in data.sectors.iter_mut().flat_map(|s| &mut s.tiles) {
                if tile.x == 6 {
                    tile.items.last_mut().ok_or("door")?.attrs.action = action;
                }
            }
            let mut facts = BundleFacts::palette(&data.manifest, |name| {
                let appearance = crate::map::palette_appearance(name)?;
                let solid = u32::from(appearance) != open;
                Some(ItemDefinition {
                    reference: std::num::NonZeroU32::new(if name == key { 1 } else { 2 })?,
                    solid: Some(solid),
                    blocks_projectile: solid,
                    pickupable: false,
                    door: name == key,
                })
            })
            .map_err(|e| format!("{e:?}"))?;
            let mut blocked = Default::default();
            for sector in &data.sectors {
                facts.push(&data.manifest, sector, &mut blocked);
            }
            facts.finish();
            let at = TilePos {
                x: 6,
                y: 0,
                floor: -7,
            };
            let placement = crate::map::view::placement_key(at, 1).ok_or("key")?;
            assert!(facts.doors().contains(placement), "open {open}");
            assert!(!facts.doors().blocks(at));
            assert_eq!(
                facts.doors().toggle(placement, 0, false, 100, true),
                Some(DoorUse::Toggled {
                    revision: 1,
                    open: false
                })
            );
            assert_eq!(
                facts.base_entry(at, 1, 0).ok_or("entry")?.appearance_id,
                closed
            );
            assert!(facts.doors().blocks(at));
        }
        Ok(())
    }
}
