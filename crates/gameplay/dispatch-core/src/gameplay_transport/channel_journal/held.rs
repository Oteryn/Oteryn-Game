//! The corpses that lie in memory alone. A Channel of 500 players may have tens of thousands, so
//! nothing here walks all of them: a kill, a touch and a tick each cost what they find.

use super::list::AgedCorpses;
use crate::domain::CharacterId;
use crate::durability::channel_batch::SaveSession;
use crate::durability::item_mint::queued::CorpseStage;
use crate::durability::item_queue::NewCorpse;
use crate::durability::item_queue::QueuedItem;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

pub type Id = [u8; 16];

/// The corpse of a kill that nobody touched. It has no row, no entry and no place in a save. The
/// first touch makes the entry that saves it, see `List::store_held`. Until then its time ends in
/// memory, and nothing is left of it.
pub struct Held {
    pub item: Arc<QueuedItem>,
    pub corpse: Arc<NewCorpse>,
    /// The creature died then.
    pub(super) since: Instant,
    /// Everybody may loot it from then on.
    pub free: Instant,
    pub stages: Arc<[CorpseStage]>,
}

impl Held {
    pub(super) fn is_over(&self, now: Instant) -> bool {
        self.stages
            .last()
            .is_none_or(|last| now.saturating_duration_since(self.since) >= last.ends)
    }

    fn stage(&self, now: Instant) -> usize {
        let age = now.saturating_duration_since(self.since);
        self.stages.iter().take_while(|one| one.ends <= age).count()
    }

    /// When the stage that it has at `now` ends.
    fn next(&self, now: Instant) -> Instant {
        self.stages
            .get(self.stage(now))
            .map_or(now, |stage| self.since + stage.ends)
    }
}

#[derive(Default)]
pub struct HeldCorpses {
    bodies: BTreeMap<Id, Held>,
    /// The body of every item that lies in one, and of the corpse itself.
    items: BTreeMap<Id, Id>,
    cells: BTreeMap<Vec<u8>, BTreeSet<Id>>,
    killers: BTreeMap<CharacterId, BTreeSet<Id>>,
    /// When each body changes next: to its next stage, or it is over.
    due: BTreeSet<(Instant, Id)>,
    /// The bodies that the functions here looked at.
    #[cfg(any(test, feature = "test-support"))]
    visited: std::cell::Cell<usize>,
}

impl HeldCorpses {
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn get(&self, corpse: Id) -> Option<&Held> {
        self.visit(1);
        self.bodies.get(&corpse)
    }

    /// Add a body that is not here yet and whose first stage begins now.
    pub fn insert(&mut self, held: Held) {
        self.visit(1);
        let id = held.corpse.copy.corpse;
        for item in held.item.touches.iter().chain([&id]) {
            self.items.insert(*item, id);
        }
        let cell = held.corpse.cell.clone();
        self.cells.entry(cell).or_default().insert(id);
        let killer = held.item.session.character;
        self.killers.entry(killer).or_default().insert(id);
        self.due.insert((held.next(held.since), id));
        self.bodies.insert(id, held);
    }

    pub(super) fn remove(&mut self, corpse: Id) -> Option<Held> {
        self.visit(1);
        let held = self.bodies.remove(&corpse)?;
        for item in held.item.touches.iter().chain([&corpse]) {
            self.items.remove(item);
        }
        leave(&mut self.cells, &held.corpse.cell, corpse);
        leave(&mut self.killers, &held.item.session.character, corpse);
        // One of these is the moment that waits for it, whatever the last tick saw.
        for stage in held.stages.iter() {
            self.due.remove(&(held.since + stage.ends, corpse));
        }
        Some(held)
    }

    /// The bodies that `items` name: themselves, or by something in them. Each one once.
    pub(super) fn with_items(&self, items: &[Id]) -> BTreeSet<Id> {
        self.found(items.iter().filter_map(|item| self.items.get(item)))
    }

    pub(super) fn has_item(&self, item: Id) -> bool {
        self.items.contains_key(&item)
    }

    pub(super) fn on_cell(&self, cell: &[u8]) -> BTreeSet<Id> {
        self.found(self.cells.get(cell).into_iter().flatten())
    }

    pub(super) fn count_on_cell(&self, cell: &[u8]) -> usize {
        self.cells.get(cell).map_or(0, BTreeSet::len)
    }

    /// The bodies that the play of `session` left, oldest first.
    pub fn of(&self, session: SaveSession) -> Vec<Id> {
        self.found(self.killers.get(&session.character).into_iter().flatten())
            .into_iter()
            .filter(|corpse| {
                self.bodies
                    .get(corpse)
                    .is_some_and(|held| held.item.session == session)
            })
            .collect()
    }

    /// All of them, newest first. No kill, touch or tick may ask for that.
    pub(super) fn newest_first(&self) -> impl DoubleEndedIterator<Item = (Id, &Held)> {
        self.bodies.iter().rev().map(|(id, held)| (*id, held))
    }

    /// Take out what is over, and tell which bodies look older. Only what is due is looked at.
    pub(super) fn age(&mut self, now: Instant) -> AgedCorpses {
        let mut aged = AgedCorpses::default();
        while let Some((at, corpse)) = self.due.pop_first() {
            if at > now {
                self.due.insert((at, corpse));
                break;
            }
            let Some(held) = self.get(corpse) else {
                continue;
            };
            if let Some(stage) = held.stages.get(held.stage(now)) {
                let (next, shown) = (held.next(now), stage.definition.clone());
                aged.changed.push((corpse, shown));
                self.due.insert((next, corpse));
            } else {
                self.remove(corpse);
                aged.gone.push(corpse);
            }
        }
        aged
    }

    /// The time `by` that just ended does not count for any body. This is the one place that walks
    /// all of them, once after a hold.
    pub(super) fn shift(&mut self, by: Duration, now: Instant) {
        for (corpse, held) in &mut self.bodies {
            let by = by.min(now.saturating_duration_since(held.since));
            for stage in held.stages.iter() {
                let at = held.since + stage.ends;
                if self.due.remove(&(at, *corpse)) {
                    self.due.insert((at + by, *corpse));
                    break;
                }
            }
            held.since += by;
            held.free += by;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn found<'a>(&self, bodies: impl Iterator<Item = &'a Id>) -> BTreeSet<Id> {
        let found: BTreeSet<_> = bodies.copied().collect();
        self.visit(found.len());
        found
    }

    #[cfg(any(test, feature = "test-support"))]
    fn visit(&self, bodies: usize) {
        self.visited.set(self.visited.get() + bodies);
    }

    #[cfg(not(any(test, feature = "test-support")))]
    const fn visit(&self, _bodies: usize) {}

    /// How many bodies were looked at since the last call.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_visited(&self) -> usize {
        self.visited.take()
    }
}

fn leave<K: Ord>(places: &mut BTreeMap<K, BTreeSet<Id>>, place: &K, corpse: Id) {
    if let Some(there) = places.get_mut(place) {
        there.remove(&corpse);
        if there.is_empty() {
            places.remove(place);
        }
    }
}
