//! Bounded Channel-local timed tile swaps over the immutable base map. A swap
//! replaces the composed stack of its tiles until its deadline, its close or the
//! loss of the player who opened it. Dropped items and creatures stay where they
//! are. The state is memory only: a restart shows the authored map again.
use super::*;
use crate::foundation::{ExactActorRef, GameSessionId};

/// The player whose callback opened a swap.
pub type TimedSwapOwner = (ExactActorRef, GameSessionId);

/// The replacement of one tile, bottom first, by appearance id. A list that does
/// not start with a ground keeps the authored ground under it.
#[derive(Clone, Copy, Debug)]
pub struct TimedSwapTile<'a> {
    pub position: TilePos,
    pub items: &'a [u16],
    pub blocked: bool,
}

#[derive(Clone, Debug)]
pub(in crate::map::facts) struct SwappedTile {
    name: Arc<str>,
    owner: TimedSwapOwner,
    due: u64,
    pub(in crate::map::facts) revision: u64,
    pub(in crate::map::facts) blocked: bool,
    pub(in crate::map::facts) ground_speed: u16,
    pub(in crate::map::facts) entries: Vec<EntryFacts>,
}

impl CallbackStates {
    pub(super) fn swap_footprint(&self) -> usize {
        self.swaps.values().map(|tile| 1 + tile.entries.len()).sum()
    }

    pub(super) fn next_swap_due(&self) -> Option<u64> {
        self.swaps.values().map(|tile| tile.due).min()
    }

    /// Removes the matching tiles with every transient state of their keys.
    fn close_swap_tiles(&mut self, mut closes: impl FnMut(&SwappedTile) -> bool) -> usize {
        let mut closed = Vec::new();
        self.swaps.retain(|position, tile| {
            let close = closes(tile);
            if close {
                closed.push(*position);
            }
            !close
        });
        self.forget_tile_transforms(&closed.iter().copied().collect());
        closed.len()
    }

    fn forget_tile_transforms(&mut self, tiles: &BTreeSet<TilePos>) {
        for key in tiles.iter().flat_map(|position| {
            (0..64).filter_map(move |ordinal| placement_key(*position, ordinal))
        }) {
            self.changed.remove(&key);
            self.hidden.remove(&key);
            self.passable.remove(&key);
            self.timed_base_items.remove(&key);
        }
        self.movement_decays.retain(|(_, key), _| {
            view::placement_of(*key).is_none_or(|(position, _)| !tiles.contains(&position))
        });
    }

    pub(super) fn expire_swaps(&mut self, now: u64) -> usize {
        self.close_swap_tiles(|tile| tile.due <= now)
    }
}

impl BundleFacts {
    /// Whether any tile of the named swap is open.
    #[must_use]
    pub fn timed_swap_open(&self, name: &str) -> bool {
        self.callbacks
            .lock()
            .is_ok_and(|states| states.swaps.values().any(|tile| *tile.name == *name))
    }

    /// Whether this open would replace a tile held by another swap, or, with
    /// `refuse_while_open`, repeat one which is still open. The swap named by
    /// `closing` is closed first and does not count.
    #[must_use]
    pub fn timed_swap_refused(
        &self,
        name: &str,
        closing: Option<&str>,
        positions: impl Iterator<Item = TilePos>,
        refuse_while_open: bool,
    ) -> bool {
        let Ok(states) = self.callbacks.lock() else {
            return true;
        };
        (refuse_while_open
            && closing != Some(name)
            && states.swaps.values().any(|tile| *tile.name == *name))
            || positions
                .filter_map(|position| states.swaps.get(&position))
                .any(|tile| *tile.name != *name && closing != Some(&*tile.name))
    }

    /// Publishes every tile in one step or none. An open swap of the same name
    /// keeps its deadline. An unknown appearance, a house tile, a tile with a
    /// pending write or a full Channel budget refuses the whole swap.
    pub fn open_timed_swap(
        &self,
        base: &crate::map::WorldBase,
        name: &str,
        owner: TimedSwapOwner,
        due: u64,
        tiles: &[TimedSwapTile<'_>],
    ) -> bool {
        let Ok(mut current) = self.callbacks.lock() else {
            return false;
        };
        if current.swaps.values().any(|tile| *tile.name == *name) {
            return true;
        }
        let Some(revision) = current.movement_sequence.checked_add(1) else {
            return false;
        };
        let name: Arc<str> = Arc::from(name);
        let mut prepared = BTreeMap::new();
        let mut resolved: BTreeMap<&[u16], (Vec<EntryFacts>, u16)> = BTreeMap::new();
        let mut footprint = 0;
        for tile in tiles {
            let position = tile.position;
            if self.house_tile(position)
                || current.swaps.contains_key(&position)
                || current.position_reserved(position)
                || (0..64)
                    .filter_map(|ordinal| placement_key(position, ordinal))
                    .any(|key| current.key_reserved(key))
            {
                return false;
            }
            let Some(authored) = base.tile(position.x, position.y, position.floor) else {
                return false;
            };
            let (mut entries, own_speed) = if let Some(known) = resolved.get(tile.items) {
                known.clone()
            } else {
                let mut entries = Vec::with_capacity(tile.items.len());
                for appearance in tile.items {
                    let Some(mut facts) = self.movement_item_facts(*appearance) else {
                        return false;
                    };
                    facts.pickupable = false;
                    facts.bound = false;
                    facts.count = 1;
                    entries.push(facts);
                }
                let own_speed = entries
                    .first()
                    .and_then(|entry| self.override_palette(*entry))
                    .and_then(|entry| entry.ground_speed)
                    .unwrap_or(0);
                resolved.insert(tile.items, (entries.clone(), own_speed));
                (entries, own_speed)
            };
            let kept_ground = entries
                .first()
                .is_none_or(|entry| entry.terrain_kind != Some(TerrainKind::Ground));
            let stored_speed = if kept_ground {
                let Some((ordinal, id)) = authored.ground() else {
                    return false;
                };
                let rotations = match self.rotations.lock() {
                    Ok(rotations) => Arc::clone(&rotations),
                    Err(_) => return false,
                };
                let Some(ground) = self.entry(position, ordinal, id, None, &rotations) else {
                    return false;
                };
                entries.insert(0, ground);
                authored.stored_ground_speed()
            } else {
                own_speed
            };
            footprint += 1 + entries.len();
            let swapped = SwappedTile {
                name: Arc::clone(&name),
                owner,
                due,
                revision,
                blocked: tile.blocked,
                ground_speed: view::effective_ground_speed(!tile.blocked, stored_speed),
                entries,
            };
            if prepared.insert(position, Arc::new(swapped)).is_some() {
                return false;
            }
        }
        if prepared.is_empty() || !current.has_capacity(footprint) {
            return false;
        }
        let states = Arc::make_mut(&mut current);
        states.movement_sequence = revision;
        states.forget_tile_transforms(&prepared.keys().copied().collect());
        states.swaps.append(&mut prepared);
        true
    }

    /// Restores the authored tiles of the named swap now.
    pub fn close_timed_swap(&self, name: &str) -> bool {
        self.callbacks.lock().is_ok_and(|mut states| {
            states.swaps.values().any(|tile| *tile.name == *name)
                && Arc::make_mut(&mut states).close_swap_tiles(|tile| *tile.name == *name) > 0
        })
    }

    /// Restores every swap whose owner `present` no longer accepts.
    pub fn close_orphaned_timed_swaps(
        &self,
        mut present: impl FnMut(TimedSwapOwner) -> bool,
    ) -> usize {
        let Ok(mut states) = self.callbacks.lock() else {
            return 0;
        };
        // One swap has one owner for thousands of tiles: ask once for each player.
        let mut gone = Vec::new();
        let mut asked = Vec::new();
        for tile in states.swaps.values() {
            if !asked.contains(&tile.owner) {
                asked.push(tile.owner);
                if !present(tile.owner) {
                    gone.push(tile.owner);
                }
            }
        }
        if gone.is_empty() {
            return 0;
        }
        Arc::make_mut(&mut states).close_swap_tiles(|tile| gone.contains(&tile.owner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, ChannelRuntimeV1, NodeId, WorldId};
    use crate::map::boot::tests::door_world;
    use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
    use std::error::Error;

    const COIN_AT: TilePos = TilePos {
        x: 7,
        y: 0,
        floor: -7,
    };

    fn owner() -> Result<TimedSwapOwner, Box<dyn Error>> {
        let id = |n: u8| {
            let mut bytes = [0; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes[15] = n;
            bytes
        };
        let world = WorldId::decode(&id(1))?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2))?,
            NodeId::decode(&id(3))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            ChannelContentPin::test(world),
        )?;
        let session = GameSessionId::decode(&id(4))?;
        let reserved = runtime.reserve_fresh_session(session)?;
        Ok((runtime.commit_fresh_session(reserved)?, session))
    }

    fn wall(items: &[u16]) -> [TimedSwapTile<'_>; 1] {
        [TimedSwapTile {
            position: COIN_AT,
            items,
            blocked: true,
        }]
    }

    #[test]
    fn timed_swap_opens_blocks_and_reverts_at_its_deadline() -> Result<(), Box<dyn Error>> {
        let world = door_world()?;
        let facts = world.facts();
        assert!(!facts.quest_callback_blocked(world.base(), COIN_AT, false));
        assert!(facts.open_timed_swap(world.base(), "t/wall", owner()?, 10, &wall(&[1629])));
        assert!(facts.timed_swap_open("t/wall"));
        assert!(facts.quest_callback_blocked(world.base(), COIN_AT, false));
        assert_eq!(facts.next_movement_decay_time(), Some(10));
        assert_eq!(facts.expire_movement_items(9), 0);
        assert_eq!(facts.expire_movement_items(10), 1);
        assert!(!facts.timed_swap_open("t/wall"));
        assert!(!facts.quest_callback_blocked(world.base(), COIN_AT, false));
        assert_eq!(facts.next_movement_decay_time(), None);
        Ok(())
    }

    #[test]
    fn timed_swap_refuses_unknown_appearances_and_held_tiles() -> Result<(), Box<dyn Error>> {
        let world = door_world()?;
        let facts = world.facts();
        let owner = owner()?;
        assert!(!facts.open_timed_swap(world.base(), "t/wall", owner, 10, &wall(&[4444])));
        assert!(!facts.timed_swap_open("t/wall"));
        assert!(facts.open_timed_swap(world.base(), "t/wall", owner, 10, &wall(&[1629])));
        assert!(!facts.open_timed_swap(world.base(), "t/other", owner, 10, &wall(&[1629])));
        let at = || [COIN_AT].into_iter();
        assert!(facts.timed_swap_refused("t/other", None, at(), false));
        assert!(!facts.timed_swap_refused("t/other", Some("t/wall"), at(), false));
        assert!(!facts.timed_swap_refused("t/wall", None, at(), false));
        assert!(facts.timed_swap_refused("t/wall", None, at(), true));
        // A repeated open keeps the first deadline.
        assert!(facts.open_timed_swap(world.base(), "t/wall", owner, 99, &wall(&[1629])));
        assert_eq!(facts.next_movement_decay_time(), Some(10));
        Ok(())
    }

    #[test]
    fn a_closed_swap_asks_once_for_an_owner_and_forgets_only_its_tiles()
    -> Result<(), Box<dyn Error>> {
        let world = door_world()?;
        let facts = world.facts();
        let owner = owner()?;
        assert!(facts.open_timed_swap(world.base(), "t/wall", owner, 10, &wall(&[1629])));
        let mut asked = 0;
        let mut there = |_: TimedSwapOwner| {
            asked += 1;
            true
        };
        assert_eq!(facts.close_orphaned_timed_swaps(&mut there), 0);
        assert_eq!(asked, 1);
        let inside = placement_key(COIN_AT, 0).ok_or("key")?;
        let outside = placement_key(TilePos { x: 8, ..COIN_AT }, 0).ok_or("key")?;
        {
            let mut states = facts.callbacks.lock().map_err(|_| "poisoned")?;
            Arc::make_mut(&mut states).hidden.extend([inside, outside]);
        }
        assert!(facts.close_timed_swap("t/wall"));
        let states = facts.callbacks.lock().map_err(|_| "poisoned")?;
        assert!(!states.hidden.contains(&inside) && states.hidden.contains(&outside));
        Ok(())
    }

    #[test]
    fn timed_swap_closes_by_name_and_with_its_owner() -> Result<(), Box<dyn Error>> {
        let world = door_world()?;
        let facts = world.facts();
        let owner = owner()?;
        assert!(facts.open_timed_swap(world.base(), "t/wall", owner, 10, &wall(&[1629])));
        assert!(facts.close_timed_swap("t/wall"));
        assert!(!facts.close_timed_swap("t/wall"));
        assert!(facts.open_timed_swap(world.base(), "t/wall", owner, 10, &wall(&[1629])));
        assert_eq!(facts.close_orphaned_timed_swaps(|_| true), 0);
        assert_eq!(facts.close_orphaned_timed_swaps(|held| held != owner), 1);
        assert!(!facts.quest_callback_blocked(world.base(), COIN_AT, false));
        Ok(())
    }
}
