//! Channel-local callback projection, sharing the bundle's existing fact/view owner.
oteryn_gameplay_world_change::content_constants! {
    "../../../../../../content/movement/quest-callbacks.json",
    feroxa_x: (u16,u16),
    feroxa_y: (u16,u16),
    bridge_x: (u16,u16),
    bridge_y: (u16,u16),
    projected_item: u16,
    ground: u16,
    opening: u16,
    pick_x: u16,
    pick_y: u16,
    pick_result: u16,
    pick_action: u16,
    arbaziloth_fire: u16,
    movement_trigger: u16,
    light_period_item: u16,
    threshold: u16,
    spent_mound: u16,
    mound: u16,
    flower: u16,
    harvested: u16,
    bridge: u16,
    bridge_end: u16,
    feroxa_floor: i8,
    pick_floor: i8,
    bridge_floor: i8,
}

use super::*;
use crate::content::{QualifiedSpellTile, SpellTileLookupError};
use crate::durability::quest_state::capture_pickup::CapturedCreature;
use crate::foundation::CommandRef;
use sha2::{Digest, Sha256};
use std::num::NonZeroU64;

// A committed callback can replace or remove one exact native door. Keep every
// other door on the tile authoritative; an overlay never opens its neighbours.
impl crate::map::floor::CellBlocker for BundleFacts {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.doors_block_player(cell, u32::MAX)
    }
}

impl BundleFacts {
    /// Player movement applies the authored level predicate even while the gate is open.
    pub fn doors_block_player(&self, cell: crate::content::LogicalCell, level: u32) -> bool {
        let (Ok(x), Ok(y), Ok(z)) = (
            u16::try_from(cell.x),
            u16::try_from(cell.y),
            u8::try_from(cell.z),
        ) else {
            return false;
        };
        if z > 15 {
            return false;
        }
        let pos = TilePos {
            x,
            y,
            floor: -(z as i8),
        };
        let Ok(states) = self.callbacks.lock() else {
            return true;
        };
        self.doors.blocks_unless(pos, level, |key| {
            states.hidden.contains(&key) || states.passable.get(&key) == Some(&true)
        })
    }
}

#[path = "elemental_arrival.rs"]
mod elemental_arrival;
pub use elemental_arrival::ElementalArrivalReservation;

#[path = "quest_item_batch.rs"]
mod item_batch;
pub use item_batch::QuestMapItemMove;

#[path = "offering_fields.rs"]
mod offering_fields;
#[path = "scene_deliveries.rs"]
mod scene_deliveries;
#[path = "quest_timed_passages.rs"]
mod timed_passages;
pub use timed_passages::QuestTimedPassage;

#[cfg(test)]
#[path = "quest_timed_passages_tests.rs"]
mod timed_passages_tests;

#[path = "rafzane_elevator.rs"]
mod rafzane_elevator;
pub use rafzane_elevator::RafzaneElevator;

#[path = "quest_timed_swap.rs"]
mod timed_swap;
pub use timed_swap::{TimedSwapOwner, TimedSwapTile};

#[path = "arena_pillars.rs"]
mod arena_pillars;
pub use arena_pillars::ArenaPillarProjection;

#[derive(Clone, Debug)]
struct MovementDecay {
    revision: u64,
    // Cooldowns expire without restoring an appearance.
    restore: Option<EntryFacts>,
    period: Option<NonZeroU64>,
    /// Remote resets restore visibility and the previous collision override too.
    overlay: Option<(bool, Option<bool>)>,
}

#[derive(Clone, Debug)]
struct DynamicPortal {
    owner: u64,
    destination: TilePos,
    entry: Option<EntryId>,
    owner_revision: Option<u64>,
    expires: Option<u64>,
    action: Option<u16>,
    arrival_effect: Option<u16>,
}

/// The server-owned StepIn binding of a live dynamic portal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuestPortalStep {
    pub destination: TilePos,
    pub arrival_effect: Option<u16>,
    pub action: Option<u16>,
    entry: Option<EntryId>,
}

/// A temporary world object with a StepIn destination, unique by appearance in its area.
pub struct TemporaryQuestPortal {
    pub min: TilePos,
    pub max: TilePos,
    pub appearance: u16,
    pub action: u16,
    pub destination: TilePos,
    pub duration_us: u64,
    pub arrival_effect: u16,
}

impl TemporaryQuestPortal {
    pub fn contains(&self, pos: TilePos) -> bool {
        pos.floor == self.min.floor
            && pos.floor == self.max.floor
            && (self.min.x..=self.max.x).contains(&pos.x)
            && (self.min.y..=self.max.y).contains(&pos.y)
    }
}

/// Already qualified facts for one atomic, Channel-local callback projection.
pub enum QuestCallbackProjection {
    /// Restore exactly this revision at an original source deadline.
    TimedTransform {
        due: u64,
        restore: EntryFacts,
    },
    /// Hide the selected base object until its exact revision's reset.
    TimedRemoval {
        due: u64,
        restore: EntryFacts,
    },
    /// The last strike starts one restoration deadline for all four amphoras.
    TimedAmphoras {
        due: u64,
        restore: EntryFacts,
        others: [(u64, u64, EntryFacts); 3],
    },
    /// A source glyph and its native portal share one revision-fenced deadline.
    TimedEntrance {
        due: u64,
        restore: EntryFacts,
        position: TilePos,
        destination: TilePos,
    },
    /// Change a separate shared object and restore only that committed revision.
    TimedRemoteTransform {
        key: u64,
        expected: u64,
        after: EntryFacts,
        restore: EntryFacts,
        due: u64,
    },
    /// A separately selected source object; its own revision fences restoration.
    TimedTargetTransform {
        key: u64,
        expected: u64,
        after: EntryFacts,
        restore: EntryFacts,
        due: u64,
        floor_change_walkable: bool,
    },
    /// Restore a bounded remote group independently of the source lever deadline.
    TimedPassages {
        due: u64,
        entries: Vec<QuestTimedPassage>,
        // Without a restore snapshot the timer only gates another opening.
        source_timer: Option<(u64, Option<EntryFacts>)>,
    },
    /// Each read revision, including cells which do not change, fences the batch.
    ReadsetTransforms {
        entries: Vec<(u64, u64, Option<EntryFacts>)>,
        reset: Option<(u64, EntryFacts)>,
    },
    Portals {
        endpoints: [(TilePos, TilePos, EntryFacts); 2],
        expires: Option<u64>,
    },
    ItemPresence {
        position: TilePos,
        entry: EntryFacts,
    },
    ReleaseMerchant {
        position: TilePos,
    },
    MerchantTrap {
        position: TilePos,
        entry: EntryFacts,
        barricade: Option<(TilePos, EntryFacts)>,
    },
    Scene {
        mutations: Vec<QuestSceneMutation>,
        remove_self: bool,
        source_reset: Option<(u64, EntryFacts)>,
    },
    ItemCycle {
        position: TilePos,
        remove: Option<u64>,
        create: Option<EntryFacts>,
    },
}

#[derive(Clone, Debug)]
struct NaginataPick {
    session: [u8; 16],
    command: u64,
    binding: [u8; 32],
}

type EffectScope = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);
type ScopedMovementEffect = (u64, Option<EffectScope>, TilePos, u16);

/// The movement owner records this only when it removes the exact creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapturedMovementItem {
    pub position: TilePos,
    pub appearance: u16,
    pub creature: CapturedCreature,
}

#[derive(Clone, Debug, Default)]
pub(super) struct CallbackStates {
    pub(super) feroxa_phase: Option<Arc<super::feroxa_map_phases::FeroxaMapPhase>>,
    pub(super) reserved: BTreeSet<u64>,
    pub(super) reserved_positions: BTreeSet<TilePos>,
    scene_reserved_capacity: usize,
    deliveries: BTreeMap<TilePos, BTreeSet<[u8; 16]>>,
    spent_conversions: BTreeSet<u64>,
    pub(super) changed: BTreeMap<u64, (u64, EntryFacts)>,
    pub(super) actions: BTreeMap<u64, Option<u16>>,
    pub(super) hidden: BTreeSet<u64>,
    pub(super) passable: BTreeMap<u64, bool>,
    arena_pillars: BTreeMap<u64, [u8; 16]>,
    arena_recreated: BTreeMap<TilePos, arena_pillars::RecreatedPillar>,
    pub(super) movement_items: BTreeMap<TilePos, Vec<view::ComposedEntry>>,
    captures: BTreeMap<u64, CapturedMovementItem>,
    movement_sequence: u64,
    pub(super) movement_effects: std::collections::VecDeque<ScopedMovementEffect>,
    pub(super) creature_visuals: std::collections::VecDeque<(u64, CreatureVisualKind)>,
    movement_speech: std::collections::VecDeque<(u64, MovementSpeech)>,
    movement_decays: BTreeMap<(u64, u64), MovementDecay>,
    timed_placements: BTreeMap<(u64, EntryId), TilePos>,
    delayed_movement_effects: Vec<(u64, TilePos, u16)>,
    timed_base_items: BTreeMap<u64, u64>,
    timed_movement_items: BTreeMap<(u64, u64), TilePos>,
    portals: BTreeMap<TilePos, DynamicPortal>,
    solid_items: BTreeSet<TilePos>,
    timed_obstructions: BTreeMap<TilePos, (u64, u64)>,
    light_period_solids: BTreeSet<(TilePos, u64)>,
    paid_scene_items: BTreeMap<CommandRef, (TilePos, u64, u16)>,
    scene_items: BTreeMap<(TilePos, u64, u16), (EntryId, bool)>,
    merchant_barricades: BTreeMap<u64, (TilePos, EntryId)>,
    batch_blockers: BTreeSet<TilePos>,
    presences: BTreeMap<u64, (TilePos, EntryId)>,
    naginata_picks: Vec<NaginataPick>,
    mummy_projection: Option<(u8, bool, bool)>,
    pub(super) swaps: BTreeMap<TilePos, Arc<timed_swap::SwappedTile>>,
}

impl BundleFacts {
    /// Select the exact native jar. A decorative jar of the same appearance
    /// never acquires this position and top-level ordinal.
    pub fn mummy_jar_step(&self, base: &super::super::WorldBase, key: u64) -> Option<u8> {
        use oteryn_gameplay_world_change::counter::ordered_use::mummy;
        let (at, ordinal) = view::placement_of(key)?;
        let step = mummy::bindings()?.jars.iter().position(|jar| {
            let (x, y, floor) = jar.cell();
            (
                i32::from(at.x),
                i32::from(at.y),
                i16::from(at.floor),
                ordinal,
            ) == (x, y, floor, jar.ordinal)
        })?;
        self.exact_mummy_entry(base, at, ordinal, mummy::JAR)?;
        u8::try_from(step).ok()
    }

    fn exact_mummy_entry(
        &self,
        base: &super::super::WorldBase,
        at: TilePos,
        ordinal: u8,
        appearance: u16,
    ) -> Option<EntryFacts> {
        if self.house_tile(at) {
            return None;
        }
        let tile = base.tile(at.x, at.y, at.floor)?;
        let (&id, _) = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(ordinal))?;
        // The projection may already own the callback mutex. Authenticate the
        // immutable placement directly, without entering the composed view.
        let facts = self.entry(at, ordinal, id, None, &RotationStates::default())?;
        (facts.appearance_id == appearance).then_some(facts)
    }

    pub fn project_mummy_objects(
        &self,
        base: &super::super::WorldBase,
        state: oteryn_gameplay_world_change::counter::ordered_use::State,
        now_ms: u64,
    ) -> bool {
        use oteryn_gameplay_world_change::counter::ordered_use::mummy;
        let Some(bindings) = mummy::bindings() else {
            return false;
        };
        let (wall, barrier) = mummy::walls(state, now_ms);
        let stamp = (state.broken(), wall, barrier);
        let Ok(mut guard) = self.callbacks.lock() else {
            return false;
        };
        if guard.mummy_projection == Some(stamp) {
            return true;
        }
        let mut staged = (**guard).clone();
        let position = |placement: &mummy::Placement| {
            let (x, y, floor) = placement.cell();
            Some(TilePos {
                x: u16::try_from(x).ok()?,
                y: u16::try_from(y).ok()?,
                floor: i8::try_from(floor).ok()?,
            })
        };
        for (index, jar) in bindings.jars.iter().enumerate() {
            let Some(at) = position(jar) else {
                return false;
            };
            if base.tile(at.x, at.y, at.floor).is_none() {
                continue;
            }
            let Some(key) = placement_key(at, jar.ordinal) else {
                return false;
            };
            let Some(native) = self.exact_mummy_entry(base, at, jar.ordinal, mummy::JAR) else {
                return false;
            };
            let after = if state.broken() & (1 << index) != 0 {
                let Some(mut facts) = self.movement_item_facts(mummy::BROKEN) else {
                    return false;
                };
                facts.bound = true;
                facts
            } else {
                native
            };
            let (revision, before) = staged.changed.get(&key).copied().unwrap_or((0, native));
            if before.appearance_id != after.appearance_id {
                let Some(revision) = revision.checked_add(1) else {
                    return false;
                };
                if staged.key_reserved(key) {
                    return false;
                }
                staged.changed.insert(key, (revision, after));
            }
        }
        for placement in &bindings.walls {
            let Some(at) = position(placement) else {
                return false;
            };
            if base.tile(at.x, at.y, at.floor).is_none() {
                continue;
            }
            let Some(key) = placement_key(at, placement.ordinal) else {
                return false;
            };
            if self
                .exact_mummy_entry(base, at, placement.ordinal, mummy::WALL)
                .is_none()
                || staged.key_reserved(key)
            {
                return false;
            }
            if wall {
                staged.hidden.remove(&key);
            } else {
                staged.hidden.insert(key);
            }
            if barrier || staged.presences.contains_key(&key) {
                let Some(mut facts) = self.movement_item_facts(mummy::BARRIER) else {
                    return false;
                };
                facts.bound = true;
                if !staged.project(
                    key,
                    &QuestCallbackProjection::ItemPresence {
                        position: at,
                        entry: facts,
                    },
                    !barrier,
                ) {
                    return false;
                }
            }
        }
        if !staged.has_capacity(0) {
            return false;
        }
        staged.mummy_projection = Some(stamp);
        *guard = Arc::new(staged);
        true
    }
}

impl CallbackStates {
    fn key_reserved(&self, key: u64) -> bool {
        self.reserved.contains(&key)
            || self.captures.contains_key(&key)
            || view::placement_of(key)
                .map(|(pos, _)| pos)
                .or_else(|| self.movement_item(key).map(|(pos, _)| pos))
                .is_some_and(|position| self.reserved_positions.contains(&position))
    }
    pub(super) fn has_timed_base_transform(&self, pos: TilePos) -> bool {
        placement_key(pos, 0).is_some_and(|first| {
            self.timed_base_items
                .range(first..=first + 63)
                .any(|(key, revision)| {
                    self.changed
                        .get(key)
                        .is_some_and(|(current, _)| current == revision)
                })
        })
    }

    fn position_reserved(&self, position: TilePos) -> bool {
        self.reserved_positions.contains(&position)
            || self.reserved.iter().any(|key| {
                view::placement_of(*key)
                    .map(|(pos, _)| pos)
                    .or_else(|| self.movement_item(*key).map(|(pos, _)| pos))
                    == Some(position)
            })
    }

    fn remove_portals(&mut self, owner: u64) {
        self.portals.retain(|pos, portal| {
            if portal.owner != owner {
                return true;
            }
            if let Some(id) = portal.entry
                && let Some(entries) = self.movement_items.get_mut(pos)
            {
                entries.retain(|entry| entry.source != view::EntrySource::Added(id));
                if entries.is_empty() {
                    self.movement_items.remove(pos);
                }
            }
            false
        });
    }

    fn readset_matches(&self, entries: impl IntoIterator<Item = (u64, u64)>) -> bool {
        self.bounded_readset_matches(entries, 8)
    }

    fn bounded_readset_matches(
        &self,
        entries: impl IntoIterator<Item = (u64, u64)>,
        limit: usize,
    ) -> bool {
        let mut keys = BTreeSet::new();
        for (key, revision) in entries {
            if keys.len() == limit
                || !keys.insert(key)
                || revision == u64::MAX
                || self.hidden.contains(&key)
                || self.changed.get(&key).map_or(0, |(current, _)| *current) != revision
            {
                return false;
            }
        }
        !keys.is_empty()
    }

    fn project(&mut self, owner: u64, projection: &QuestCallbackProjection, close: bool) -> bool {
        match projection {
            QuestCallbackProjection::TimedEntrance {
                due,
                restore,
                position,
                destination,
            } => {
                if close
                    || view::placement_of(owner).map(|(pos, _)| pos) != Some(*position)
                    || self
                        .portals
                        .get(position)
                        .is_some_and(|portal| portal.owner != owner)
                {
                    return false;
                }
                let Some(revision) = self
                    .changed
                    .get(&owner)
                    .map_or(0, |(r, _)| *r)
                    .checked_add(1)
                else {
                    return false;
                };
                self.remove_portals(owner);
                self.movement_decays.insert(
                    (*due, owner),
                    MovementDecay {
                        revision,
                        restore: Some(*restore),
                        period: None,
                        overlay: None,
                    },
                );
                self.portals.insert(
                    *position,
                    DynamicPortal {
                        owner,
                        destination: *destination,
                        entry: None,
                        owner_revision: Some(revision),
                        expires: Some(*due),
                        action: None,
                        arrival_effect: None,
                    },
                );
            }
            QuestCallbackProjection::TimedRemoteTransform {
                key,
                expected,
                after,
                restore,
                due,
            } => {
                if *key == owner
                    || *expected == u64::MAX
                    || self.hidden.contains(key)
                    || self.changed.get(key).map_or(0, |(revision, _)| *revision) != *expected
                {
                    return false;
                }
                let revision = expected + 1;
                self.changed.insert(*key, (revision, *after));
                self.movement_decays.insert(
                    (*due, *key),
                    MovementDecay {
                        revision,
                        restore: Some(*restore),
                        period: None,
                        overlay: None,
                    },
                );
            }
            QuestCallbackProjection::TimedTargetTransform {
                key,
                expected,
                after,
                restore,
                due,
                floor_change_walkable,
            } => {
                if *key == owner
                    || self.hidden.contains(key)
                    || self.changed.get(key).map_or(0, |(r, _)| *r) != *expected
                {
                    return false;
                }
                let Some(revision) = expected.checked_add(1) else {
                    return false;
                };
                self.changed.insert(*key, (revision, *after));
                let overlay =
                    floor_change_walkable.then(|| (false, self.passable.insert(*key, true)));
                self.movement_decays.insert(
                    (*due, *key),
                    MovementDecay {
                        revision,
                        restore: Some(*restore),
                        period: None,
                        overlay,
                    },
                );
            }
            QuestCallbackProjection::TimedPassages {
                due,
                entries,
                source_timer,
            } => {
                if close || !self.project_timed_passages(owner, *due, entries, *source_timer) {
                    return false;
                }
            }
            QuestCallbackProjection::ReadsetTransforms { entries, reset } => {
                if entries.iter().any(|(key, _, _)| *key == owner)
                    // A column puzzle fences all 5 × 5 cells, including unchanged ones.
                    || !self.bounded_readset_matches(
                        entries.iter().map(|(key, revision, _)| (*key, *revision)),
                        25,
                    )
                {
                    return false;
                }
                if let Some((due, restore)) = reset {
                    let Some(revision) = self
                        .changed
                        .get(&owner)
                        .map_or(0, |(r, _)| *r)
                        .checked_add(1)
                    else {
                        return false;
                    };
                    self.movement_decays.insert(
                        (*due, owner),
                        MovementDecay {
                            revision,
                            restore: Some(*restore),
                            period: None,
                            overlay: None,
                        },
                    );
                }
                for (key, revision, after) in entries {
                    if let Some(after) = after {
                        self.changed.insert(*key, (revision + 1, *after));
                    }
                }
            }
            QuestCallbackProjection::TimedAmphoras {
                due,
                restore,
                others,
            } => {
                if close
                    || others.iter().any(|(key, _, _)| *key == owner)
                    || !self
                        .readset_matches(others.iter().map(|(key, revision, _)| (*key, *revision)))
                {
                    return false;
                }
                if !self.project(
                    owner,
                    &QuestCallbackProjection::TimedTransform {
                        due: *due,
                        restore: *restore,
                    },
                    false,
                ) {
                    return false;
                }
                for (key, revision, restore) in others {
                    self.movement_decays.insert(
                        (*due, *key),
                        MovementDecay {
                            revision: *revision,
                            restore: Some(*restore),
                            period: None,
                            overlay: None,
                        },
                    );
                }
            }
            QuestCallbackProjection::TimedTransform { due, restore }
            | QuestCallbackProjection::TimedRemoval { due, restore } => {
                let Some(revision) = self
                    .changed
                    .get(&owner)
                    .map_or(0, |(r, _)| *r)
                    .checked_add(1)
                else {
                    return false;
                };
                let overlay = if matches!(projection, QuestCallbackProjection::TimedRemoval { .. })
                {
                    if close || restore.pickupable || !self.hidden.insert(owner) {
                        return false;
                    }
                    Some((false, self.passable.remove(&owner)))
                } else {
                    None
                };
                self.movement_decays.insert(
                    (*due, owner),
                    MovementDecay {
                        revision,
                        restore: Some(*restore),
                        period: None,
                        overlay,
                    },
                );
            }
            QuestCallbackProjection::Portals { endpoints, expires } => {
                if close {
                    if endpoints
                        .iter()
                        .any(|(pos, _, _)| self.portals.get(pos).is_some_and(|p| p.owner != owner))
                    {
                        return false;
                    }
                    self.remove_portals(owner);
                    return true;
                }
                if endpoints
                    .iter()
                    .any(|(pos, _, _)| self.portals.contains_key(pos))
                {
                    return false;
                }
                for &(pos, destination, facts) in endpoints {
                    let Some(sequence) = self.movement_sequence.checked_add(1) else {
                        return false;
                    };
                    let Some(entry) = EntryId::callback(sequence) else {
                        return false;
                    };
                    self.movement_sequence = sequence;
                    self.movement_items
                        .entry(pos)
                        .or_default()
                        .push(view::ComposedEntry {
                            source: view::EntrySource::Added(entry),
                            facts,
                        });
                    self.portals.insert(
                        pos,
                        DynamicPortal {
                            owner,
                            destination,
                            entry: Some(entry),
                            owner_revision: None,
                            expires: *expires,
                            action: None,
                            arrival_effect: None,
                        },
                    );
                }
            }
            QuestCallbackProjection::ItemPresence {
                position,
                entry: facts,
            } => {
                if let Some((pos, id)) = self.presences.get(&owner).copied() {
                    if pos != *position {
                        return false;
                    }
                    if !close {
                        return true;
                    }
                    if let Some(entries) = self.movement_items.get_mut(&pos) {
                        entries.retain(|entry| entry.source != view::EntrySource::Added(id));
                        if entries.is_empty() {
                            self.movement_items.remove(&pos);
                        }
                    }
                    self.presences.remove(&owner);
                } else if !close {
                    if facts.pickupable || self.presences.values().any(|(pos, _)| pos == position) {
                        return false;
                    }
                    let Some(sequence) = self.movement_sequence.checked_add(1) else {
                        return false;
                    };
                    let Some(entry) = EntryId::callback(sequence) else {
                        return false;
                    };
                    self.movement_sequence = sequence;
                    self.movement_items
                        .entry(*position)
                        .or_default()
                        .push(view::ComposedEntry {
                            source: view::EntrySource::Added(entry),
                            facts: *facts,
                        });
                    self.presences.insert(owner, (*position, entry));
                }
            }
            QuestCallbackProjection::ReleaseMerchant { position } => {
                let Some(entries) = self.movement_items.get_mut(position) else {
                    return false;
                };
                let before = entries.len();
                entries.retain(|entry| {
                    !matches!(entry.source, view::EntrySource::Added(id)
                    if id.get() == owner && entry.facts.appearance_id == FACTS.projected_item)
                });
                if before == entries.len() {
                    return false;
                }
                if entries.is_empty() {
                    self.movement_items.remove(position);
                }
                self.changed.remove(&owner);
            }
            QuestCallbackProjection::MerchantTrap {
                position,
                entry,
                barricade,
            } => {
                if self.merchant_barricades.contains_key(&owner)
                    || barricade.is_some_and(|(pos, _)| self.phase_has_dynamic_blocker(pos))
                {
                    return false;
                }
                for (pos, facts, blocking) in std::iter::once((*position, *entry, false))
                    .chain(barricade.map(|(pos, facts)| (pos, facts, true)))
                {
                    let Some(sequence) = self.movement_sequence.checked_add(1) else {
                        return false;
                    };
                    let Some(id) = EntryId::callback(sequence) else {
                        return false;
                    };
                    if facts.pickupable {
                        return false;
                    }
                    self.movement_sequence = sequence;
                    self.movement_items
                        .entry(pos)
                        .or_default()
                        .push(view::ComposedEntry {
                            source: view::EntrySource::Added(id),
                            facts,
                        });
                    if blocking {
                        self.merchant_barricades.insert(owner, (pos, id));
                    }
                }
            }
            QuestCallbackProjection::Scene {
                mutations,
                remove_self,
                source_reset,
            } => {
                if !project_scene(self, owner, mutations, *remove_self) {
                    return false;
                }
                if let Some((due, restore)) = source_reset
                    && !self.project(
                        owner,
                        &QuestCallbackProjection::TimedTransform {
                            due: *due,
                            restore: *restore,
                        },
                        close,
                    )
                {
                    return false;
                }
            }
            QuestCallbackProjection::ItemCycle {
                position,
                remove,
                create,
            } => {
                if let Some(key) = remove {
                    self.hidden.insert(*key);
                }
                if let Some(facts) = create {
                    let Some(sequence) = self.movement_sequence.checked_add(1) else {
                        return false;
                    };
                    let Some(entry) = EntryId::callback(sequence) else {
                        return false;
                    };
                    self.movement_sequence = sequence;
                    self.movement_items
                        .entry(*position)
                        .or_default()
                        .push(view::ComposedEntry {
                            source: view::EntrySource::Added(entry),
                            facts: *facts,
                        });
                    self.solid_items.insert(*position);
                }
            }
        }
        true
    }
    pub(super) fn movement_item(
        &self,
        id: u64,
    ) -> Option<(TilePos, super::super::overlay::EntryId)> {
        self.movement_items.iter().find_map(|(pos, entries)| {
            entries.iter().find_map(|entry| match entry.source {
                view::EntrySource::Added(entry) if entry.get() == id => Some((*pos, entry)),
                _ => None,
            })
        })
    }
    fn scene_blocks(&self, pos: TilePos) -> bool {
        self.scene_items
            .range((pos, 0, 0)..=(pos, u64::MAX, u16::MAX))
            .any(|(_, (_, passable))| !passable)
    }

    pub(super) fn phase_has_dynamic_blocker(&self, pos: TilePos) -> bool {
        self.solid_items.contains(&pos)
            || self.timed_obstructions.contains_key(&pos)
            || self
                .light_period_solids
                .range((pos, 0)..=(pos, u64::MAX))
                .next()
                .is_some()
            || self.scene_blocks(pos)
            || self.batch_blockers.contains(&pos)
            || self.merchant_barricades.values().any(|(at, _)| *at == pos)
    }

    pub(super) fn clear_feroxa_scenery(&mut self, inside: impl Fn(TilePos) -> bool) {
        let key_inside = |key: &u64| view::placement_of(*key).is_some_and(|(p, _)| inside(p));
        self.changed.retain(|key, _| !key_inside(key));
        self.hidden.retain(|key| !key_inside(key));
        self.passable.retain(|key, _| !key_inside(key));
        self.movement_decays.retain(|(_, key), _| !key_inside(key));
        self.timed_base_items.retain(|key, _| !key_inside(key));
        let cleared = |p: &TilePos| {
            p.floor == FACTS.feroxa_floor
                && (FACTS.feroxa_x.0..=FACTS.feroxa_x.1).contains(&p.x)
                && (FACTS.feroxa_y.0..=FACTS.feroxa_y.1).contains(&p.y)
        };
        self.movement_items.retain(|p, _| !cleared(p));
        self.timed_movement_items.retain(|_, p| !cleared(p));
        self.captures
            .retain(|_, capture| !cleared(&capture.position));
        self.solid_items.retain(|p| !cleared(p));
        self.timed_obstructions.retain(|p, _| !cleared(p));
        self.light_period_solids.retain(|(p, _)| !cleared(p));
        self.scene_items.retain(|(p, _, _), _| !cleared(p));
        self.paid_scene_items.retain(|_, (p, _, _)| !cleared(p));
        self.merchant_barricades.retain(|_, (pos, _)| !cleared(pos));
        self.batch_blockers.retain(|p| !inside(*p));
        self.portals.retain(|p, _| !cleared(p));
        self.timed_placements.retain(|_, p| !cleared(p));
        self.presences.retain(|_, (p, _)| !cleared(p));
    }

    fn emit_effect(&mut self, scope: Option<EffectScope>, pos: TilePos, effect: u16) -> bool {
        let Some(sequence) = self.movement_sequence.checked_add(1) else {
            return false;
        };
        if !self.has_capacity(usize::from(self.movement_effects.len() < 512)) {
            return false;
        }
        self.movement_sequence = sequence;
        if self.movement_effects.len() == 512 {
            self.movement_effects.pop_front();
        }
        self.movement_effects
            .push_back((sequence, scope, pos, effect));
        true
    }

    pub(super) fn has_capacity(&self, additional: usize) -> bool {
        let used = self.feroxa_phase.as_ref().map_or(0, |p| p.footprint())
            + self.naginata_picks.len()
            + self.reserved.len()
            + self.arena_pillars.len()
            + self.arena_recreated.len()
            + self.reserved_positions.len()
            + self.scene_reserved_capacity
            + self.changed.len()
            + self.actions.len()
            + self.hidden.len()
            + self.movement_decays.len()
            + self.timed_placements.len()
            + self.delayed_movement_effects.len()
            + self.timed_base_items.len()
            + self.timed_movement_items.len()
            + self.movement_effects.len()
            + self.creature_visuals.len()
            + self.movement_speech.len()
            + self.portals.len()
            + self.solid_items.len()
            + self.timed_obstructions.len()
            + self.light_period_solids.len()
            + self.scene_items.len()
            + self.paid_scene_items.len()
            + self.merchant_barricades.len()
            + self.batch_blockers.len()
            + self.swap_footprint()
            + self.movement_items.values().map(Vec::len).sum::<usize>();
        used.saturating_add(additional) < super::super::overlay::OVERLAY_BUDGET_BYTES / 512
    }
}

/// A reservation owns one map revision without holding a mutex across a durable pass.
pub struct SourceBossLeverProjection {
    callbacks: Arc<Mutex<Arc<CallbackStates>>>,
    changes: Vec<(u64, u64, EntryFacts)>,
    reserved: bool,
}

impl SourceBossLeverProjection {
    pub fn publish(mut self) {
        let mut states = self
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let states = Arc::make_mut(&mut states);
        for &(key, next, after) in &self.changes {
            states.reserved.remove(&key);
            states.changed.insert(key, (next, after));
        }
        self.reserved = false;
    }
}

impl Drop for SourceBossLeverProjection {
    fn drop(&mut self) {
        if self.reserved {
            let mut states = self
                .callbacks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let states = Arc::make_mut(&mut states);
            for &(key, _, _) in &self.changes {
                states.reserved.remove(&key);
            }
        }
    }
}

/// A timed scene creation holds the source and its output tile across durable I/O.
pub struct PreparedTimedScene<'a> {
    callbacks: &'a Mutex<Arc<CallbackStates>>,
    key: u64,
    after: (u64, EntryFacts),
    position: TilePos,
    creation: Option<(EntryId, EntryFacts, bool)>,
    reset: MovementDecay,
    payment: Option<CommandRef>,
    appearance: u16,
    published: bool,
}

impl PreparedTimedScene<'_> {
    pub fn item_key(&self) -> Option<u64> {
        self.creation.map(|(id, _, _)| id.get())
    }
    fn release(&self, states: &mut CallbackStates) {
        states.reserved.remove(&self.key);
        states.reserved_positions.remove(&self.position);
        states.scene_reserved_capacity -=
            2 * usize::from(self.creation.is_some()) + usize::from(self.payment.is_some());
    }

    pub fn publish(mut self, due: u64) {
        let mut states = self
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let states = Arc::make_mut(&mut states);
        self.release(states);
        if let Some((id, facts, passable)) = self.creation {
            states
                .movement_items
                .entry(self.position)
                .or_default()
                .push(view::ComposedEntry {
                    source: view::EntrySource::Added(id),
                    facts,
                });
            states.scene_items.insert(
                (self.position, self.key, facts.appearance_id),
                (id, passable),
            );
        }
        if let Some(payment) = self.payment {
            states
                .paid_scene_items
                .insert(payment, (self.position, self.key, self.appearance));
        }
        states.changed.insert(self.key, self.after);
        states
            .movement_decays
            .insert((due, self.key), self.reset.clone());
        self.published = true;
    }
}

impl Drop for PreparedTimedScene<'_> {
    fn drop(&mut self) {
        if self.published {
            return;
        }
        let mut states = self
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.release(Arc::make_mut(&mut states));
    }
}

/// Holds the source revision, tile and capacity across the selected-item commit.
pub struct PreparedTimedPlacement<'a> {
    callbacks: &'a Mutex<Arc<CallbackStates>>,
    key: u64,
    after: (u64, EntryFacts),
    position: TilePos,
    id: EntryId,
    facts: EntryFacts,
    published: bool,
}

impl PreparedTimedPlacement<'_> {
    pub fn publish(mut self, due: u64) {
        let mut states = self
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let states = Arc::make_mut(&mut states);
        self.release(states);
        states.changed.insert(self.key, self.after);
        states
            .movement_items
            .entry(self.position)
            .or_default()
            .push(view::ComposedEntry {
                source: view::EntrySource::Added(self.id),
                facts: self.facts,
            });
        states
            .timed_placements
            .insert((due, self.id), self.position);
        self.published = true;
    }

    fn release(&self, states: &mut CallbackStates) {
        states.reserved.remove(&self.key);
        states.reserved_positions.remove(&self.position);
        states.scene_reserved_capacity -= 1;
    }
}

impl Drop for PreparedTimedPlacement<'_> {
    fn drop(&mut self) {
        if !self.published {
            let mut states = self
                .callbacks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.release(Arc::make_mut(&mut states));
        }
    }
}

/// An unpublished scene holds its exact keys, new entry ids and overlay capacity.
#[derive(Debug)]
pub struct PreparedSceneClose {
    callbacks: Arc<Mutex<Arc<CallbackStates>>>,
    keys: BTreeSet<u64>,
    positions: BTreeSet<TilePos>,
    capacity: usize,
    staged: Arc<CallbackStates>,
    owner: u64,
    creations: Vec<(TilePos, usize, bool)>,
    published: bool,
}

impl PreparedSceneClose {
    fn release(&self, states: &mut CallbackStates) {
        for key in &self.keys {
            states.reserved.remove(key);
        }
        for position in &self.positions {
            states.reserved_positions.remove(position);
        }
        states.scene_reserved_capacity -= self.capacity;
    }

    pub fn publish(self) {
        self.publish_with_delivery(None);
    }

    pub fn publish_with_delivery(mut self, delivery: Option<(TilePos, [u8; 16])>) {
        let mut states = self
            .callbacks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let states = Arc::make_mut(&mut states);
        self.release(states);
        if let Some((cell, item)) = delivery {
            states.deliveries.entry(cell).or_default().insert(item);
        }
        // Presentations and unrelated map facts can change while custody commits.
        // Publish just the fields owned by the staged scene.
        for key in &self.keys {
            if let Some(changed) = self.staged.changed.get(key) {
                states.changed.insert(*key, *changed);
            }
            if let Some(action) = self.staged.actions.get(key) {
                states.actions.insert(*key, *action);
            }
            if self.staged.hidden.contains(key) {
                states.hidden.insert(*key);
            } else {
                states.hidden.remove(key);
            }
            if let Some(passable) = self.staged.passable.get(key) {
                states.passable.insert(*key, *passable);
            } else {
                states.passable.remove(key);
            }
        }
        for &(position, original, blocks) in &self.creations {
            if let Some(entries) = self.staged.movement_items.get(&position) {
                states
                    .movement_items
                    .entry(position)
                    .or_default()
                    .extend(entries.iter().skip(original).copied());
            }
            states.scene_items.extend(
                self.staged
                    .scene_items
                    .range((position, self.owner, 0)..=(position, self.owner, u16::MAX))
                    .map(|(&key, &value)| (key, value)),
            );
            if blocks {
                states.solid_items.insert(position);
            }
        }
        self.published = true;
    }
}

impl Drop for PreparedSceneClose {
    fn drop(&mut self) {
        if !self.published {
            let mut states = self
                .callbacks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.release(Arc::make_mut(&mut states));
        }
    }
}

impl BundleFacts {
    /// Fence up to eight already qualified map placements without transforming
    /// them. The synchronous consequence runs under the same map owner lock,
    /// so an arrival can publish its prepared spawn while charges stay intact.
    /// The caller retains the Channel owner and must not reenter map callbacks
    /// from `publish`, or perform asynchronous/durable work inside this lock.
    pub fn with_quest_readset<R>(
        &self,
        readset: &[(u64, u64)],
        publish: impl FnOnce() -> R,
    ) -> Option<R> {
        let states = self.callbacks.lock().ok()?;
        if !states.readset_matches(readset.iter().copied()) {
            return None;
        }
        let result = publish();
        drop(states);
        Some(result)
    }

    /// Bind a protected movement-created Item to the callback which owns its
    /// presence. Readsets fence the owner's revision, including removal/expiry,
    /// rather than treating a volatile entry id as an immutable base placement.
    pub fn quest_callback_presence_readset(
        &self,
        position: TilePos,
        entry: EntryId,
    ) -> Option<(u64, u64)> {
        let states = self.callbacks.lock().ok()?;
        let (&owner, _) = states
            .presences
            .iter()
            .find(|(_, (pos, id))| *pos == position && *id == entry)?;
        // The owner may be hidden: a use that removes its target keeps the item it placed.
        let revision = states.changed.get(&owner).map_or(0, |(rev, _)| *rev);
        (revision != u64::MAX).then_some((owner, revision))
    }

    /// A transformed or removed entry changes floor routing with its visible stack.
    /// Unchanged tiles keep the compact boot-time table and incur no stack scan.
    pub(crate) fn projected_floor_mask(
        &self,
        base: &super::super::WorldBase,
        pos: TilePos,
    ) -> Option<u8> {
        let states = self.callbacks.lock().ok().map(|s| Arc::clone(&s))?;
        let rotations = self.rotations.lock().ok().map(|s| Arc::clone(&s))?;
        let first = placement_key(pos, 0)?;
        if states.phase_entry(pos, 0).is_some() {
            return Some(0);
        }
        let dug_bear_cave_hole = pos == super::source_bindings::DRAGON_CORPSE_HOLE
            && base.tile(pos.x, pos.y, pos.floor)?.appearance(0) == Some(FACTS.ground)
            && rotations
                .get(&first)
                .is_some_and(|(_, entry)| entry.appearance_id == FACTS.opening);
        if states.changed.range(first..=first + 63).next().is_none()
            && states.hidden.range(first..=first + 63).next().is_none()
            && rotations.range(first..=first + 63).next().is_none()
            && !dug_bear_cave_hole
        {
            return None;
        }
        let facts = PinnedFacts {
            facts: self,
            callbacks: Some(states),
            doors: self.doors.snapshot(),
            rotations: Some(rotations),
        };
        let tile = base.tile(pos.x, pos.y, pos.floor)?;
        let mut mask = 0;
        for (ordinal, (&id, _)) in tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, d)| **d == 0)
            .enumerate()
        {
            let ordinal = u8::try_from(ordinal).ok()?;
            if facts.base_hidden(placement_key(pos, ordinal)?) {
                continue;
            }
            let entry = facts.base_entry(pos, ordinal, id)?;
            let family = match entry.definition {
                MapDefinition::Item(_) => Family::Item,
                MapDefinition::Terrain(_) => Family::Terrain,
            };
            mask |= palette_mask(
                family,
                &format!("oteryn:terrain.tibia.i{}", entry.appearance_id),
            );
        }
        Some(mask)
    }

    /// The six source rock hits are Channel-local, like the rock's removal.
    /// Retain their exact command payload bindings beside that projection across reconnect.
    pub fn naginata_pick_replay(
        &self,
        session: [u8; 16],
        command: u64,
        payload: &[u8],
    ) -> Option<bool> {
        let binding: [u8; 32] = Sha256::digest(payload).into();
        self.callbacks
            .lock()
            .ok()?
            .naginata_picks
            .iter()
            .find(|hit| hit.session == session && hit.command == command)
            .map(|hit| hit.binding == binding)
    }

    /// Crystal register_actions.lua:751-774: the sixth shared pick removes the
    /// exact Naginata rock. The runtime owner applies its physical hit in the same
    /// turn; a refused hit leaves both the counter and the map unchanged.
    #[allow(
        clippy::too_many_arguments,
        reason = "exact map state, command binding and health-owner commit"
    )]
    pub fn apply_naginata_pick(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        session: [u8; 16],
        command: u64,
        payload: &[u8],
        hit: impl FnOnce() -> bool,
    ) -> bool {
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        if pos
            != (TilePos {
                x: FACTS.pick_x,
                y: FACTS.pick_y,
                floor: FACTS.pick_floor,
            })
            || after.appearance_id != FACTS.pick_result
            || self.action_at(key) != Some(FACTS.pick_action)
            || command == 0
            || payload.len() > oteryn_protocol_oteryn::world_object::MAX_USE_INTENT_BYTES
        {
            return false;
        }
        let binding = Sha256::digest(payload).into();
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.naginata_picks.len() >= 6
            || states
                .naginata_picks
                .iter()
                .any(|hit| hit.session == session && hit.command == command)
            || states
                .changed
                .get(&key)
                .map_or(0, |(revision, _)| *revision)
                != expected
            || expected != states.naginata_picks.len() as u64
            || !states.has_capacity(2)
        {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        if states.naginata_picks.try_reserve(1).is_err() || !hit() {
            return false;
        }
        states.naginata_picks.push(NaginataPick {
            session,
            command,
            binding,
        });
        states.changed.insert(key, (expected + 1, after));
        if states.naginata_picks.len() == 6 {
            states.hidden.insert(key);
        }
        true
    }

    pub fn emit_creature_visual(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        cue: CreatureVisualCue,
    ) -> bool {
        if !cue.current(runtime) {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        let Some(sequence) = states.movement_sequence.checked_add(1) else {
            return false;
        };
        if !states.has_capacity(usize::from(states.creature_visuals.len() < 512)) {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        states.movement_sequence = sequence;
        if states.creature_visuals.len() == 512 {
            states.creature_visuals.pop_front();
        }
        states
            .creature_visuals
            .push_back((sequence, cue.into_kind()));
        true
    }
    pub fn creature_visuals_since(&self, after: u64) -> Vec<(u64, CreatureVisualKind)> {
        self.callbacks
            .lock()
            .map(|states| {
                states
                    .creature_visuals
                    .iter()
                    .filter(|(sequence, _)| *sequence > after)
                    .copied()
                    .collect()
            })
            .unwrap_or_default()
    }
    /// Records a committed monster step for the dispatch-owned trap pass.
    pub fn record_monster_step(&self, step: MonsterStep) -> bool {
        let Ok(mut steps) = self.monster_steps.lock() else {
            return false;
        };
        if steps.len() == 4096 {
            steps.pop_front();
        }
        steps.push_back(step);
        true
    }

    /// Takes committed monster steps in commit order.
    pub fn take_monster_steps(&self) -> Vec<MonsterStep> {
        self.monster_steps
            .lock()
            .map(|mut steps| steps.drain(..).collect())
            .unwrap_or_default()
    }

    /// Crystal snow.lua:14-21 and items.xml:18274 onwards: transform and arm one decay.
    pub fn start_movement_decay(
        &self,
        key: u64,
        restore: EntryFacts,
        appearance: u16,
        now: u64,
        delay_us: u64,
    ) -> bool {
        let Some(due) = now.checked_add(delay_us) else {
            return false;
        };
        let Some(mut after) = self.movement_item_facts(appearance) else {
            return false;
        };
        // A ground Item retains its terrain role and original placement attributes.
        after.terrain_kind = restore.terrain_kind;
        after.blocks_projectile = restore.blocks_projectile;
        after.pickupable = restore.pickupable;
        after.bound = restore.bound;
        after.count = restore.count;
        after.sub_type = restore.sub_type;
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.key_reserved(key) {
            return false;
        }
        let Some(revision) = states
            .changed
            .get(&key)
            .map_or(0, |(r, _)| *r)
            .checked_add(1)
        else {
            return false;
        };
        if !states.has_capacity(2) {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        states.changed.insert(key, (revision, after));
        states.movement_decays.insert(
            (due, key),
            MovementDecay {
                revision,
                restore: Some(restore),
                period: None,
                overlay: None,
            },
        );
        true
    }

    /// Publish an unbound base Item's replacement and collision in one revision.
    /// The Channel timer restores the original facts only at that revision.
    pub fn transform_base_item_until(
        &self,
        key: u64,
        expected: u64,
        before: EntryFacts,
        after: EntryFacts,
        due: u64,
    ) -> bool {
        self.override_blocks(after) == Some(false)
            && self.publish_timed_base_item(key, expected, before, after, due)
    }

    /// Project a timed startup state with the same revision and collision owner.
    /// Both states must be immovable, non-ground native entries with known collision.
    pub fn start_timed_tile_transform(
        &self,
        key: u64,
        expected: u64,
        before: EntryFacts,
        after: EntryFacts,
        due: u64,
    ) -> bool {
        self.timed_tile_replacement(before).is_some()
            && self.timed_tile_replacement(after).is_some()
            && self.publish_timed_base_item(key, expected, before, after, due)
    }

    pub fn timed_tile_replacement(&self, entry: EntryFacts) -> Option<bool> {
        if entry.bound || entry.pickupable || entry.terrain_kind.is_some() {
            return None;
        }
        self.override_blocks(entry).map(|blocked| !blocked)
    }

    fn publish_timed_base_item(
        &self,
        key: u64,
        expected: u64,
        before: EntryFacts,
        after: EntryFacts,
        due: u64,
    ) -> bool {
        let Some(passable) = self.override_blocks(after).map(|blocked| !blocked) else {
            return false;
        };
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        if self.house_tile(pos)
            || before.bound
            || before.pickupable
            || !matches!(before.definition, MapDefinition::Item(_))
            // A native wall Item can carry a Terrain classification in the base palette.
            || !matches!(before.terrain_kind, None | Some(TerrainKind::Wall))
            || after.pickupable
            || expected >= u64::MAX - 1
        {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.key_reserved(key)
            || states.position_reserved(pos)
            || states.hidden.contains(&key)
            || states.changed.get(&key).map_or(0, |(r, _)| *r) != expected
            || !states.has_capacity(4)
        {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        let revision = expected + 1;
        let previous_passable = states.passable.insert(key, passable);
        states.changed.insert(key, (revision, after));
        states.timed_base_items.insert(key, revision);
        states.movement_decays.insert(
            (due, key),
            MovementDecay {
                revision,
                restore: Some(before),
                period: None,
                overlay: Some((false, previous_passable)),
            },
        );
        true
    }

    /// Publish a source-trap transition and schedule the reverse transition as one revision.
    pub fn cycle_base_movement_item(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        alternate: EntryFacts,
        now: u64,
        period: NonZeroU64,
    ) -> bool {
        let (Some(revision), Some(due)) = (expected.checked_add(1), now.checked_add(period.get()))
        else {
            return false;
        };
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        let current = states.changed.get(&key).map_or_else(
            || states.phase_revision(key).unwrap_or(0),
            |(revision, _)| *revision,
        );
        if current != expected
            || states.key_reserved(key)
            || states.hidden.contains(&key)
            || !states.has_capacity(2)
        {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        states.changed.insert(key, (revision, after));
        states.movement_decays.insert(
            (due, key),
            MovementDecay {
                revision,
                restore: Some(alternate),
                period: Some(period),
                overlay: None,
            },
        );
        true
    }

    /// A packed appearance alone cannot stand in for a live timed transformation.
    pub fn timed_base_item_active(&self, key: u64) -> bool {
        self.callbacks.lock().is_ok_and(|states| {
            states
                .changed
                .get(&key)
                .is_some_and(|(revision, _)| states.timed_base_items.get(&key) == Some(revision))
        })
    }

    pub fn next_movement_decay_time(&self) -> Option<u64> {
        let states = self.callbacks.lock().ok()?;
        states
            .movement_decays
            .iter()
            .find(|((_, key), _)| !states.key_reserved(*key))
            .map(|((due, _), _)| *due)
            .into_iter()
            .chain(states.portals.values().filter_map(|p| p.expires))
            .chain(
                states
                    .timed_placements
                    .first_key_value()
                    .map(|((due, _), _)| *due),
            )
            .chain(
                states
                    .timed_movement_items
                    .iter()
                    .find(|((_, key), pos)| {
                        !states.key_reserved(*key) && !states.position_reserved(**pos)
                    })
                    .map(|((due, _), _)| *due),
            )
            .chain(
                states
                    .timed_placements
                    .first_key_value()
                    .map(|((due, _), _)| *due),
            )
            .chain(
                states
                    .delayed_movement_effects
                    .iter()
                    .map(|(due, _, _)| *due),
            )
            .chain(states.timed_obstructions.values().map(|(due, _)| *due))
            .chain(states.next_swap_due())
            .min()
    }

    /// The current Channel owner drains this even while no player is walking.
    /// An intervening transform invalidates the old timer's exact object revision.
    pub fn expire_movement_items(&self, now: u64) -> usize {
        let Ok(mut states) = self.callbacks.lock() else {
            return 0;
        };
        let states = Arc::make_mut(&mut states);
        let mut changed = states.expire_swaps(now);
        while states
            .timed_placements
            .first_key_value()
            .is_some_and(|((due, _), _)| *due <= now)
        {
            let Some(((_, id), position)) = states.timed_placements.pop_first() else {
                break;
            };
            if let Some(entries) = states.movement_items.get_mut(&position) {
                let before = entries.len();
                entries.retain(|entry| entry.source != view::EntrySource::Added(id));
                changed += usize::from(before != entries.len());
                if entries.is_empty() {
                    states.movement_items.remove(&position);
                }
            }
        }
        states.timed_obstructions.retain(|pos, (due, key)| {
            if *due > now {
                return true;
            }
            if let Some(entries) = states.movement_items.get_mut(pos) {
                entries.retain(|entry| {
                    !matches!(entry.source,
                    view::EntrySource::Added(id) if id.get() == *key)
                });
                if entries.is_empty() {
                    states.movement_items.remove(pos);
                }
            }
            states.changed.remove(key);
            changed += 1;
            false
        });
        while states
            .timed_placements
            .first_key_value()
            .is_some_and(|((due, _), _)| *due <= now)
        {
            let Some(((_, id), position)) = states.timed_placements.pop_first() else {
                break;
            };
            if let Some(entries) = states.movement_items.get_mut(&position) {
                let before = entries.len();
                entries.retain(|entry| entry.source != view::EntrySource::Added(id));
                changed += usize::from(before != entries.len());
                if entries.is_empty() {
                    states.movement_items.remove(&position);
                }
            }
        }
        let expired: BTreeSet<_> = states
            .portals
            .values()
            .filter(|p| p.expires.is_some_and(|due| due <= now))
            .map(|p| p.owner)
            .collect();
        for owner in expired {
            states.remove_portals(owner);
            changed += 1;
        }
        let due: Vec<_> = states
            .movement_decays
            .range(..=(now, u64::MAX))
            .filter(|((_, key), _)| !states.key_reserved(*key))
            .map(|(key, _)| *key)
            .collect();
        for at in due {
            let Some(decay) = states.movement_decays.remove(&at) else {
                continue;
            };
            let Some(restore) = decay.restore else {
                continue;
            };
            let key = at.1;
            if states.timed_base_items.get(&key) == Some(&decay.revision) {
                states.timed_base_items.remove(&key);
            }
            if let Some(&(current_revision, before)) = states.changed.get(&key)
                && current_revision == decay.revision
                && let Some(revision) = decay.revision.checked_add(1)
            {
                states.changed.insert(key, (revision, restore));
                if let Some(period) = decay.period
                    && let Some(due) = now.checked_add(period.get())
                {
                    states.movement_decays.insert(
                        (due, key),
                        MovementDecay {
                            revision,
                            restore: Some(before),
                            period: Some(period),
                            overlay: None,
                        },
                    );
                }
                if let Some((hidden, passable)) = decay.overlay {
                    if hidden {
                        states.hidden.insert(key);
                    } else {
                        states.hidden.remove(&key);
                    }
                    if let Some(passable) = passable {
                        states.passable.insert(key, passable);
                    } else {
                        states.passable.remove(&key);
                    }
                }
                changed += 1;
            }
        }
        let expired_items: Vec<_> = states
            .timed_movement_items
            .range(..=(now, u64::MAX))
            .filter(|((_, key), pos)| {
                !states.key_reserved(*key) && !states.position_reserved(**pos)
            })
            .map(|(key, pos)| (*key, *pos))
            .collect();
        for (timer, pos) in expired_items {
            let key = timer.1;
            states.timed_movement_items.remove(&timer);
            if let Some(entries) = states.movement_items.get_mut(&pos) {
                let before = entries.len();
                entries.retain(|entry| !matches!(entry.source, view::EntrySource::Added(id) if id.get() == key));
                changed += before - entries.len();
                if entries.is_empty() {
                    states.movement_items.remove(&pos);
                }
            }
            states.changed.remove(&key);
        }
        let effects: Vec<_> = states
            .delayed_movement_effects
            .extract_if(.., |(due, _, _)| *due <= now)
            .collect();
        for (_, position, effect) in effects {
            changed += usize::from(states.emit_effect(None, position, effect));
        }
        changed
    }
    /// Change one encounter-owned scene entry. Its matching removal never mutates
    /// a source tile or an identical item owned by a different lever.
    pub fn project_encounter_item(
        &self,
        owner: u64,
        position: TilePos,
        appearance: u16,
        solid: bool,
        remove: bool,
    ) -> bool {
        let Ok(mut current) = self.callbacks.lock() else {
            return false;
        };
        if self.house_tile(position) || current.position_reserved(position) {
            return false;
        }
        let edit = if remove {
            QuestSceneMutation::RemoveCreated {
                alternate: None,
                position,
                appearance,
                allow_missing: true,
            }
        } else {
            let Some(facts) = self.movement_item_facts(appearance) else {
                return false;
            };
            if !current.has_capacity(2) {
                return false;
            }
            QuestSceneMutation::Create {
                position,
                facts,
                passable: !solid,
                payment: None,
                reuse_existing: true,
                destination: None,
            }
        };
        let mut staged = Arc::clone(&current);
        if !project_scene(Arc::make_mut(&mut staged), owner, &[edit], false) {
            return false;
        }
        *current = staged;
        true
    }

    /// A timed encounter portal shares the existing World projection and
    /// expiration owner. A conflicting portal or reserved tile refuses both ends.
    pub fn project_encounter_portal(
        &self,
        owner: u64,
        endpoints: Option<(TilePos, TilePos, u16, u64)>,
    ) -> bool {
        let Ok(mut state) = self.callbacks.lock() else {
            return false;
        };
        let Some((from, to, appearance, expires)) = endpoints else {
            if state.portals.values().any(|portal| portal.owner == owner) {
                Arc::make_mut(&mut state).remove_portals(owner);
            }
            return true;
        };
        if state
            .portals
            .get(&from)
            .is_some_and(|p| p.owner == owner && p.destination == to && p.expires == Some(expires))
        {
            return true;
        }
        let Some(entry) = self.movement_item_facts(appearance) else {
            return false;
        };
        if from == to
            || !state.has_capacity(4)
            || [from, to]
                .iter()
                .any(|pos| self.house_tile(*pos) || state.position_reserved(*pos))
        {
            return false;
        }
        let mut next = (**state).clone();
        next.remove_portals(owner);
        if !next.project(
            owner,
            &QuestCallbackProjection::Portals {
                endpoints: [(from, to, entry), (to, from, entry)],
                expires: Some(expires),
            },
            false,
        ) {
            return false;
        }
        *state = Arc::new(next);
        true
    }

    /// Publish or consume the volatile fire owned by an admitted Arbaziloth lever.
    pub fn project_arbaziloth_fire(&self, owner: u64, position: TilePos, close: bool) -> bool {
        let Some(facts) = self.movement_item_facts(FACTS.arbaziloth_fire) else {
            return false;
        };
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if self.house_tile(position)
            || states.position_reserved(position)
            || (!close && !states.has_capacity(2))
        {
            return false;
        }
        Arc::make_mut(&mut states).project(
            owner,
            &QuestCallbackProjection::ItemPresence {
                position,
                entry: facts,
            },
            close,
        )
    }

    /// Materialize a source-owned, attributed step marker. Its quest callback
    /// owns admission; the marker has no unconditional map destination.
    pub fn project_quest_death_portal(
        &self,
        owner: u64,
        position: TilePos,
        appearance: u16,
        action: u16,
        close: bool,
    ) -> bool {
        let Some(mut facts) = self.movement_item_facts(appearance) else {
            return false;
        };
        facts.bound = true;
        facts.pickupable = false;
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if self.house_tile(position)
            || states.position_reserved(position)
            || (!close && !states.has_capacity(3))
        {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        let previous = states.presences.get(&owner).map(|(_, id)| *id);
        if !states.project(
            owner,
            &QuestCallbackProjection::ItemPresence {
                position,
                entry: facts,
            },
            close,
        ) {
            return false;
        }
        if close {
            if let Some(id) = previous {
                states.actions.remove(&id.get());
            }
        } else if let Some((_, id)) = states.presences.get(&owner) {
            states.actions.insert(id.get(), Some(action));
        }
        true
    }

    /// A movement callback may use a served Item even if the bundle never places that state.
    /// Unlike lever callbacks, house furniture movement is explicitly allowed by the source.
    pub fn movement_item_facts(&self, appearance: u16) -> Option<EntryFacts> {
        if let Some(facts) = self.movement_definitions.get(&appearance) {
            return Some(*facts);
        }
        let mut entries = self
            .palette
            .iter()
            .filter(|p| p.facts.appearance_id == appearance);
        let facts = entries.next()?.facts;
        entries.next().is_none().then_some(facts)
    }

    /// Transform the actual current source object and its action under the same
    /// callback owner commit. Other bound attributes, including destination,
    /// unique id and description, remain on the same physical placement.
    pub fn transform_movement_item_with_action(
        &self,
        key: u64,
        expected_revision: u64,
        expected_appearance: u16,
        appearance: u16,
        action: Option<u16>,
    ) -> bool {
        if self.object_revision(key) != expected_revision {
            return false;
        }
        let Some(mut after) = self.movement_item_facts(appearance) else {
            return false;
        };
        if appearance == FACTS.movement_trigger {
            after.pickupable = false;
        }
        let Some(original) = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()
            .and_then(|index| self.palette.get(self.placements[index].1.palette as usize))
        else {
            return false;
        };
        let passable = self.palette.iter().find_map(|entry| {
            (entry.static_surface
                && entry.facts.definition == after.definition
                && entry.facts.appearance_id == appearance)
                .then_some(!entry.solid)
        });
        let Ok(mut state) = self.callbacks.lock() else {
            return false;
        };
        let current = state.changed.get(&key);
        if current.map_or(0, |(revision, _)| *revision) != expected_revision
            || current.map_or(original.facts.appearance_id, |(_, facts)| {
                facts.appearance_id
            }) != expected_appearance
            || state.hidden.contains(&key)
            || expected_revision == u64::MAX
            || !state.has_capacity(
                usize::from(!state.changed.contains_key(&key))
                    + usize::from(!state.actions.contains_key(&key))
                    + usize::from(passable.is_some() && !state.passable.contains_key(&key)),
            )
        {
            return false;
        }
        let state = Arc::make_mut(&mut state);
        state.changed.insert(key, (expected_revision + 1, after));
        state.actions.insert(key, action);
        if let Some(passable) = passable {
            state.passable.insert(key, passable);
        }
        true
    }

    /// The bath's occupied state cannot be picked up while its player stands inside it.
    pub fn transform_movement_item(&self, key: u64, appearance: u16) -> bool {
        if key >> 62 == 2 {
            return self.compare_transform_movement_item(
                key,
                self.object_revision(key),
                appearance,
            );
        }
        let Some(mut after) = self.movement_item_facts(appearance) else {
            return false;
        };
        if appearance == FACTS.movement_trigger {
            after.pickupable = false;
        }
        self.transform_movement_item_facts(key, after)
    }

    /// Transform one base placement to exact captured facts. A restore names the
    /// original placement's own facts, so an appearance shared by several
    /// palette entries stays restorable.
    pub fn transform_movement_item_facts(&self, key: u64, after: EntryFacts) -> bool {
        if key >> 62 == 2 {
            return false;
        }
        let appearance = after.appearance_id;
        // These source-published states have no inventory Item identity. Their
        // native collision must change in the same existing map callback commit
        // as their visible state (Bakragore's four flame pairs).
        if let Some(passable) = self.palette.iter().find_map(|entry| {
            (entry.static_surface
                && entry.facts.definition == after.definition
                && entry.facts.appearance_id == appearance)
                .then_some(!entry.solid)
        }) {
            return self.apply_quest_callback(
                key,
                self.object_revision(key),
                after,
                &[],
                &[(key, after, passable)],
                false,
                None,
            );
        }
        self.apply_quest_callback(key, self.object_revision(key), after, &[], &[], false, None)
    }
    /// Transform one callback-created item without replacing its native identity.
    /// Base, durable Ground/House and stable world-change objects have other owners.
    pub fn compare_transform_movement_item(
        &self,
        key: u64,
        expected: u64,
        appearance: u16,
    ) -> bool {
        self.transform_movement_item_with(key, expected, appearance, |_| true)
    }

    /// Commit the owner operation after checking the exact volatile entry and before
    /// publishing its replacement. The closure must not reenter map facts.
    pub fn transform_movement_item_with(
        &self,
        key: u64,
        expected: u64,
        appearance: u16,
        consume: impl FnOnce(EntryFacts) -> bool,
    ) -> bool {
        if key >> 62 != 2 || expected == u64::MAX {
            return false;
        }
        let Some(mut after) = self.movement_item_facts(appearance) else {
            return false;
        };
        if appearance == FACTS.movement_trigger {
            after.pickupable = false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.captures.contains_key(&key)
            || states
                .changed
                .get(&key)
                .map_or(0, |(revision, _)| *revision)
                != expected
            || !states.has_capacity(usize::from(!states.changed.contains_key(&key)))
        {
            return false;
        }
        let Some((pos, id)) = states.movement_item(key) else {
            return false;
        };
        let states = Arc::make_mut(&mut states);
        let Some(entry) = states.movement_items.get_mut(&pos).and_then(|entries| {
            entries
                .iter_mut()
                .find(|entry| entry.source == view::EntrySource::Added(id))
        }) else {
            return false;
        };
        if !consume(entry.facts) {
            return false;
        }
        after.bound = entry.facts.bound;
        after.count = entry.facts.count;
        entry.facts = after;
        states.changed.insert(key, (expected + 1, after));
        true
    }

    /// Crystal yellow_pillow.lua:9: native monster-say, independent of the player's chat limiter.
    pub fn emit_movement_speech(&self, speech: MovementSpeech) -> bool {
        if speech.text.is_empty()
            || speech.text.len() > oteryn_protocol_oteryn::chat::MAX_CHAT_TEXT_BYTES
            || !matches!(speech.talk_type, 36 | 37)
        {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        let Some(sequence) = states.movement_sequence.checked_add(1) else {
            return false;
        };
        if !states.has_capacity(usize::from(states.movement_speech.len() < 512)) {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        states.movement_sequence = sequence;
        if states.movement_speech.len() == 512 {
            states.movement_speech.pop_front();
        }
        states.movement_speech.push_back((sequence, speech));
        true
    }

    pub fn movement_speech_since(&self, after: u64) -> Vec<(u64, MovementSpeech)> {
        self.callbacks
            .lock()
            .map(|s| {
                s.movement_speech
                    .iter()
                    .filter(|(sequence, _)| *sequence > after)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
    /// Native movement magic effects share the map callback's bounded occurrence stream.
    pub fn emit_movement_effect(&self, pos: TilePos, effect: u16) -> bool {
        self.emit_effect_in_scope(None, pos, effect)
    }

    /// A private owner uses the same bounded map outbox and sequence. This is
    /// presentation data only; the caller must prove current scope custody.
    pub fn emit_scoped_movement_effect(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: crate::foundation::ScopeOwnershipGeneration,
        pos: TilePos,
        effect: u16,
    ) -> bool {
        if !matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. }) {
            return false;
        }
        self.emit_effect_in_scope(Some((scope, generation)), pos, effect)
    }

    fn emit_effect_in_scope(&self, scope: Option<EffectScope>, pos: TilePos, effect: u16) -> bool {
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        Arc::make_mut(&mut states).emit_effect(scope, pos, effect)
    }

    /// Queue a Channel-local magic cue on the map owner's existing timer.
    pub fn schedule_movement_effect(&self, due: u64, position: TilePos, effect: u16) -> bool {
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.delayed_movement_effects.len() >= 512 || !states.has_capacity(1) {
            return false;
        }
        Arc::make_mut(&mut states)
            .delayed_movement_effects
            .push((due, position, effect));
        true
    }

    /// Crystal trap.lua:39-42. Reserve the map projection before consuming the wolf.
    /// The caller holds the exclusive runtime owner through the physical removal.
    /// Effect zero creates a silent source object, such as the Devil Helmet sewer.
    pub fn create_movement_item(
        &self,
        pos: TilePos,
        appearance: u16,
        effect: u16,
        consume: impl FnOnce() -> bool,
    ) -> bool {
        self.create_movement_item_inner(pos, appearance, effect, None, |_| {
            consume().then_some(None)
        })
    }

    /// Create a silent item and return its key, for an owner that follows it.
    pub fn place_movement_item(&self, pos: TilePos, appearance: u16) -> Option<u64> {
        let mut placed = None;
        let created = self.create_movement_item_inner(pos, appearance, 0, None, |key| {
            placed = Some(key);
            Some(None)
        });
        placed.filter(|_| created)
    }

    /// Tag the added item with the exact creature removed by the same callback.
    pub(crate) fn create_captured_movement_item(
        &self,
        pos: TilePos,
        appearance: u16,
        effect: u16,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        creature: crate::foundation::ExactActorRef,
    ) -> bool {
        self.create_movement_item_inner(pos, appearance, effect, None, |key| {
            CapturedCreature::remove(runtime, creature, key, appearance).map(Some)
        })
    }

    /// Create a fixed source effect and its exact expiry in one map-owner turn.
    pub fn create_timed_movement_item(&self, pos: TilePos, appearance: u16, expires: u64) -> bool {
        self.create_movement_item_inner(pos, appearance, 0, Some(expires), |_| Some(None))
    }

    fn create_movement_item_inner(
        &self,
        pos: TilePos,
        appearance: u16,
        effect: u16,
        expires: Option<u64>,
        consume: impl FnOnce(u64) -> Option<Option<CapturedCreature>>,
    ) -> bool {
        let Some(mut facts) = self.movement_item_facts(appearance) else {
            return false;
        };
        if expires.is_some() {
            if facts.pickupable || self.house_tile(pos) {
                return false;
            }
            facts.bound = true;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.position_reserved(pos) {
            return false;
        }
        let Some(sequence) = states.movement_sequence.checked_add(1) else {
            return false;
        };
        let Some(id) = super::super::overlay::EntryId::callback(sequence) else {
            return false;
        };
        if !states.has_capacity(1 + usize::from(effect != 0) + usize::from(expires.is_some())) {
            return false;
        }
        let entry = view::ComposedEntry {
            source: view::EntrySource::Added(id),
            facts,
        };
        let states = Arc::make_mut(&mut states);
        let Some(creature) = consume(id.get()) else {
            return false;
        };
        states.movement_sequence = sequence;
        states.movement_items.entry(pos).or_default().push(entry);
        if let Some(expires) = expires {
            states.timed_movement_items.insert((expires, id.get()), pos);
        }
        if let Some(creature) = creature {
            states.captures.insert(
                id.get(),
                CapturedMovementItem {
                    position: pos,
                    appearance,
                    creature,
                },
            );
        }
        if effect != 0 {
            if states.movement_effects.len() == 512 {
                states.movement_effects.pop_front();
            }
            states
                .movement_effects
                .push_back((sequence, None, pos, effect));
        }
        true
    }

    pub fn captured_movement_item(&self, key: u64) -> Option<CapturedMovementItem> {
        let states = self.callbacks.lock().ok()?;
        let capture = *states.captures.get(&key)?;
        states
            .movement_items
            .get(&capture.position)?
            .iter()
            .any(|entry| {
                matches!(entry.source, view::EntrySource::Added(id) if id.get() == key)
                    && entry.facts.appearance_id == capture.appearance
                    && entry.facts.pickupable
            })
            .then_some(capture)
    }

    /// Final projection CAS for an exact native StepIn transfer.
    pub fn create_movement_obstruction(&self, pos: TilePos, appearance: u16, due: u64) -> bool {
        let Some(mut facts) = self.movement_item_facts(appearance) else {
            return false;
        };
        if self.house_tile(pos) || facts.pickupable || facts.terrain_kind.is_some() {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.position_reserved(pos)
            || states.phase_has_dynamic_blocker(pos)
            || !states.has_capacity(2)
        {
            return false;
        }
        let Some(sequence) = states.movement_sequence.checked_add(1) else {
            return false;
        };
        let Some(id) = super::super::overlay::EntryId::callback(sequence) else {
            return false;
        };
        facts.bound = true;
        let states = Arc::make_mut(&mut states);
        states.movement_sequence = sequence;
        states
            .movement_items
            .entry(pos)
            .or_default()
            .push(view::ComposedEntry {
                source: view::EntrySource::Added(id),
                facts,
            });
        states.timed_obstructions.insert(pos, (due, id.get()));
        true
    }

    /// Resolve the entrance created by this exact shared scene before removing it.
    pub fn merchant_barricade(&self, owner: u64) -> Option<(TilePos, u64)> {
        let states = self.callbacks.lock().ok()?;
        let (pos, id) = states.merchant_barricades.get(&owner)?;
        Some((*pos, id.get()))
    }

    /// Crystal data-global/scripts/systems/hazard_primal.lua:53,68 removes
    /// only the pod that still exists.
    /// The physical owner supplies this exact volatile occurrence, position and
    /// appearance; base/DUR-03/world-change identities cannot be removed here.
    pub fn remove_movement_item(&self, pos: TilePos, key: u64, appearance: u16) -> bool {
        self.remove_current_movement_item(pos, key, appearance, None, || true)
    }

    /// A timed terrain source is consumed only while its original lifetime is current.
    pub fn consume_timed_movement_item(
        &self,
        pos: TilePos,
        key: u64,
        appearance: u16,
        now: u64,
        apply: impl FnOnce() -> bool,
    ) -> bool {
        self.remove_current_movement_item(pos, key, appearance, Some(now), apply)
    }

    /// Put one callback-created item on another tile, as its last thing. Its identity, its
    /// transforms and its timers stay.
    pub fn move_movement_item(&self, key: u64, from: TilePos, to: TilePos) -> bool {
        if key >> 62 != 2 || from == to || self.house_tile(to) {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.position_reserved(from)
            || states.position_reserved(to)
            || states.captures.contains_key(&key)
            || states
                .timed_obstructions
                .get(&from)
                .is_some_and(|(_, id)| *id == key)
        {
            return false;
        }
        let Some((at, id)) = states.movement_item(key).filter(|(at, _)| *at == from) else {
            return false;
        };
        let Some(sequence) = states.movement_sequence.checked_add(1) else {
            return false;
        };
        let states = Arc::make_mut(&mut states);
        let Some(entries) = states.movement_items.get_mut(&at) else {
            return false;
        };
        let Some(index) = entries
            .iter()
            .position(|entry| entry.source == view::EntrySource::Added(id))
        else {
            return false;
        };
        let entry = entries.remove(index);
        if entries.is_empty() {
            states.movement_items.remove(&at);
        }
        states.movement_items.entry(to).or_default().push(entry);
        for ((_, timed), position) in &mut states.timed_movement_items {
            if *timed == key {
                *position = to;
            }
        }
        states.movement_sequence = sequence;
        true
    }

    fn remove_current_movement_item(
        &self,
        pos: TilePos,
        key: u64,
        appearance: u16,
        now: Option<u64>,
        apply: impl FnOnce() -> bool,
    ) -> bool {
        if key >> 62 != 2 {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.position_reserved(pos)
            || states
                .timed_obstructions
                .get(&pos)
                .is_some_and(|(_, id)| *id == key)
        {
            return false;
        }
        let Some(index) = states.movement_items.get(&pos).and_then(|entries| {
            entries.iter().position(|entry| {
                matches!(entry.source,
                view::EntrySource::Added(id) if id.get()==key)
                    && entry.facts.appearance_id == appearance
            })
        }) else {
            return false;
        };
        if now.is_some_and(|now| {
            !states
                .timed_movement_items
                .range((
                    std::ops::Bound::Excluded((now, u64::MAX)),
                    std::ops::Bound::Unbounded,
                ))
                .any(|((_, entry), at)| *entry == key && *at == pos)
        }) {
            return false;
        }
        let Some(sequence) = states.movement_sequence.checked_add(1) else {
            return false;
        };
        if !apply() {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        let Some(entries) = states.movement_items.get_mut(&pos) else {
            return false;
        };
        entries.remove(index);
        if entries.is_empty() {
            states.movement_items.remove(&pos);
        }
        states
            .merchant_barricades
            .retain(|_, (_, id)| id.get() != key);
        states.changed.remove(&key);
        states.captures.remove(&key);
        states.actions.remove(&key);
        states.movement_decays.retain(|(_, entry), _| *entry != key);
        states
            .timed_movement_items
            .retain(|(_, entry), _| *entry != key);
        states.movement_sequence = sequence;
        true
    }

    /// Project an exact shared source from the World clock. Keep its revision
    /// across sunrise so a click from the previous night cannot harvest again.
    pub fn project_light_period_item(
        &self,
        pos: TilePos,
        appearance: u16,
        visible: bool,
        effect: u16,
    ) -> bool {
        let Some(id) = super::super::overlay::EntryId::world_change(pos, appearance) else {
            return false;
        };
        if self.house_tile(pos) {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        let source = view::EntrySource::Added(id);
        let present = states
            .movement_items
            .get(&pos)
            .is_some_and(|entries| entries.iter().any(|entry| entry.source == source));
        if present == visible {
            return true;
        }
        if states.position_reserved(pos) {
            return false;
        }
        let states = Arc::make_mut(&mut states);
        if visible {
            let Some(mut facts) = self.movement_item_facts(appearance) else {
                return false;
            };
            let key = id.get();
            let previous = states.changed.get(&key);
            let solid = (matches!(facts.definition, MapDefinition::Terrain(_))
                || appearance == FACTS.light_period_item)
                && self.movement_solidities.get(&appearance) == Some(&true);
            let additional = 1 + usize::from(previous.is_none()) + usize::from(solid);
            let Some(revision) = previous.map_or(0, |(revision, _)| *revision).checked_add(1)
            else {
                return false;
            };
            if !states.has_capacity(additional) {
                return false;
            }
            facts.pickupable = false;
            facts.bound = true;
            states.changed.insert(key, (revision, facts));
            states
                .movement_items
                .entry(pos)
                .or_default()
                .push(view::ComposedEntry { source, facts });
            if solid {
                states.light_period_solids.insert((pos, key));
            }
        } else if let Some(entries) = states.movement_items.get_mut(&pos) {
            entries.retain(|entry| entry.source != source);
            if entries.is_empty() {
                states.movement_items.remove(&pos);
            }
            states.light_period_solids.remove(&(pos, id.get()));
        }
        if effect != 0 {
            states.emit_effect(None, pos, effect);
        }
        true
    }

    /// W05b (Crystal thawing.lua:21-27): a daily world change's volatile Item, placed at
    /// Channel boot; no magic effect. Lives until the Channel ends, like other callback items.
    /// Author a server-owned shared callback object through the existing Added
    /// source identity. A portable catalogue appearance is never pickup custody.
    pub fn create_world_change_callback_item(&self, pos: TilePos, appearance: u16) -> bool {
        if !self.create_world_change_item(pos, appearance) {
            return false;
        }
        let Some(id) = super::super::overlay::EntryId::world_change(pos, appearance) else {
            return false;
        };
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        let states = Arc::make_mut(&mut states);
        let Some(entry) = states.movement_items.get_mut(&pos).and_then(|entries| {
            entries
                .iter_mut()
                .find(|entry| entry.source == view::EntrySource::Added(id))
        }) else {
            return false;
        };
        entry.facts.pickupable = false;
        entry.facts.bound = true;
        true
    }

    /// Remove a committed shared world source while retaining its revision fence.
    pub fn remove_world_change_callback_item(&self, key: u64, revision: u64) -> bool {
        let Some((_, x, y, z)) =
            oteryn_gameplay_items::event_planting::world_change_item_source(key)
        else {
            return false;
        };
        let pos = TilePos {
            x,
            y,
            floor: -(z as i8),
        };
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.position_reserved(pos) {
            return false;
        }
        if states.changed.get(&key).map_or(0, |(r, _)| *r) != revision {
            return false;
        }
        let Some(entries) = Arc::make_mut(&mut states).movement_items.get_mut(&pos) else {
            return false;
        };
        let before = entries.len();
        entries
            .retain(|entry| !matches!(entry.source,view::EntrySource::Added(id) if id.get()==key));
        before == entries.len() + 1
    }

    pub fn create_world_change_item(&self, pos: TilePos, appearance: u16) -> bool {
        let Some(facts) = self.movement_item_facts(appearance) else {
            return false;
        };
        let Some(id) = super::super::overlay::EntryId::world_change(pos, appearance) else {
            return false;
        };
        if self.house_tile(pos) {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.position_reserved(pos) {
            return false;
        }
        // A repeated projection cannot undo a harvest or create a second source.
        if states.movement_items.get(&pos).is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.source == view::EntrySource::Added(id))
        }) {
            return true;
        }
        if !states.has_capacity(1) {
            return false;
        }
        Arc::make_mut(&mut states)
            .movement_items
            .entry(pos)
            .or_default()
            .push(view::ComposedEntry {
                source: view::EntrySource::Added(id),
                facts,
            });
        true
    }

    /// Install the existing durable harvest CAS on its stable Added object, including restart
    /// and regrowth. None delegates ordinary base/volatile/player-grown objects to their owner.
    pub fn install_world_change_harvest_state(
        &self,
        key: u64,
        revision: u64,
        appearance: u16,
    ) -> Option<bool> {
        let (source, x, y, z) =
            oteryn_gameplay_items::event_planting::world_change_item_source(key)?;
        let pos = TilePos {
            x,
            y,
            floor: -(z as i8),
        };
        if source != FLOWER
            || !matches!(appearance, FLOWER | HARVESTED)
            || revision == 0
            || self.house_tile(pos)
        {
            return Some(false);
        }
        let Some(after) = self.movement_item_facts(appearance) else {
            return Some(false);
        };
        let Ok(mut states) = self.callbacks.lock() else {
            return Some(false);
        };
        if states.position_reserved(pos) {
            return Some(false);
        }
        let Some((actual, _)) = states.movement_item(key) else {
            return Some(false);
        };
        if actual != pos {
            return Some(false);
        }
        if let Some((current, facts)) = states.changed.get(&key) {
            if *current > revision {
                return Some(true);
            }
            if *current == revision {
                return Some(*facts == after);
            }
        }
        if !states.has_capacity(1) {
            return Some(false);
        }
        let states = Arc::make_mut(&mut states);
        let Some(entry) = states.movement_items.get_mut(&pos).and_then(|entries| {
            entries.iter_mut().find(
                |entry| matches!(entry.source, view::EntrySource::Added(id) if id.get() == key),
            )
        }) else {
            return Some(false);
        };
        entry.facts = after;
        states.changed.insert(key, (revision, after));
        Some(true)
    }

    /// Bounded observation; cursors are per observer so nearby sessions see the same effect.
    pub fn movement_effects_since(&self, after: u64) -> Vec<(u64, TilePos, u16)> {
        self.callbacks
            .lock()
            .map(|s| {
                s.movement_effects
                    .iter()
                    .copied()
                    .filter(|(sequence, scope, _, _)| *sequence > after && scope.is_none())
                    .map(|(sequence, _, pos, effect)| (sequence, pos, effect))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether any scope has a movement effect after this sequence.
    pub fn has_movement_effects_since(&self, after: u64) -> bool {
        self.callbacks.lock().is_ok_and(|states| {
            states
                .movement_effects
                .iter()
                .any(|(sequence, ..)| *sequence > after)
        })
    }

    /// Read only this exact private scope and owner generation. Legacy Channel
    /// effects and another House's entries are never a fallback.
    pub fn scoped_movement_effects_since(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: crate::foundation::ScopeOwnershipGeneration,
        after: u64,
    ) -> Vec<(u64, TilePos, u16)> {
        self.callbacks
            .lock()
            .map(|states| {
                states
                    .movement_effects
                    .iter()
                    .copied()
                    .filter(|(sequence, owner, _, _)| {
                        *sequence > after && *owner == Some((scope, generation))
                    })
                    .map(|(sequence, _, pos, effect)| (sequence, pos, effect))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Publish the object and its StepIn binding together in Channel callback state.
    /// The caller holds the Channel runtime across the live tile proof and this write.
    pub fn create_temporary_quest_portal(
        &self,
        rule: &TemporaryQuestPortal,
        pos: TilePos,
        mut facts: EntryFacts,
        now: u64,
    ) -> bool {
        if !rule.contains(pos)
            || rule.action == 0
            || rule.duration_us == 0
            || facts.appearance_id != rule.appearance
            || self.house_tile(pos)
        {
            return false;
        }
        let Some(expires) = now.checked_add(rule.duration_us) else {
            return false;
        };
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if states.position_reserved(pos)
            || states.portals.contains_key(&pos)
            || states.movement_items.iter().any(|(&at, entries)| {
                rule.contains(at)
                    && entries
                        .iter()
                        .any(|entry| entry.facts.appearance_id == rule.appearance)
            })
            || !states.has_capacity(2)
        {
            return false;
        }
        let Some(sequence) = states.movement_sequence.checked_add(1) else {
            return false;
        };
        let Some(entry) = EntryId::callback(sequence) else {
            return false;
        };
        let states = Arc::make_mut(&mut states);
        states.movement_sequence = sequence;
        facts.bound = true;
        facts.pickupable = false;
        states
            .movement_items
            .entry(pos)
            .or_default()
            .push(view::ComposedEntry {
                source: view::EntrySource::Added(entry),
                facts,
            });
        states.portals.insert(
            pos,
            DynamicPortal {
                owner: entry.get(),
                destination: rule.destination,
                entry: Some(entry),
                owner_revision: None,
                expires: Some(expires),
                action: Some(rule.action),
                arrival_effect: Some(rule.arrival_effect),
            },
        );
        true
    }

    /// Resolve a current timed or scene-owned portal; the timer and explicit removal
    /// retire both ends.
    pub fn quest_portal_destination(&self, pos: TilePos, now: u64) -> Option<TilePos> {
        Some(self.quest_portal_step(pos, now)?.destination)
    }

    pub fn quest_portal_step(&self, pos: TilePos, now: u64) -> Option<QuestPortalStep> {
        let states = self.callbacks.lock().ok()?;
        let portal = states.portals.get(&pos)?;
        if portal.owner_revision.is_some_and(|revision| {
            states.hidden.contains(&portal.owner)
                || states.changed.get(&portal.owner).map_or(0, |(r, _)| *r) != revision
        }) {
            return None;
        }
        if let (Some(_), Some(id)) = (portal.action, portal.entry)
            && !states.movement_items.get(&pos).is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| entry.source == view::EntrySource::Added(id))
            })
        {
            return None;
        }
        portal
            .expires
            .is_none_or(|due| due > now)
            .then_some(QuestPortalStep {
                destination: portal.destination,
                arrival_effect: portal.arrival_effect,
                action: portal.action,
                entry: portal.entry,
            })
    }
    /// Source selector validation against the original bound placement, never a client id.
    pub fn quest_callback_matches(
        &self,
        key: u64,
        unique: Option<u16>,
        action: Option<u16>,
        appearance: Option<u16>,
    ) -> bool {
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        if self.house_tile(pos) {
            return false;
        }
        let found = self
            .placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok();
        let placement = found.map(|i| &self.placements[i].1);
        unique.is_none_or(|id| placement.is_some_and(|p| p.attrs.unique == Some(id)))
            && action.is_none_or(|id| placement.is_some_and(|p| p.attrs.action == Some(id)))
            && appearance.is_none_or(|id| {
                placement
                    .is_some_and(|p| self.palette[p.palette as usize].facts.appearance_id == id)
            })
    }

    /// Source UID/AID bindings keep their explicit owner when a position callback overlaps.
    pub fn quest_callback_source_bound(&self, key: u64) -> bool {
        self.placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .is_ok_and(|at| {
                let attrs = &self.placements[at].1.attrs;
                attrs.unique.is_some() || attrs.action.is_some()
            })
    }

    /// Match an exact authored counterpart only while the retained base object is bare.
    /// Sparse placements and plain palette entries share the same original appearance proof.
    pub fn quest_callback_native_object(&self, key: u64, id: u32, appearance: u16) -> bool {
        view::placement_of(key).is_some_and(|(pos, _)| !self.house_tile(pos))
            && self.quest_callback_bare_object(key, id, appearance)
    }

    /// [`Self::quest_callback_native_object`] of a house tile too. Only for a callback that
    /// leaves the map as it is, such as the ore wagon inside the Lost Cavern.
    pub fn quest_callback_bare_object(&self, key: u64, id: u32, appearance: u16) -> bool {
        if self.base_hidden(key) {
            return false;
        }
        let index = match self.placements.binary_search_by_key(&key, |(k, _)| *k) {
            Ok(at) => {
                let placement = &self.placements[at].1;
                // The donor map writes a count on every stackable item, a single one too; it binds
                // the object to nothing. Neither does the text of a book.
                let bare = Attrs {
                    count: placement.attrs.count,
                    text: placement.attrs.text.clone(),
                    ..Attrs::default()
                };
                if placement.attrs != bare || placement.dropped {
                    return false;
                }
                placement.palette
            }
            Err(_) => {
                let Some(index) = self.unique_index(id) else {
                    return false;
                };
                index
            }
        };
        self.palette
            .get(index as usize)
            .is_some_and(|p| p.facts.appearance_id == appearance)
    }

    /// Match a source-selected native portal against its original bound attributes.
    /// A legacy unique/action binding or a hidden placement cannot become this alias.
    pub fn quest_callback_native_teleport(
        &self,
        key: u64,
        appearance: u16,
        destination: TilePos,
    ) -> bool {
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        if self.house_tile(pos) || self.base_hidden(key) {
            return false;
        }
        self.placements
            .binary_search_by_key(&key, |(key, _)| *key)
            .ok()
            .is_some_and(|i| {
                let p = &self.placements[i].1;
                p.attrs.unique.is_none()
                    && p.attrs.action.is_none()
                    && self.palette[p.palette as usize].facts.appearance_id == appearance
                    && p.attrs.teleport
                        == Some((destination.x, destination.y, destination.floor as u8))
            })
    }

    /// Reserve no durable inputs unless the bounded local projection can be installed.
    pub fn quest_callback_capacity(&self, key: u64, expected: u64, passages: usize) -> bool {
        self.callbacks.lock().is_ok_and(|s| {
            s.changed
                .get(&key)
                .map_or_else(|| s.phase_revision(key).unwrap_or(0), |(r, _)| *r)
                == expected
                && expected < u64::MAX
                && !s.key_reserved(key)
                && passages <= 8
                && s.has_capacity(passages)
        })
    }

    /// The authored base appearance is stable across Channel callback transformations.
    /// Sparse attributes select the palette exactly; plain entries require an unambiguous id.
    pub fn quest_callback_base_appearance(
        &self,
        pos: TilePos,
        ordinal: u8,
        id: u32,
    ) -> Option<u16> {
        let key = view::placement_key(pos, ordinal)?;
        let index = match self.placements.binary_search_by_key(&key, |(key, _)| *key) {
            Ok(found) => self.placements[found].1.palette,
            Err(_) => self.unique_index(id)?,
        };
        let palette = self.palette.get(index as usize)?;
        (palette.id == id).then_some(palette.facts.appearance_id)
    }

    /// Qualify a floor-change transform using the same definition and collision
    /// facts as native movement. Other remote transforms keep their collision.
    pub fn walkable_floor_change(&self, entry: EntryFacts) -> bool {
        let family = match entry.definition {
            MapDefinition::Item(_) => Family::Item,
            MapDefinition::Terrain(_) => Family::Terrain,
        };
        palette_mask(
            family,
            &format!("oteryn:terrain.tibia.i{}", entry.appearance_id),
        ) != 0
            && self.override_blocks(entry) == Some(false)
    }

    /// A bridge replacement must already have unambiguous facts in the bundle palette.
    pub fn quest_callback_replacement(&self, key: u64, appearance: u16) -> Option<EntryFacts> {
        if let Some((_, x, y, z)) =
            oteryn_gameplay_items::event_planting::world_change_item_source(key)
        {
            let pos = TilePos {
                x,
                y,
                floor: -(z as i8),
            };
            if self.house_tile(pos) || self.callbacks.lock().ok()?.movement_item(key)?.0 != pos {
                return None;
            }
            return self.movement_item_facts(appearance);
        }
        let (pos, _) = view::placement_of(key)?;
        if self.house_tile(pos) {
            return None;
        }
        let mut entries = self
            .palette
            .iter()
            .filter(|p| p.facts.appearance_id == appearance);
        let Some(replacement) = entries.next() else {
            // Source transforms may name a served state which is never placed in the base map.
            return self.movement_definitions.get(&appearance).copied();
        };
        if entries.any(|entry| entry.facts != replacement.facts) {
            return None;
        }
        Some(replacement.facts)
    }

    /// Reserve the exact source lever revision while its encounter and cooldown are staged.
    pub fn reserve_source_boss_lever(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
    ) -> Option<SourceBossLeverProjection> {
        self.reserve_encounter_objects((key, expected, after), None)
    }

    /// Reserve the exact callback source and optional remote prop as one publication.
    pub fn reserve_encounter_objects(
        &self,
        source: (u64, u64, EntryFacts),
        target: Option<(u64, u64, EntryFacts)>,
    ) -> Option<SourceBossLeverProjection> {
        if target.is_some_and(|(key, _, _)| key == source.0) {
            return None;
        }
        let mut states = self.callbacks.lock().ok()?;
        let count = 1 + usize::from(target.is_some());
        if !states.has_capacity(count) {
            return None;
        }
        let mut changes = Vec::with_capacity(count);
        for (key, expected, after) in std::iter::once(source).chain(target) {
            let current = states.changed.get(&key).map_or_else(
                || states.phase_revision(key).unwrap_or(0),
                |(revision, _)| *revision,
            );
            if current != expected || states.key_reserved(key) {
                return None;
            }
            changes.push((key, expected.checked_add(1)?, after));
        }
        let reserved = &mut Arc::make_mut(&mut states).reserved;
        reserved.extend(changes.iter().map(|(key, _, _)| *key));
        Some(SourceBossLeverProjection {
            callbacks: Arc::clone(&self.callbacks),
            changes,
            reserved: true,
        })
    }

    /// Apply a prevalidated lever and passage batch under the Channel owner lock.
    #[allow(
        clippy::too_many_arguments,
        reason = "one atomic projection binds the lever revision and its bounded map effects"
    )]
    pub fn apply_quest_callback(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        passages: &[u64],
        replacements: &[(u64, EntryFacts, bool)],
        close: bool,
        projection: Option<&QuestCallbackProjection>,
    ) -> bool {
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        Self::project_quest_callback(
            &mut states,
            key,
            expected,
            after,
            passages,
            replacements,
            close,
            projection,
        )
    }

    pub fn stage_timed_item_placement(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        appearance: u16,
    ) -> Option<PreparedTimedPlacement<'_>> {
        let (position, _) = view::placement_of(key)?;
        let facts = self.movement_item_facts(appearance)?;
        if !matches!(facts.definition, MapDefinition::Item(_))
            || facts.pickupable
            || self.house_tile(position)
        {
            return None;
        }
        let next = expected.checked_add(1)?;
        let mut states = self.callbacks.lock().ok()?;
        if states.changed.get(&key).map_or_else(
            || states.phase_revision(key).unwrap_or(0),
            |(revision, _)| *revision,
        ) != expected
            || states.key_reserved(key)
            || states.position_reserved(position)
            || !states.has_capacity(3)
        {
            return None;
        }
        let sequence = states.movement_sequence.checked_add(1)?;
        let id = EntryId::callback(sequence)?;
        let current = Arc::make_mut(&mut states);
        current.movement_sequence = sequence;
        current.reserved.insert(key);
        current.reserved_positions.insert(position);
        current.scene_reserved_capacity += 1;
        Some(PreparedTimedPlacement {
            callbacks: &self.callbacks,
            key,
            after: (next, after),
            position,
            id,
            facts,
            published: false,
        })
    }

    /// Stage a single scene creation and its source reset before charging the offering.
    pub fn stage_timed_scene_creation(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        projection: &QuestCallbackProjection,
    ) -> Option<PreparedTimedScene<'_>> {
        let QuestCallbackProjection::Scene {
            mutations,
            remove_self: false,
            source_reset: Some((due, _)),
        } = projection
        else {
            return None;
        };
        let [
            QuestSceneMutation::Create {
                position,
                facts,
                passable,
                payment,
                destination: None,
                ..
            },
        ] = mutations.as_slice()
        else {
            return None;
        };
        // The transformed source must still have a revision available for its reset.
        expected.checked_add(2)?;
        let mut current = self.callbacks.lock().ok()?;
        let mut staged = Arc::clone(&current);
        if !Self::project_quest_callback(
            &mut staged,
            key,
            expected,
            after,
            &[],
            &[],
            false,
            Some(projection),
        ) {
            return None;
        }
        let identity = (*position, key, facts.appearance_id);
        let creation = if current.scene_items.contains_key(&identity) {
            None
        } else {
            Some((staged.scene_items.get(&identity)?.0, *facts, *passable))
        };
        let after = *staged.changed.get(&key)?;
        let reset = staged.movement_decays.get(&(*due, key))?.clone();
        if reset.revision != after.0 {
            return None;
        }
        let current = Arc::make_mut(&mut current);
        current.movement_sequence = staged.movement_sequence;
        // The two reservation entries account for the source revision and its timer.
        current.reserved.insert(key);
        current.reserved_positions.insert(*position);
        // Reserve the new movement item, scene index entry and payment receipt.
        current.scene_reserved_capacity +=
            2 * usize::from(creation.is_some()) + usize::from(payment.is_some());
        Some(PreparedTimedScene {
            callbacks: &self.callbacks,
            key,
            after,
            position: *position,
            creation,
            reset,
            payment: *payment,
            appearance: facts.appearance_id,
            published: false,
        })
    }

    /// Stage a scene close or one direct placement before committing its durable item moves.
    /// The map reservation survives custody I/O. Publish only after revalidating
    /// the scene's actors under the exclusive Channel runtime.
    #[allow(
        clippy::too_many_arguments,
        reason = "stage the same inputs as the immediate projection"
    )]
    pub fn stage_scene(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        passages: &[u64],
        replacements: &[(u64, EntryFacts, bool)],
        projection: Option<&QuestCallbackProjection>,
        close: bool,
    ) -> Option<PreparedSceneClose> {
        self.stage_scene_inner(
            key,
            expected,
            after,
            passages,
            replacements,
            close,
            projection,
        )
    }

    /// Stage a scene close before committing its durable item moves.
    pub fn stage_scene_close(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        passages: &[u64],
        replacements: &[(u64, EntryFacts, bool)],
        projection: Option<&QuestCallbackProjection>,
    ) -> Option<PreparedSceneClose> {
        self.stage_scene_inner(
            key,
            expected,
            after,
            passages,
            replacements,
            true,
            projection,
        )
    }

    /// Reserve a fenced callback's exact base-map changes across receipt recovery.
    pub fn stage_fenced_scene(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        projection: Option<&QuestCallbackProjection>,
    ) -> Option<PreparedSceneClose> {
        let Some(QuestCallbackProjection::Scene {
            mutations,
            source_reset: None,
            ..
        }) = projection
        else {
            return None;
        };
        if mutations.iter().any(|mutation| {
            matches!(
                mutation,
                QuestSceneMutation::Create { .. } | QuestSceneMutation::RemoveCreated { .. }
            )
        }) {
            return None;
        }
        self.stage_scene_inner(key, expected, after, &[], &[], false, projection)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "shares scene reservation across projection phases"
    )]
    fn stage_scene_inner(
        &self,
        key: u64,
        expected: u64,
        after: EntryFacts,
        passages: &[u64],
        replacements: &[(u64, EntryFacts, bool)],
        close_scene: bool,
        projection: Option<&QuestCallbackProjection>,
    ) -> Option<PreparedSceneClose> {
        let mut keys = BTreeSet::from([key]);
        keys.extend(passages);
        keys.extend(replacements.iter().map(|(key, _, _)| *key));
        let mut positions = BTreeSet::new();
        let mut blockers = BTreeSet::new();
        let (close, mutation_count) = match projection? {
            QuestCallbackProjection::Scene { mutations, .. } => {
                for edit in mutations {
                    match *edit {
                        QuestSceneMutation::Remove { key, .. }
                        | QuestSceneMutation::Replace { key, .. }
                        | QuestSceneMutation::Restore { key, .. } => {
                            keys.insert(key);
                        }
                        QuestSceneMutation::RemoveCreated { position, .. } => {
                            positions.insert(position);
                        }
                        QuestSceneMutation::Create {
                            destination: Some(_),
                            ..
                        } => return None,
                        QuestSceneMutation::Create {
                            position, passable, ..
                        } => {
                            positions.insert(position);
                            if !passable {
                                blockers.insert(position);
                            }
                        }
                    }
                }
                (close_scene, mutations.len())
            }
            QuestCallbackProjection::MerchantTrap {
                position,
                barricade: None,
                ..
            } if passages.is_empty() && replacements.is_empty() => {
                positions.insert(*position);
                (false, 1)
            }
            _ => return None,
        };
        let mut current = self.callbacks.lock().ok()?;
        if positions
            .iter()
            .any(|position| current.portals.contains_key(position))
        {
            return None;
        }
        let mut staged = Arc::clone(&current);
        if !Self::project_quest_callback(
            &mut staged,
            key,
            expected,
            after,
            passages,
            replacements,
            close,
            projection,
        ) {
            return None;
        }
        let footprint = mutation_count * 3 + 1 + passages.len() + replacements.len();
        let reserved = keys.len() + positions.len();
        if !current.has_capacity(footprint.max(reserved)) {
            return None;
        }
        let capacity = footprint.saturating_sub(reserved);
        let creations = positions
            .iter()
            .map(|&position| {
                (
                    position,
                    current.movement_items.get(&position).map_or(0, Vec::len),
                    blockers.contains(&position),
                )
            })
            .collect();
        let current = Arc::make_mut(&mut current);
        // Allocate each added id once. An abandoned scene leaves harmless gaps.
        current.movement_sequence = staged.movement_sequence;
        current.reserved.extend(&keys);
        current.reserved_positions.extend(&positions);
        current.scene_reserved_capacity += capacity;
        Some(PreparedSceneClose {
            callbacks: Arc::clone(&self.callbacks),
            keys,
            positions,
            capacity,
            staged,
            owner: key,
            creations,
            published: false,
        })
    }

    /// Rehydrate a paid output without changing the source lever or its timer.
    pub fn restore_paid_scene_item(
        &self,
        owner: u64,
        position: TilePos,
        facts: EntryFacts,
        receipt: CommandRef,
    ) -> bool {
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if let Some(existing) = states.paid_scene_items.get(&receipt) {
            return *existing == (position, owner, facts.appearance_id);
        }
        let creates = !states
            .scene_items
            .contains_key(&(position, owner, facts.appearance_id));
        if states.position_reserved(position) || !states.has_capacity(1 + 2 * usize::from(creates))
        {
            return false;
        }
        project_scene(
            Arc::make_mut(&mut states),
            owner,
            &[QuestSceneMutation::Create {
                position,
                facts,
                passable: true,
                payment: Some(receipt),
                destination: None,
                reuse_existing: true,
            }],
            false,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the preview and publication share the same map commit checks"
    )]
    fn project_quest_callback(
        states: &mut Arc<CallbackStates>,
        key: u64,
        expected: u64,
        after: EntryFacts,
        passages: &[u64],
        replacements: &[(u64, EntryFacts, bool)],
        close: bool,
        projection: Option<&QuestCallbackProjection>,
    ) -> bool {
        let projection_capacity = match projection {
            Some(QuestCallbackProjection::TimedPassages {
                entries,
                source_timer,
                ..
            }) => {
                // Changed entry, hidden entry and timer, plus the source revision/timer.
                if !passages.is_empty() || !replacements.is_empty() {
                    return false;
                }
                entries
                    .len()
                    .saturating_mul(3)
                    .saturating_add(1 + usize::from(source_timer.is_some()))
            }
            Some(QuestCallbackProjection::ReadsetTransforms { entries, reset }) => entries
                .iter()
                .filter(|(_, _, after)| after.is_some())
                .count()
                .saturating_add(1 + usize::from(reset.is_some())),
            Some(QuestCallbackProjection::Scene {
                mutations,
                source_reset,
                ..
            }) => mutations
                .len()
                .saturating_mul(3)
                .saturating_add(1 + usize::from(source_reset.is_some())),
            _ => usize::from(projection.is_some()) * 8,
        };
        if states
            .changed
            .get(&key)
            .map_or_else(|| states.phase_revision(key).unwrap_or(0), |(r, _)| *r)
            != expected
            || states.key_reserved(key)
            || passages.iter().any(|key| states.key_reserved(*key))
            || replacements
                .iter()
                .any(|(key, _, _)| states.key_reserved(*key))
            || projection.is_some_and(|projection| match projection {
                QuestCallbackProjection::ReadsetTransforms { entries, .. } => {
                    entries.iter().any(|(key, _, _)| states.key_reserved(*key))
                }
                QuestCallbackProjection::ReleaseMerchant { position }
                | QuestCallbackProjection::ItemPresence { position, .. }
                | QuestCallbackProjection::ItemCycle { position, .. } => {
                    states.position_reserved(*position)
                }
                QuestCallbackProjection::MerchantTrap {
                    position,
                    barricade,
                    ..
                } => {
                    states.position_reserved(*position)
                        || barricade.is_some_and(|(position, _)| states.position_reserved(position))
                }
                QuestCallbackProjection::Portals { endpoints, .. } => endpoints
                    .iter()
                    .any(|(pos, _, _)| states.position_reserved(*pos)),
                QuestCallbackProjection::TimedPassages { entries, .. } => entries
                    .iter()
                    .any(|entry| states.reserved.contains(&entry.key)),
                QuestCallbackProjection::TimedRemoteTransform { key, .. }
                | QuestCallbackProjection::TimedTargetTransform { key, .. } => {
                    states.key_reserved(*key)
                }
                QuestCallbackProjection::TimedEntrance { position, .. } => {
                    states.position_reserved(*position)
                }
                QuestCallbackProjection::Scene { mutations, .. } => {
                    mutations.iter().any(|mutation| match mutation {
                        QuestSceneMutation::Restore { key, .. }
                        | QuestSceneMutation::Remove { key, .. }
                        | QuestSceneMutation::Replace { key, .. } => states.key_reserved(*key),
                        QuestSceneMutation::Create { position, .. }
                        | QuestSceneMutation::RemoveCreated { position, .. } => {
                            states.position_reserved(*position)
                        }
                    })
                }
                QuestCallbackProjection::TimedAmphoras { others, .. } => {
                    others.iter().any(|(key, _, _)| states.key_reserved(*key))
                }
                QuestCallbackProjection::TimedTransform { .. }
                | QuestCallbackProjection::TimedRemoval { .. } => false,
            })
            || expected == u64::MAX
            || passages.len() + replacements.len() > 8
            || !states.has_capacity(passages.len() + replacements.len() + projection_capacity)
        {
            return false;
        }
        if replacements
            .iter()
            .any(|(k, _, _)| states.changed.get(k).is_some_and(|(r, _)| *r == u64::MAX))
        {
            return false;
        }
        // Stage new volatile objects before publishing either endpoint, lever or wall.
        // A failed allocation/id/ownership check leaves the pinned projection unchanged.
        let mut staged = projection.map(|_| (**states).clone());
        if let (Some(projection), Some(staged)) = (projection, staged.as_mut())
            && !staged.project(key, projection, close)
        {
            return false;
        }
        if let Some(staged) = staged {
            *states = Arc::new(staged);
        }
        let states = Arc::make_mut(states);
        for passage in passages {
            if close {
                states.hidden.remove(passage);
            } else {
                states.hidden.insert(*passage);
            }
        }
        for &(entry, facts, passable) in replacements {
            let revision = states
                .changed
                .get(&entry)
                .map_or(0, |(r, _)| *r)
                .checked_add(1);
            let Some(revision) = revision else {
                return false;
            };
            states.changed.insert(entry, (revision, facts));
            states.passable.insert(entry, passable);
        }
        if !matches!(
            projection,
            Some(QuestCallbackProjection::ReleaseMerchant { .. })
        ) {
            states.changed.insert(key, (expected + 1, after));
        }
        true
    }

    /// Crystal Triangle Tower removes1270 but creates1025. The first created wall
    /// reuses the removed base slot; subsequent source creates retain distinct entries.
    pub fn apply_quest_wall_cycle(
        &self,
        key: u64,
        expected: u64,
        lever: EntryFacts,
        wall: u64,
        created: EntryFacts,
        remove: bool,
    ) -> bool {
        let Some((pos, _)) = view::placement_of(wall) else {
            return false;
        };
        if self.house_tile(pos) {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        let revision = states.changed.get(&wall).map_or(0, |(r, _)| *r);
        if states.key_reserved(key) || states.key_reserved(wall) {
            return false;
        }
        if states.changed.get(&key).map_or(0, |(r, _)| *r) != expected
            || expected == u64::MAX
            || revision == u64::MAX
            || !states.has_capacity(3)
        {
            return false;
        }
        let added = if !remove && !states.hidden.contains(&wall) {
            let Some(sequence) = states.movement_sequence.checked_add(1) else {
                return false;
            };
            let Some(id) = super::super::overlay::EntryId::callback(sequence) else {
                return false;
            };
            Some((
                sequence,
                view::ComposedEntry {
                    source: view::EntrySource::Added(id),
                    facts: created,
                },
            ))
        } else {
            None
        };
        let states = Arc::make_mut(&mut states);
        if remove {
            states.hidden.insert(wall);
        } else {
            if let Some((sequence, entry)) = added {
                states.movement_sequence = sequence;
                states.movement_items.entry(pos).or_default().push(entry);
            } else {
                states.hidden.remove(&wall);
                states.changed.insert(wall, (revision + 1, created));
            }
            states.passable.insert(wall, false);
        }
        states.changed.insert(key, (expected + 1, lever));
        true
    }

    /// Qualify the future open state of exactly one selected native door.
    /// Other solid entries, live callback effects and other closed doors remain blocking.
    pub fn opening_door_enterable(&self, base: &super::super::WorldBase, key: u64) -> bool {
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        if !self.doors.contains(key) || self.doors.blocks_except(pos, Some(key)) {
            return false;
        }
        let Some(tile) = base.tile(pos.x, pos.y, pos.floor) else {
            return false;
        };
        let Ok(states) = self.callbacks.lock() else {
            return false;
        };
        if !tile.walkable()
            || states.solid_items.contains(&pos)
            || states.scene_blocks(pos)
            || states
                .merchant_barricades
                .values()
                .any(|(at, _)| *at == pos)
            || states.changed.contains_key(&key)
            || states.hidden.contains(&key)
            || states.passable.contains_key(&key)
        {
            return false;
        }
        let mut ordinal = 0_u8;
        for (&id, &depth) in tile.ids().iter().zip(tile.depths()) {
            if depth != 0 {
                continue;
            }
            let Some(entry) = placement_key(pos, ordinal) else {
                return false;
            };
            ordinal = ordinal.saturating_add(1);
            if entry == key || states.hidden.contains(&entry) {
                continue;
            }
            if let Some(passable) = states.passable.get(&entry) {
                if !passable {
                    return false;
                }
                continue;
            }
            if self.doors.contains(entry) {
                continue;
            }
            let palette = self
                .placements
                .binary_search_by_key(&entry, |(k, _)| *k)
                .ok()
                .map(|i| self.placements[i].1.palette)
                .or_else(|| self.unique_index(id));
            if palette.is_none_or(|p| self.blocks(p)) {
                return false;
            }
        }
        true
    }

    /// Removing a wall must alter the collision index as well as its visible stack.
    /// Cake's donor bridge replaces the original ground and removes its stack.
    /// Restore clears the movement override so the original terrain owns collision again.
    pub fn install_cake_bridge_state(
        &self,
        key: u64,
        revision: u64,
        before: EntryFacts,
        after: Option<EntryFacts>,
    ) -> bool {
        let Some((pos, _)) = view::placement_of(key) else {
            return false;
        };
        if pos.floor != FACTS.bridge_floor
            || !(FACTS.bridge_x.0..=FACTS.bridge_x.1).contains(&pos.x)
            || !(FACTS.bridge_y.0..=FACTS.bridge_y.1).contains(&pos.y)
            || after.is_some_and(|facts| {
                facts != before && !matches!(facts.appearance_id, BRIDGE | BRIDGE_END)
            })
            || !self.install_gathering_state(key, revision, before, after)
        {
            return false;
        }
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        let states = Arc::make_mut(&mut states);
        if after.is_some_and(|facts| facts != before) {
            states.passable.insert(key, true);
        } else {
            states.passable.remove(&key);
        }
        true
    }

    pub fn quest_callback_blocked(
        &self,
        base: &super::super::WorldBase,
        pos: TilePos,
        baseline: bool,
    ) -> bool {
        let Ok(rotations) = self.rotations.lock().map(|states| Arc::clone(&states)) else {
            return true;
        };
        let Ok(states) = self.callbacks.lock() else {
            return true;
        };
        if states.phase_has_dynamic_blocker(pos) || states.arena_pillar_closed_at(pos) {
            return true;
        }
        if let Some(swapped) = states.swaps.get(&pos) {
            return swapped.blocked;
        }
        if states.phase_entry(pos, 0).is_some() {
            return states
                .phase_spell(pos)
                .ok()
                .flatten()
                .is_none_or(|tile| tile.flags().block_solid);
        }
        self.base_collision_blocked(base, pos, baseline, &states, &rotations, &[])
    }

    pub fn house_door_is_authored_open(&self, pos: TilePos, house: u32) -> bool {
        let Some((_, Some(key))) = self.house_door_record(pos, house) else {
            return false;
        };
        self.placements
            .binary_search_by_key(&key, |(k, _)| *k)
            .ok()
            .is_some_and(|index| {
                let palette = self.placements[index].1.palette;
                !self.blocks(palette)
                    && super::super::door_registry::closed_of(u32::from(
                        self.palette[palette as usize].facts.appearance_id,
                    ))
                    .is_some()
            })
    }

    /// Same-resident House placement may retain the exact ENTRY door.
    /// Recompute static collision with only that authored entry exempted.
    pub fn house_threshold_walkable(
        &self,
        base: &super::super::WorldBase,
        pos: TilePos,
        house: u32,
    ) -> bool {
        let Some((_, Some(door))) = self.house_door_record(pos, house) else {
            return false;
        };
        let (Ok(rotations), Ok(states)) = (self.rotations.lock(), self.callbacks.lock()) else {
            return false;
        };
        !states.phase_has_dynamic_blocker(pos)
            && !states.arena_pillar_closed_at(pos)
            && states.phase_entry(pos, 0).is_none()
            && !self.doors.blocks_unless(pos, u32::MAX, |key| {
                key == door
                    || states.hidden.contains(&key)
                    || states.passable.get(&key) == Some(&true)
            })
            && !self.base_collision_blocked(base, pos, false, &states, &rotations, &[door])
    }

    /// The current House owner supplies sorted placements that became a
    /// walkable kit. Clear only the original unbound verdant head on this tile.
    pub fn house_replacements_walkable(
        &self,
        base: &super::super::WorldBase,
        pos: TilePos,
        released: &[u64],
    ) -> bool {
        let Some(first) = placement_key(pos, 0) else {
            return false;
        };
        let start = released.partition_point(|key| *key < first);
        let end = released.partition_point(|key| *key <= first + u64::from(MAX_BASE_ORDINAL));
        let Some(placements) = released.get(start..end) else {
            return false;
        };
        if placements.is_empty() {
            return false;
        }
        let Some(tile) = base.tile(pos.x, pos.y, pos.floor) else {
            return false;
        };
        let facts = self.base_only();
        let exact: Vec<_> = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .enumerate()
            .filter_map(|(ordinal, (id, _))| {
                let ordinal = u8::try_from(ordinal).ok()?;
                let key = placement_key(pos, ordinal)?;
                if placements.binary_search(&key).is_err() {
                    return None;
                }
                let entry = facts.base_entry(pos, ordinal, *id)?;
                (entry.terrain_kind.is_none()
                    && !entry.bound
                    && entry.appearance_id == FACTS.threshold)
                    .then_some(key)
            })
            .collect();
        if exact.is_empty() {
            return false;
        }
        let (Ok(rotations), Ok(states)) = (self.rotations.lock(), self.callbacks.lock()) else {
            return false;
        };
        !states.phase_has_dynamic_blocker(pos)
            && !states.arena_pillar_closed_at(pos)
            && states.phase_entry(pos, 0).is_none()
            && !self.base_collision_blocked(base, pos, false, &states, &rotations, &exact)
    }

    fn base_collision_blocked(
        &self,
        base: &super::super::WorldBase,
        pos: TilePos,
        baseline: bool,
        states: &CallbackStates,
        rotations: &RotationStates,
        ignored: &[u64],
    ) -> bool {
        let Some(tile) = base.tile(pos.x, pos.y, pos.floor) else {
            return true;
        };
        let Some(first) = placement_key(pos, 0) else {
            return true;
        };
        let spent_mound = |key| {
            states
                .changed
                .get(&key)
                .is_some_and(|(_, entry)| entry.appearance_id == FACTS.spent_mound)
        };
        if ignored.is_empty()
            && states.hidden.range(first..=first + 63).next().is_none()
            && states.passable.range(first..=first + 63).next().is_none()
            && rotations.range(first..=first + 63).next().is_none()
            && !states
                .changed
                .range(first..=first + 63)
                .any(|(&key, _)| spent_mound(key))
        {
            return !tile.walkable() || baseline;
        }
        let mut ordinal = 0_u8;
        let mut changed = !ignored.is_empty();
        let mut blocked = false;
        for (&id, &depth) in tile.ids().iter().zip(tile.depths()) {
            if depth != 0 {
                continue;
            }
            let Some(key) = placement_key(pos, ordinal) else {
                return true;
            };
            ordinal = ordinal.saturating_add(1);
            if ignored.binary_search(&key).is_ok() {
                continue;
            }
            if let Some(passable) = states.passable.get(&key) {
                changed = true;
                blocked |= !passable;
                continue;
            }
            if states.hidden.contains(&key) {
                changed = true;
                continue;
            }
            if self.doors.contains(key) {
                continue;
            }
            if let Some((_, after)) = rotations.get(&key)
                && let Some(after_blocked) = self.override_blocks(*after)
            {
                changed = true;
                blocked |= after_blocked;
                continue;
            }
            let palette = self
                .placements
                .binary_search_by_key(&key, |(k, _)| *k)
                .ok()
                .map(|i| self.placements[i].1.palette)
                .or_else(|| self.unique_index(id));
            // Crystal's spirit shovel transforms the mound before creating the monster.
            // The projected spent mound (19212) is non-solid in the source collision record.
            if spent_mound(key)
                && palette
                    .and_then(|index| self.palette.get(index as usize))
                    .is_some_and(|entry| entry.facts.appearance_id == FACTS.mound)
            {
                changed = true;
                continue;
            }
            blocked |= palette.is_none_or(|p| self.blocks(p));
        }
        let ground_walkable = tile
            .ground()
            .and_then(|(o, _)| placement_key(pos, o))
            .and_then(|k| states.passable.get(&k).copied())
            .unwrap_or_else(|| tile.walkable());
        !ground_walkable || if changed { blocked } else { baseline }
    }

    pub(super) fn timed_base_spell_tile(
        &self,
        base: &super::super::WorldBase,
        pos: TilePos,
        states: &CallbackStates,
        baseline: &QualifiedSpellTile,
    ) -> Result<QualifiedSpellTile, SpellTileLookupError> {
        let unknown = SpellTileLookupError::Unknown;
        let rotations = self.rotations.lock().map_err(|_| unknown)?;
        let tile = base.tile(pos.x, pos.y, pos.floor).ok_or(unknown)?;
        let mut flags = baseline.flags();
        flags.block_solid = states.phase_has_dynamic_blocker(pos)
            || states.arena_pillar_closed_at(pos)
            || self.base_collision_blocked(base, pos, flags.block_solid, states, &rotations, &[]);
        flags.block_projectile = false;
        let mut immovable = [false; 3];
        let mut tops = Vec::new();
        let base_entries = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|&(_, &depth)| depth == 0);
        for (ordinal, (&id, _)) in base_entries.enumerate() {
            let ordinal = u8::try_from(ordinal).map_err(|_| unknown)?;
            let key = placement_key(pos, ordinal).ok_or(unknown)?;
            if states.hidden.contains(&key) {
                continue;
            }
            let entry = match states.changed.get(&key) {
                Some((_, entry)) => *entry,
                None => self
                    .entry(pos, ordinal, id, None, &rotations)
                    .ok_or(unknown)?,
            };
            if entry.appearance_id == 0 || entry.pickupable {
                return Err(unknown);
            }
            let source_id = u32::from(entry.appearance_id);
            let attrs = self
                .placements
                .binary_search_by_key(&key, |(k, _)| *k)
                .ok()
                .map(|i| &self.placements[i].1.attrs);
            let default_attrs = Attrs::default();
            let entry_flags = super::super::spell_tiles::immovable::flags(
                source_id,
                attrs.unwrap_or(&default_attrs),
            );
            for (flag, entry_flag) in immovable.iter_mut().zip(entry_flags) {
                *flag |= entry_flag;
            }
            flags.block_projectile |= entry.blocks_projectile;
            if tile.ground().is_none_or(|(ground, _)| ground != ordinal) {
                tops.push(source_id);
            }
        }
        [
            flags.immovable_block_solid,
            flags.immovable_block_item,
            flags.immovable_nonfield_block_item,
        ] = immovable;
        Ok(QualifiedSpellTile::from_bundle(
            baseline.ground_source_id().zip(baseline.ground_speed()),
            tops,
            flags,
            baseline.no_pvp_zone().zip(baseline.pvp_zone()),
        ))
    }
}

/// A fully resolved edit; only the projection owner can publish these together.
#[derive(Clone, Debug)]
pub enum QuestSceneMutation {
    RemoveCreated {
        alternate: Option<u64>,
        position: TilePos,
        appearance: u16,
        allow_missing: bool,
    },
    Restore {
        key: u64,
        revision: u64,
        facts: EntryFacts,
        passable: bool,
    },
    Remove {
        key: u64,
        revision: u64,
    },
    Replace {
        action: Option<Option<u16>>,
        key: u64,
        revision: u64,
        facts: EntryFacts,
        passable: bool,
    },
    Create {
        position: TilePos,
        facts: EntryFacts,
        passable: bool,
        payment: Option<CommandRef>,
        destination: Option<TilePos>,
        /// Accept an existing entry only if this scene owns it and its facts match.
        reuse_existing: bool,
    },
}

fn project_scene(
    states: &mut CallbackStates,
    owner: u64,
    edits: &[QuestSceneMutation],
    remove_self: bool,
) -> bool {
    if edits.len() > 32 {
        return false;
    }
    for edit in edits {
        if matches!(edit, QuestSceneMutation::Create { facts, .. } | QuestSceneMutation::Replace { facts, .. } | QuestSceneMutation::Restore { facts, .. } if facts.pickupable)
        {
            return false;
        }
        if let QuestSceneMutation::Remove { key, revision }
        | QuestSceneMutation::Replace { key, revision, .. } = edit
            && (*key == owner
                || *revision == u64::MAX
                || states.hidden.contains(key)
                || states.changed.get(key).map_or(0, |(current, _)| *current) != *revision)
        {
            return false;
        }
    }
    for edit in edits {
        if let QuestSceneMutation::Restore { key, revision, .. } = edit
            && (*key == owner
                || *revision == u64::MAX
                || !states.hidden.contains(key)
                || states.changed.get(key).map_or(0, |(current, _)| *current) != *revision)
        {
            return false;
        }
    }
    for edit in edits {
        match edit {
            QuestSceneMutation::Restore {
                key,
                revision,
                facts,
                passable,
            } => {
                states.hidden.remove(key);
                states.changed.insert(*key, (revision + 1, *facts));
                states.passable.insert(*key, *passable);
            }
            QuestSceneMutation::Remove { key, .. } => {
                states.hidden.insert(*key);
                states.passable.remove(key);
            }
            QuestSceneMutation::Replace {
                key,
                revision,
                facts,
                passable,
                action,
            } => {
                if let Some(next) = action {
                    states.actions.insert(*key, *next);
                }
                states.changed.insert(*key, (revision + 1, *facts));
                states.passable.insert(*key, *passable);
            }
            QuestSceneMutation::RemoveCreated {
                position,
                appearance,
                allow_missing,
                alternate,
            } => {
                let mut identity = (*position, owner, *appearance);
                if let Some(other) = alternate
                    && !states.scene_items.contains_key(&identity)
                {
                    identity.1 = *other;
                }
                let Some((id, _)) = states.scene_items.remove(&identity) else {
                    if *allow_missing {
                        continue;
                    }
                    return false;
                };
                let Some(entries) = states.movement_items.get_mut(position) else {
                    return false;
                };
                let Some(index) = entries.iter().position(|entry| {
                    entry.source == view::EntrySource::Added(id)
                        && entry.facts.appearance_id == *appearance
                }) else {
                    return false;
                };
                entries.remove(index);
                if entries.is_empty() {
                    states.movement_items.remove(position);
                }
                if states
                    .portals
                    .get(position)
                    .is_some_and(|portal| portal.entry == Some(id))
                {
                    states.portals.remove(position);
                }
                states.changed.remove(&id.get());
                states
                    .paid_scene_items
                    .retain(|_, scene| *scene != identity);
            }
            QuestSceneMutation::Create {
                position,
                facts,
                passable,
                payment,
                destination,
                reuse_existing,
            } => {
                if destination.is_some()
                    && (!passable || payment.is_some() || states.portals.contains_key(position))
                {
                    return false;
                }
                let identity = (*position, owner, facts.appearance_id);
                if payment.is_some_and(|receipt| {
                    !passable || states.paid_scene_items.contains_key(&receipt)
                }) {
                    return false;
                }
                if let Some(&(id, existing_passable)) = states.scene_items.get(&identity) {
                    if !reuse_existing
                        || existing_passable != *passable
                        || states.hidden.contains(&id.get())
                        || !states.movement_items.get(position).is_some_and(|entries| {
                            entries.iter().any(|entry| {
                                entry.source == view::EntrySource::Added(id)
                                    && states
                                        .changed
                                        .get(&id.get())
                                        .map_or(entry.facts, |(_, changed)| *changed)
                                        == *facts
                            })
                        })
                    {
                        return false;
                    }
                    if let Some(receipt) = payment {
                        states.paid_scene_items.insert(*receipt, identity);
                    }
                    continue;
                }
                let Some(sequence) = states.movement_sequence.checked_add(1) else {
                    return false;
                };
                let Some(entry) = EntryId::callback(sequence) else {
                    return false;
                };
                states.movement_sequence = sequence;
                states
                    .movement_items
                    .entry(*position)
                    .or_default()
                    .push(view::ComposedEntry {
                        source: view::EntrySource::Added(entry),
                        facts: *facts,
                    });
                states.scene_items.insert(identity, (entry, *passable));
                if let Some(destination) = destination {
                    states.portals.insert(
                        *position,
                        DynamicPortal {
                            owner: entry.get(),
                            destination: *destination,
                            entry: Some(entry),
                            owner_revision: None,
                            expires: None,
                            action: None,
                            arrival_effect: None,
                        },
                    );
                }
                if let Some(receipt) = payment {
                    states.paid_scene_items.insert(*receipt, identity);
                }
            }
        }
    }
    if remove_self {
        states.hidden.insert(owner);
    }
    true
}

const FLOWER: u16 = FACTS.flower;

const HARVESTED: u16 = FACTS.harvested;

pub mod cake_bridge {
    use super::FACTS;
    pub const FLOOR: i8 = FACTS.bridge_floor;
    pub const EDGES: [u16; 2] = [FACTS.bridge_x.0, FACTS.bridge_x.1];
    pub const Y: [u16; 2] = [FACTS.bridge_y.0, FACTS.bridge_y.1];
    pub const GROUND: u16 = FACTS.bridge;
    pub const EDGE_ITEM: u16 = FACTS.bridge_end;
}

const BRIDGE: u16 = FACTS.bridge;

const BRIDGE_END: u16 = FACTS.bridge_end;
#[cfg(test)]
mod primal_pod_removal_tests {
    use super::*;
    use std::num::NonZeroU32;

    #[test]
    fn encounter_scene_items_are_removed_only_by_their_owner() -> Result<(), String> {
        let tile = TilePos {
            x: 7,
            y: 8,
            floor: -12,
        };
        let mut map = BundleFacts::default();
        map.movement_definitions.insert(
            2184,
            EntryFacts {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                terrain_kind: None,
                appearance_id: 2184,
                blocks_projectile: false,
                pickupable: false,
                bound: false,
                count: 1,
                sub_type: 0,
            },
        );
        assert!(map.project_encounter_item(1, tile, 2184, true, false));
        assert!(map.project_encounter_item(2, tile, 2184, false, false));
        assert!(map.project_encounter_item(1, tile, 2184, true, false));
        {
            let facts = map.callbacks.lock().map_err(|_| "callbacks")?;
            assert_eq!(facts.movement_items.get(&tile).map(Vec::len), Some(2));
            assert!(facts.phase_has_dynamic_blocker(tile));
        }
        assert!(map.project_encounter_item(1, tile, 2184, true, true));
        let facts = map.callbacks.lock().map_err(|_| "callbacks")?;
        assert_eq!(facts.movement_items.get(&tile).map(Vec::len), Some(1));
        assert!(!facts.phase_has_dynamic_blocker(tile));
        Ok(())
    }

    #[test]
    fn quest_scene_portal_publishes_and_retires_with_its_scene() {
        let map = BundleFacts::default();
        let position = TilePos {
            x: 8,
            y: 8,
            floor: -7,
        };
        let destination = TilePos {
            floor: -6,
            ..position
        };
        let facts = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 1949,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let create = QuestSceneMutation::Create {
            position,
            facts,
            passable: true,
            payment: None,
            destination: Some(destination),
            reuse_existing: false,
        };
        let remove = QuestSceneMutation::RemoveCreated {
            alternate: None,
            position,
            appearance: facts.appearance_id,
            allow_missing: false,
        };
        let scene = |mutations| QuestCallbackProjection::Scene {
            mutations,
            remove_self: false,
            source_reset: None,
        };
        assert!(!map.apply_quest_callback(
            1,
            0,
            facts,
            &[],
            &[],
            false,
            Some(&scene(vec![create.clone(), create.clone()])),
        ));
        assert_eq!(map.quest_portal_destination(position, 0), None);
        assert!(map.movement_items(position).is_empty());
        assert_eq!(map.object_revision(1), 0);

        assert!(map.apply_quest_callback(1, 0, facts, &[], &[], false, Some(&scene(vec![create]))));
        assert_eq!(
            map.quest_portal_destination(position, u64::MAX),
            Some(destination)
        );
        assert_eq!(map.movement_items(position).len(), 1);

        let close = scene(vec![remove]);
        assert!(!map.apply_quest_callback(2, 0, facts, &[], &[], true, Some(&close)));
        assert_eq!(map.quest_portal_destination(position, 0), Some(destination));
        assert!(map.apply_quest_callback(1, 1, facts, &[], &[], true, Some(&close)));
        assert_eq!(map.quest_portal_destination(position, 0), None);
        assert!(map.movement_items(position).is_empty());
    }

    #[test]
    fn q115_timed_obstruction_clears_only_its_own_occurrence() -> Result<(), String> {
        let position = TilePos {
            x: 7,
            y: 8,
            floor: -11,
        };
        let appearance = 1772;
        let facts = BundleFacts::for_volatile_item(EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: appearance,
            blocks_projectile: true,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        })
        .ok_or("movement facts")?;
        assert!(facts.create_movement_item(position, appearance, 0, || true));
        assert!(facts.create_movement_obstruction(position, appearance, 100));
        assert!(!facts.create_movement_obstruction(position, appearance, 200));
        assert_eq!(facts.next_movement_decay_time(), Some(100));
        assert_eq!(facts.expire_movement_items(99), 0);
        assert!(
            facts
                .callbacks
                .lock()
                .map_err(|_| "callback lock")?
                .phase_has_dynamic_blocker(position)
        );
        assert_eq!(facts.expire_movement_items(100), 1);
        assert_eq!(facts.next_movement_decay_time(), None);
        assert_eq!(facts.movement_item_entries().len(), 1);
        assert!(
            !facts
                .callbacks
                .lock()
                .map_err(|_| "callback lock")?
                .phase_has_dynamic_blocker(position)
        );
        Ok(())
    }

    #[test]
    fn fenced_scene_reserves_every_edit_and_releases_on_refusal() -> Result<(), String> {
        let map = BundleFacts::default();
        let at = TilePos {
            x: 8,
            y: 8,
            floor: -7,
        };
        let source = placement_key(at, 0).ok_or("source")?;
        let obstacle = placement_key(at, 1).ok_or("obstacle")?;
        let entry = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 42,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let projection = QuestCallbackProjection::Scene {
            mutations: vec![QuestSceneMutation::Remove {
                key: obstacle,
                revision: 0,
            }],
            remove_self: false,
            source_reset: None,
        };
        let prepare = || map.stage_fenced_scene(source, 0, entry, Some(&projection));
        let scene = prepare().ok_or("fenced reservation")?;
        assert!(!map.base_hidden(obstacle));
        assert!(prepare().is_none());
        assert!(!map.apply_quest_callback(obstacle, 0, entry, &[], &[], false, None));
        drop(scene);
        assert!(!map.base_hidden(obstacle));

        prepare().ok_or("retry reservation")?.publish();
        assert!(map.base_hidden(obstacle));
        assert_eq!(map.object_revision(source), 1);
        assert!(prepare().is_none());
        Ok(())
    }

    #[test]
    fn prepared_scene_keeps_unrelated_map_publications() -> Result<(), String> {
        let map = BundleFacts::default();
        let tile = TilePos {
            x: 8,
            y: 8,
            floor: -7,
        };
        let entry = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 42,
            blocks_projectile: true,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let projection = QuestCallbackProjection::Scene {
            mutations: vec![QuestSceneMutation::Create {
                position: tile,
                facts: entry,
                passable: false,
                payment: None,
                destination: None,
                reuse_existing: false,
            }],
            remove_self: false,
            source_reset: None,
        };
        let abandoned = map
            .stage_scene(1, 0, entry, &[], &[], Some(&projection), true)
            .ok_or("prepare abandoned scene")?;
        drop(abandoned);
        let scene = map
            .stage_scene(1, 0, entry, &[], &[], Some(&projection), true)
            .ok_or("stage scene")?;
        assert!(!map.apply_quest_callback(1, 0, entry, &[], &[], false, None));
        assert!(map.apply_quest_callback(2, 0, entry, &[], &[], false, None));
        assert!(map.emit_movement_effect(tile, 13));
        scene.publish();

        let states = map.callbacks.lock().map_err(|_| "scene states")?;
        assert_eq!(states.changed.get(&1), Some(&(1, entry)));
        assert_eq!(states.changed.get(&2), Some(&(1, entry)));
        assert_eq!(states.movement_effects.len(), 1);
        assert_eq!(states.movement_items.get(&tile).map(Vec::len), Some(1));
        assert!(states.solid_items.contains(&tile));
        assert_eq!(states.scene_reserved_capacity, 0);
        Ok(())
    }

    #[test]
    fn temporary_quest_portal_is_shared_and_expires_with_its_object() -> Result<(), String> {
        let map = BundleFacts::default();
        let min = TilePos {
            x: 10,
            y: 20,
            floor: -7,
        };
        let max = TilePos { x: 11, ..min };
        let rule = TemporaryQuestPortal {
            min,
            max,
            appearance: 7804,
            action: 35001,
            destination: TilePos { floor: -8, ..min },
            duration_us: 10,
            arrival_effect: 11,
        };
        let facts = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: rule.appearance,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        assert!(!map.create_temporary_quest_portal(&rule, rule.destination, facts, 1));
        assert!(map.create_temporary_quest_portal(&rule, min, facts, 1));
        assert!(!map.create_temporary_quest_portal(&rule, max, facts, 2));
        let step = map.quest_portal_step(min, 10).ok_or("live portal")?;
        assert_eq!(step.action, Some(rule.action));
        assert_eq!(step.destination, rule.destination);
        assert_eq!(step.arrival_effect, Some(rule.arrival_effect));
        let items = map.movement_items(min);
        assert_eq!(items.len(), 1);
        assert!(items[0].facts.bound && !items[0].facts.pickupable);
        assert_eq!(map.next_movement_decay_time(), Some(11));
        assert_eq!(map.expire_movement_items(10), 0);
        assert_eq!(map.quest_portal_step(min, 11), None);
        assert_eq!(map.expire_movement_items(11), 1);
        assert!(map.movement_items(min).is_empty());
        assert!(map.create_temporary_quest_portal(&rule, max, facts, 12));
        assert_ne!(map.quest_portal_step(max, 12), Some(step));
        Ok(())
    }

    #[test]
    fn light_period_projection_owns_one_nonportable_occurrence_and_fences_stale_targets()
    -> Result<(), String> {
        use view::MapFacts;
        let item =
            &oteryn_gameplay_quests::quest::world_callbacks::light_period::shared_items()?[0];
        let pos = TilePos {
            x: item.position.x,
            y: item.position.y,
            floor: item.position.floor,
        };
        let mut facts = BundleFacts::default();
        facts.movement_definitions.insert(
            item.appearance,
            EntryFacts {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                terrain_kind: None,
                appearance_id: item.appearance,
                blocks_projectile: false,
                pickupable: true,
                bound: false,
                count: 1,
                sub_type: 0,
            },
        );
        let id = EntryId::world_change(pos, item.appearance).ok_or("light-period item identity")?;
        assert!(facts.project_light_period_item(pos, item.appearance, true, 0));
        let first_revision = facts.object_revision(id.get());
        assert!(facts.project_light_period_item(pos, item.appearance, true, 0));
        let entries = facts.movement_items(pos);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source, view::EntrySource::Added(id));
        assert!(!entries[0].facts.pickupable && entries[0].facts.bound);
        assert_eq!(facts.object_revision(id.get()), first_revision);
        assert!(facts.project_light_period_item(pos, item.appearance, false, 0));
        assert!(facts.movement_item(id.get()).is_none());
        assert!(facts.project_light_period_item(pos, item.appearance, true, 0));
        assert!(facts.object_revision(id.get()) > first_revision);
        Ok(())
    }

    #[test]
    fn volatile_pod_removal_is_exact_and_frees_the_physical_occurrence() -> Result<(), String> {
        let mut facts = BundleFacts::default();
        facts.movement_definitions.insert(
            39176,
            EntryFacts {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                terrain_kind: None,
                appearance_id: 39176,
                blocks_projectile: false,
                pickupable: false,
                bound: false,
                count: 1,
                sub_type: 0,
            },
        );
        let position = TilePos {
            x: 1,
            y: 2,
            floor: -7,
        };
        assert!(facts.create_movement_item(position, 39176, 0, || true));
        assert!(facts.create_movement_item(position, 39176, 0, || true));
        let key = facts
            .callbacks
            .lock()
            .map_err(|_| "callback lock")?
            .movement_items
            .get(&position)
            .and_then(|entries| entries.first())
            .and_then(|entry| match entry.source {
                view::EntrySource::Added(id) => Some(id.get()),
                _ => None,
            })
            .ok_or("created pod occurrence")?;
        assert!(!facts.remove_movement_item(TilePos { x: 2, ..position }, key, 39176));
        assert!(!facts.remove_movement_item(position, key, 39175));
        assert!(!facts.remove_movement_item(position, key | (1 << 62), 39176));
        assert!(facts.remove_movement_item(position, key, 39176));
        assert!(!facts.remove_movement_item(position, key, 39176));
        let state = facts.callbacks.lock().map_err(|_| "callback lock")?;
        assert_eq!(state.movement_items.get(&position).map(Vec::len), Some(1));
        assert_eq!(state.movement_sequence, 3);
        Ok(())
    }
}

#[cfg(test)]
mod door_projection_tests {
    use super::*;
    use crate::content::LogicalCell;
    use crate::map::floor::CellBlocker;
    use std::num::NonZeroU32;

    #[test]
    fn callback_opening_excludes_only_the_exact_projected_door() -> Result<(), String> {
        let pos = TilePos {
            x: 6,
            y: 7,
            floor: -8,
        };
        let first = placement_key(pos, 0).ok_or("first door")?;
        let second = placement_key(pos, 1).ok_or("second door")?;
        let open = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 1643,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let mut facts = BundleFacts::default();
        for key in [first, second] {
            facts
                .doors
                .push(key, true, false, open, false, None, None, None);
        }
        facts.doors.finish();
        let cell = LogicalCell { x: 6, y: 7, z: 8 };
        assert!(CellBlocker::blocks(&facts, cell));
        {
            let mut callbacks = facts.callbacks.lock().map_err(|_| "callbacks")?;
            Arc::make_mut(&mut callbacks).hidden.insert(first);
        }
        assert!(
            CellBlocker::blocks(&facts, cell),
            "a different closed door still blocks"
        );
        {
            let mut callbacks = facts.callbacks.lock().map_err(|_| "callbacks")?;
            Arc::make_mut(&mut callbacks).passable.insert(second, true);
        }
        assert!(!CellBlocker::blocks(&facts, cell));
        {
            let mut callbacks = facts.callbacks.lock().map_err(|_| "callbacks")?;
            Arc::make_mut(&mut callbacks).passable.insert(second, false);
        }
        assert!(
            CellBlocker::blocks(&facts, cell),
            "a later closing projection blocks again"
        );
        Ok(())
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn timed_item_placement_expires_only_its_exact_entry() -> Result<(), &'static str> {
        let position = TilePos {
            x: 100,
            y: 100,
            floor: -7,
        };
        let key = placement_key(position, 1).ok_or("source key")?;
        let entry = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 7872,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let mut facts = BundleFacts::default();
        facts
            .movement_definitions
            .insert(entry.appearance_id, entry);
        let stage =
            |revision| facts.stage_timed_item_placement(key, revision, entry, entry.appearance_id);

        let refused = stage(0).ok_or("reserve placement")?;
        assert!(stage(0).is_none());
        assert!(facts.movement_items(position).is_empty());
        drop(refused);
        assert_eq!(facts.object_revision(key), 0);

        stage(0).ok_or("first placement")?.publish(20);
        let first = facts.movement_items(position)[0].source;
        assert!(stage(0).is_none());
        stage(1).ok_or("second placement")?.publish(30);
        let second = facts.movement_items(position)[1].source;
        assert_ne!(first, second);
        assert_eq!(facts.next_movement_decay_time(), Some(20));
        assert_eq!(facts.expire_movement_items(19), 0);
        assert_eq!(facts.expire_movement_items(20), 1);
        assert_eq!(facts.movement_items(position)[0].source, second);
        assert_eq!(facts.next_movement_decay_time(), Some(30));
        assert_eq!(facts.expire_movement_items(30), 1);
        assert!(facts.movement_items(position).is_empty());
        assert_eq!(facts.object_revision(key), 2);
        Ok(())
    }

    #[test]
    fn remote_source_reset_is_atomic_and_fences_the_target_revision() -> Result<(), String> {
        let facts = BundleFacts::default();
        let original = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 2074,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let active = EntryFacts {
            appearance_id: 2075,
            ..original
        };
        let timer = |expected, due| QuestCallbackProjection::TimedTargetTransform {
            key: 2,
            expected,
            after: active,
            restore: original,
            due,
            floor_change_walkable: false,
        };
        assert!(facts.apply_quest_callback(
            1,
            0,
            original,
            &[],
            &[],
            false,
            Some(&timer(0, 15_000_000))
        ));
        assert_eq!((facts.object_revision(1), facts.object_revision(2)), (1, 1));
        assert_eq!(facts.expire_movement_items(14_999_999), 0);
        assert!(facts.apply_quest_callback(2, 1, active, &[], &[], false, None));
        assert_eq!(facts.expire_movement_items(15_000_000), 0);
        assert!(facts.apply_quest_callback(
            1,
            1,
            original,
            &[],
            &[],
            false,
            Some(&timer(2, 30_000_000))
        ));
        assert!(!facts.apply_quest_callback(
            1,
            2,
            original,
            &[],
            &[],
            false,
            Some(&timer(1, 31_000_000))
        ));
        assert_eq!((facts.object_revision(1), facts.object_revision(2)), (2, 3));
        assert_eq!(facts.next_movement_decay_time(), Some(30_000_000));
        assert_eq!(facts.expire_movement_items(30_000_000), 1);
        assert_eq!((facts.object_revision(1), facts.object_revision(2)), (2, 4));
        let state = facts.callbacks.lock().map_err(|_| "callback lock")?;
        assert_eq!(
            state.changed.get(&2).map(|(_, value)| value.appearance_id),
            Some(2074)
        );
        Ok(())
    }

    #[test]
    fn timed_target_floor_change_restores_collision_at_the_same_revision() -> Result<(), String> {
        let facts = BundleFacts::default();
        let closed = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 1085,
            blocks_projectile: true,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let open = EntryFacts {
            appearance_id: 7181,
            ..closed
        };
        let projection = QuestCallbackProjection::TimedTargetTransform {
            key: 2,
            expected: 0,
            after: open,
            restore: closed,
            due: 10,
            floor_change_walkable: true,
        };
        assert!(facts.apply_quest_callback(1, 0, closed, &[], &[], false, Some(&projection)));
        assert_eq!(
            facts
                .callbacks
                .lock()
                .map_err(|_| "callback lock")?
                .passable
                .get(&2),
            Some(&true)
        );
        assert_eq!(facts.expire_movement_items(9), 0);
        assert_eq!(facts.expire_movement_items(10), 1);
        let states = facts.callbacks.lock().map_err(|_| "callback lock")?;
        assert!(!states.passable.contains_key(&2));
        assert_eq!(states.changed.get(&2), Some(&(2, closed)));
        Ok(())
    }

    #[test]
    fn fourth_amphora_starts_one_expiry_for_the_group() -> Result<(), String> {
        let facts = BundleFacts::default();
        let original = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 4995,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let broken = EntryFacts {
            appearance_id: 4996,
            ..original
        };
        for key in 1..=3 {
            assert!(facts.apply_quest_callback(key, 0, broken, &[], &[], false, None));
        }
        assert_eq!(facts.next_movement_decay_time(), None);
        let deadline = 320_000_000;
        let reset = QuestCallbackProjection::TimedAmphoras {
            due: deadline,
            restore: original,
            others: [(1, 1, original), (2, 1, original), (3, 1, original)],
        };
        assert!(facts.apply_quest_callback(4, 0, broken, &[], &[], false, Some(&reset)));
        assert_eq!(facts.next_movement_decay_time(), Some(deadline));
        assert_eq!(facts.expire_movement_items(deadline - 1), 0);
        assert_eq!(facts.expire_movement_items(deadline), 4);
        let state = facts.callbacks.lock().map_err(|_| "callback lock")?;
        for key in 1..=4 {
            assert_eq!(state.changed.get(&key), Some(&(2, original)));
        }
        Ok(())
    }

    #[test]
    fn source_scene_item_remains_after_lever_reset() -> Result<(), String> {
        let facts = BundleFacts::default();
        let resting = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 1,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let lever = EntryFacts {
            appearance_id: 2,
            ..resting
        };
        let item = EntryFacts {
            appearance_id: 3,
            ..resting
        };
        let position = TilePos {
            x: 1,
            y: 2,
            floor: -7,
        };
        let deadline = 4_000_000;
        let projection = QuestCallbackProjection::Scene {
            mutations: vec![QuestSceneMutation::Create {
                position,
                facts: item,
                passable: true,
                payment: None,
                destination: None,
                reuse_existing: false,
            }],
            remove_self: false,
            source_reset: Some((deadline, resting)),
        };
        assert!(facts.apply_quest_callback(1, 0, lever, &[], &[], false, Some(&projection)));
        assert_eq!(facts.expire_movement_items(deadline - 1), 0);
        assert_eq!(facts.expire_movement_items(deadline), 1);
        assert!(!facts.apply_quest_callback(1, 2, lever, &[], &[], false, Some(&projection)));
        let state = facts.callbacks.lock().map_err(|_| "callback lock")?;
        assert_eq!(state.changed.get(&1), Some(&(2, resting)));
        let entries = state.movement_items.get(&position).ok_or("scene item")?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].facts, item);
        Ok(())
    }

    #[test]
    fn source_scene_item_can_be_reused_after_lever_reset() -> Result<(), String> {
        let facts = BundleFacts::default();
        let resting = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 1,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let lever = EntryFacts {
            appearance_id: 2,
            ..resting
        };
        let item = EntryFacts {
            appearance_id: 3,
            ..resting
        };
        let position = TilePos {
            x: 1,
            y: 2,
            floor: -7,
        };
        let deadline = 4_000_000;
        let create = |passable| QuestCallbackProjection::Scene {
            mutations: vec![QuestSceneMutation::Create {
                position,
                facts: item,
                passable,
                payment: None,
                destination: None,
                reuse_existing: true,
            }],
            remove_self: false,
            source_reset: Some((deadline, resting)),
        };
        let projection = create(true);
        assert!(facts.apply_quest_callback(1, 0, lever, &[], &[], false, Some(&projection)));
        assert_eq!(facts.expire_movement_items(deadline - 1), 0);
        assert_eq!(facts.expire_movement_items(deadline), 1);
        assert!(facts.apply_quest_callback(1, 2, lever, &[], &[], false, Some(&projection)));
        {
            let state = facts.callbacks.lock().map_err(|_| "callback lock")?;
            assert_eq!(state.changed.get(&1), Some(&(3, lever)));
            let entries = state.movement_items.get(&position).ok_or("scene item")?;
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].facts, item);
        }
        assert_eq!(facts.expire_movement_items(deadline), 1);
        let original = facts.movement_item_entries();

        assert!(
            facts
                .stage_timed_scene_creation(1, 4, lever, &create(false))
                .is_none()
        );

        let reserve = || facts.stage_timed_scene_creation(1, 4, lever, &projection);
        let abandoned = reserve().ok_or("reserve scene with existing item")?;
        assert!(reserve().is_none());
        assert!(!facts.apply_quest_callback(2, 0, lever, &[], &[], false, Some(&projection)));
        assert_eq!(facts.object_revision(1), 4);
        drop(abandoned);

        let stage = reserve().ok_or("reserve scene again")?;
        assert!(facts.apply_quest_callback(3, 0, lever, &[], &[], false, None));
        let published_due = 2 * deadline;
        stage.publish(published_due);
        assert_eq!(facts.object_revision(1), 5);
        assert_eq!(facts.object_revision(3), 1);
        assert_eq!(facts.next_movement_decay_time(), Some(published_due));
        assert_eq!(facts.expire_movement_items(published_due - 1), 0);
        assert_eq!(facts.expire_movement_items(published_due), 1);
        assert_eq!(facts.object_revision(1), 6);
        let current = facts.movement_item_entries();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].0, position);
        assert_eq!(current[0].1.source, original[0].1.source);
        assert_eq!(current[0].1.facts, item);

        use crate::foundation::{CommandId, GameSessionId};
        let mut session_bytes = [0; 16];
        session_bytes[6] = 0x70;
        session_bytes[8] = 0x80;
        let session = GameSessionId::decode(&session_bytes).map_err(|e| e.to_string())?;
        let receipt = |ordinal| {
            CommandId::new(ordinal)
                .map(|id| CommandRef::new(session, id))
                .map_err(|e| format!("{e:?}"))
        };
        let first = receipt(1)?;
        let second = receipt(2)?;
        let third = receipt(3)?;
        let restored = BundleFacts::default();
        assert!(restored.restore_paid_scene_item(1, position, item, first));
        assert!(restored.restore_paid_scene_item(1, position, item, second));
        assert!(restored.restore_paid_scene_item(1, position, item, first));
        assert!(!restored.restore_paid_scene_item(2, position, item, second));
        assert_eq!(restored.movement_item_entries().len(), 1);
        assert!(restored.restore_paid_scene_item(2, position, item, third));
        assert_eq!(restored.movement_item_entries().len(), 2);
        assert_eq!(restored.object_revision(1), 0);
        assert_eq!(restored.next_movement_decay_time(), None);
        Ok(())
    }

    #[test]
    fn recurring_movement_decay_rearms_and_respects_the_object_revision() {
        let facts = BundleFacts::default();
        let open = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 2145,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let closed = EntryFacts {
            appearance_id: 2146,
            ..open
        };
        let period = NonZeroU64::MIN;
        assert!(facts.cycle_base_movement_item(1, 0, closed, open, 10, period));
        assert_eq!(facts.next_movement_decay_time(), Some(11));
        assert_eq!(facts.expire_movement_items(10), 0);
        assert_eq!(facts.expire_movement_items(11), 1);
        assert_eq!(facts.next_movement_decay_time(), Some(12));
        assert_eq!(facts.expire_movement_items(12), 1);
        assert_eq!(facts.object_revision(1), 3);
        assert!(facts.apply_quest_callback(1, 3, closed, &[], &[], false, None));
        assert_eq!(facts.expire_movement_items(13), 0);
        assert_eq!(facts.object_revision(1), 4);
        assert_eq!(facts.next_movement_decay_time(), None);
    }

    #[test]
    fn source_reset_deadline_cannot_overwrite_a_newer_transform() {
        let facts = BundleFacts::default();
        let original = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 10186,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let active = EntryFacts {
            appearance_id: 10187,
            ..original
        };
        let reset = QuestCallbackProjection::TimedTransform {
            due: 10_000_000,
            restore: original,
        };
        assert!(facts.apply_quest_callback(1, 0, active, &[], &[], false, Some(&reset)));
        assert_eq!(facts.expire_movement_items(9_999_999), 0);
        assert_eq!(facts.object_revision(1), 1);
        assert_eq!(facts.expire_movement_items(10_000_000), 1);
        assert_eq!(facts.object_revision(1), 2);
        assert!(facts.apply_quest_callback(1, 2, active, &[], &[], false, Some(&reset)));
        assert!(facts.apply_quest_callback(1, 3, active, &[], &[], false, None));
        assert_eq!(facts.expire_movement_items(10_000_001), 0);
        assert_eq!(facts.object_revision(1), 4);
    }
}

#[cfg(test)]
mod readset_tests {
    use super::*;
    #[test]
    fn shared_entrance_traversal_keeps_the_source_deadline_and_revision() -> Result<(), String> {
        let facts = BundleFacts::default();
        let source = TilePos {
            x: 32849,
            y: 32233,
            floor: -9,
        };
        let destination = TilePos {
            x: 32857,
            y: 32234,
            floor: -11,
        };
        let owner = placement_key(source, 1).ok_or("source key")?;
        let ashes = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 3134,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let portal = EntryFacts {
            appearance_id: 1949,
            ..ashes
        };
        let entrance = QuestCallbackProjection::TimedEntrance {
            due: 20,
            restore: ashes,
            position: source,
            destination,
        };
        assert!(facts.apply_quest_callback(owner, 0, portal, &[], &[], false, Some(&entrance)));
        assert_eq!(
            facts.quest_portal_destination(source, 10),
            Some(destination)
        );
        assert_eq!(
            facts.quest_portal_destination(source, 19),
            Some(destination)
        );
        assert_eq!(facts.object_revision(owner), 1);
        {
            let states = facts.callbacks.lock().map_err(|_| "facts lock")?;
            assert!(
                !states.movement_items.contains_key(&source),
                "the base glyph is the only rendered portal"
            );
        }
        assert_eq!(facts.expire_movement_items(19), 0);
        assert_eq!(facts.quest_portal_destination(source, 20), None);
        assert_eq!(facts.expire_movement_items(20), 2);
        assert_eq!(facts.object_revision(owner), 2);
        assert_eq!(facts.quest_portal_destination(source, 0), None);
        let next = QuestCallbackProjection::TimedEntrance {
            due: 30,
            restore: ashes,
            position: source,
            destination,
        };
        assert!(facts.apply_quest_callback(owner, 2, portal, &[], &[], false, Some(&next)));
        let changed = EntryFacts {
            appearance_id: 1948,
            ..ashes
        };
        assert!(facts.apply_quest_callback(owner, 3, changed, &[], &[], false, None));
        assert_eq!(
            facts.quest_portal_destination(source, 25),
            None,
            "a stale source cannot teleport"
        );
        assert_eq!(
            facts.expire_movement_items(30),
            1,
            "the stale reset cannot overwrite a newer source"
        );
        assert_eq!(facts.object_revision(owner), 4);
        Ok(())
    }

    #[test]
    fn remote_trial_reset_is_atomic_and_revision_fenced() {
        let facts = BundleFacts::default();
        let original = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 2074,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let lit = EntryFacts {
            appearance_id: 2075,
            ..original
        };
        let reset = QuestCallbackProjection::TimedRemoteTransform {
            key: 11,
            expected: 0,
            after: lit,
            restore: original,
            due: 15_000_000,
        };
        assert!(facts.apply_quest_callback(10, 0, original, &[], &[], false, Some(&reset)));
        // A second trial source cannot publish against the earlier shared revision.
        assert!(!facts.apply_quest_callback(12, 0, original, &[], &[], false, Some(&reset)));
        assert_eq!(facts.object_revision(12), 0);
        assert_eq!(facts.expire_movement_items(14_999_999), 0);
        assert_eq!(facts.expire_movement_items(15_000_000), 1);
        assert_eq!(facts.object_revision(11), 2);
        let next = QuestCallbackProjection::TimedRemoteTransform {
            key: 11,
            expected: 2,
            after: lit,
            restore: original,
            due: 30_000_000,
        };
        assert!(facts.apply_quest_callback(12, 0, original, &[], &[], false, Some(&next)));
        // An intervening edit owns the newer revision; an old reset cannot overwrite it.
        assert!(facts.apply_quest_callback(11, 3, lit, &[], &[], false, None));
        assert_eq!(facts.expire_movement_items(30_000_000), 0);
        assert_eq!(facts.object_revision(11), 4);
    }

    #[test]
    fn m49_arrival_readset_holds_all_eight_cells_without_mutating_charges() -> Result<(), String> {
        let facts = BundleFacts::default();
        let cells: Vec<_> = (10..18).map(|key| (key, 0)).collect();
        let published = facts.with_quest_readset(&cells, || {
            // Keep the same map owner locked through consequence publication.
            assert!(facts.callbacks.try_lock().is_err());
            49
        });
        assert_eq!(published, Some(49));
        for (key, revision) in &cells {
            assert_eq!(facts.object_revision(*key), *revision);
        }
        let mut calls = 0;
        let mut publish = || {
            calls += 1;
        };
        assert!(facts.with_quest_readset(&[], &mut publish).is_none());
        assert!(
            facts
                .with_quest_readset(&[(10, 0), (10, 0)], &mut publish)
                .is_none()
        );
        assert!(
            facts
                .with_quest_readset(&[(10, u64::MAX)], &mut publish)
                .is_none()
        );
        let too_many: Vec<_> = (10..19).map(|key| (key, 0)).collect();
        assert!(facts.with_quest_readset(&too_many, &mut publish).is_none());
        assert_eq!(calls, 0);
        let mut stale = cells.clone();
        stale[7].1 = 1;
        assert!(facts.with_quest_readset(&stale, || 1).is_none());
        let mut states = facts.callbacks.lock().map_err(|_| "map owner")?;
        Arc::make_mut(&mut states).hidden.insert(17);
        drop(states);
        assert!(facts.with_quest_readset(&cells, || 1).is_none());
        Ok(())
    }

    #[test]
    fn multi_cell_readset_refuses_stale_unchanged_cell_without_partial_writes() {
        let facts = BundleFacts::default();
        let before = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 9935,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        let after = EntryFacts {
            appearance_id: 9933,
            ..before
        };
        // A transformed source state need not occur anywhere in the pinned base palette.
        let mut served = BundleFacts::default();
        served.movement_definitions.insert(9933, after);
        let key = placement_key(
            TilePos {
                x: 33352,
                y: 31126,
                floor: -5,
            },
            1,
        );
        assert_eq!(
            key.and_then(|key| served.quest_callback_replacement(key, 9933)),
            Some(after)
        );

        let projection = QuestCallbackProjection::ReadsetTransforms {
            entries: vec![(10, 0, Some(after)), (11, 0, None)],
            reset: Some((5_000_000, before)),
        };
        assert!(facts.apply_quest_callback(1, 0, after, &[], &[], false, Some(&projection)));
        assert_eq!(facts.object_revision(10), 1);
        assert_eq!(facts.object_revision(11), 0);
        assert_eq!(facts.expire_movement_items(4_999_999), 0);
        assert_eq!(facts.expire_movement_items(5_000_000), 1);
        assert!(facts.apply_quest_callback(11, 0, after, &[], &[], false, None));
        let stale = QuestCallbackProjection::ReadsetTransforms {
            entries: vec![(10, 1, Some(before)), (11, 0, None)],
            reset: None,
        };
        assert!(!facts.apply_quest_callback(1, 2, after, &[], &[], false, Some(&stale)));
        assert_eq!(facts.object_revision(1), 2);
        assert_eq!(facts.object_revision(10), 1);
        assert_eq!(facts.object_revision(11), 1);
        let board = |size: u64| QuestCallbackProjection::ReadsetTransforms {
            entries: (20..20 + size)
                .map(|key| (key, 0, (key == 20).then_some(after)))
                .collect(),
            reset: None,
        };
        assert!(!facts.apply_quest_callback(2, 0, after, &[], &[], false, Some(&board(26))));
        assert_eq!(facts.object_revision(20), 0);
        assert!(facts.apply_quest_callback(2, 0, after, &[], &[], false, Some(&board(25))));
        assert_eq!(facts.object_revision(20), 1);
        assert_eq!(facts.object_revision(44), 0);
        assert!(facts.apply_quest_callback(44, 0, after, &[], &[], false, None));
        let stale_board = QuestCallbackProjection::ReadsetTransforms {
            entries: (20..45)
                .map(|key| (key, u64::from(key == 20), (key == 20).then_some(before)))
                .collect(),
            reset: None,
        };
        assert!(!facts.apply_quest_callback(2, 1, after, &[], &[], false, Some(&stale_board)));
        assert_eq!(facts.object_revision(20), 1);
        assert_eq!(facts.next_movement_decay_time(), None);
    }
}
