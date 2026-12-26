//! The creatures of one Channel's think table with the few of them each question is about.
//!
//! A Channel admits thousands of creatures and every turn asks the same short questions: whose
//! think is due, whose step is due, who moved after a missed swing. Reading the whole table for
//! each answer cost a turn all creatures ever seen. A mutable access takes the row out of the
//! sets; the next bulk question puts it back where its fields say it belongs, so no writer keeps
//! an index and a forgotten one cannot go stale.

use super::CreatureAiEntry;
use super::movement_goal::MovementGoal;
use crate::foundation::ExactActorRef;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type EntryKey = [u8; 16];

/// Where one row lies in the sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    think: Option<u64>,
    step: Option<u64>,
    /// A goal to adopt, a path to search or a next step to choose.
    open: bool,
    /// A missed native swing that a movement of the target may retry.
    watching: bool,
}

impl Place {
    fn of(entry: &CreatureAiEntry) -> Self {
        let motion = &entry.motion;
        Self {
            think: entry.due_us,
            step: motion.due,
            open: entry
                .state
                .last
                .as_ref()
                .is_some_and(|report| report.sequence != motion.seen_think)
                || motion.pending.is_some()
                || (motion.due.is_none() && !matches!(motion.goal, MovementGoal::Stand)),
            watching: entry.state.attack_observation.is_some()
                && entry.state.schedule.extra_melee_pending(),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct CreatureEntries {
    rows: BTreeMap<EntryKey, CreatureAiEntry>,
    thinks: BTreeSet<(u64, EntryKey)>,
    steps: BTreeSet<(u64, EntryKey)>,
    open: BTreeSet<EntryKey>,
    watching: BTreeSet<EntryKey>,
    /// Wild creatures of a faction: the only ones another creature may hunt.
    factions: BTreeSet<EntryKey>,
    /// Rows that came back without a step since the timer owner last asked.
    stepless: BTreeSet<EntryKey>,
    /// Where the last bounded sweep stopped.
    swept: EntryKey,
    /// Rows out of the sets since a mutable access, each once.
    touched: Vec<EntryKey>,
}

impl CreatureEntries {
    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn get(&self, key: &EntryKey) -> Option<&CreatureAiEntry> {
        self.rows.get(key)
    }

    pub(super) fn get_mut(&mut self, key: &EntryKey) -> Option<&mut CreatureAiEntry> {
        let place = self.rows.get_mut(key)?.place.take();
        if let Some(place) = place {
            self.leave(key, place);
            self.touched.push(*key);
        }
        self.rows.get_mut(key)
    }

    pub(super) fn insert(&mut self, key: EntryKey, entry: CreatureAiEntry) {
        self.remove(&key);
        self.rows.insert(key, entry);
        self.touched.push(key);
    }

    pub(super) fn remove(&mut self, key: &EntryKey) -> Option<CreatureAiEntry> {
        let entry = self.rows.remove(key)?;
        self.factions.remove(key);
        match entry.place {
            Some(place) => self.leave(key, place),
            None => self.touched.retain(|held| held != key),
        }
        Some(entry)
    }

    /// In key order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&EntryKey, &CreatureAiEntry)> {
        self.rows.iter()
    }

    pub(super) fn keys(&self) -> Vec<EntryKey> {
        self.rows.keys().copied().collect()
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&CreatureAiEntry) -> bool) {
        let gone = self
            .rows
            .iter()
            .filter(|(_, entry)| !keep(entry))
            .map(|(key, _)| *key)
            .collect::<Vec<_>>();
        for key in gone {
            self.remove(&key);
        }
    }

    /// [`Self::retain`] over the next `limit` rows in key order, starting where the last sweep
    /// stopped and beginning again after the last row.
    pub(super) fn sweep(&mut self, limit: usize, keep: impl Fn(&CreatureAiEntry) -> bool) {
        use std::ops::Bound::{Excluded, Unbounded};
        let next = self
            .rows
            .range((Excluded(self.swept), Unbounded))
            .chain(self.rows.range(..=self.swept))
            .take(limit)
            .map(|(key, entry)| (*key, keep(entry)))
            .collect::<Vec<_>>();
        if let Some((last, _)) = next.last() {
            self.swept = *last;
        }
        for (key, kept) in next {
            if !kept {
                self.remove(&key);
            }
        }
    }

    fn leave(&mut self, key: &EntryKey, place: Place) {
        if let Some(due) = place.think {
            self.thinks.remove(&(due, *key));
        }
        if let Some(due) = place.step {
            self.steps.remove(&(due, *key));
        }
        if place.open {
            self.open.remove(key);
        }
        if place.watching {
            self.watching.remove(key);
        }
    }

    /// Puts every touched row back into the sets its fields name.
    fn settle(&mut self) {
        for key in std::mem::take(&mut self.touched) {
            let Some(entry) = self.rows.get_mut(&key) else {
                continue;
            };
            let place = Place::of(entry);
            entry.place = Some(place);
            let state = &entry.state;
            if state.companion.is_none() && !state.profile.default_source_faction() {
                self.factions.insert(key);
            } else {
                self.factions.remove(&key);
            }
            if let Some(due) = place.think {
                self.thinks.insert((due, key));
            }
            match place.step {
                Some(due) => {
                    self.steps.insert((due, key));
                }
                None => {
                    self.stepless.insert(key);
                }
            }
            if place.open {
                self.open.insert(key);
            }
            if place.watching {
                self.watching.insert(key);
            }
        }
    }

    fn touched_rows(&self) -> impl Iterator<Item = &CreatureAiEntry> {
        self.touched.iter().filter_map(|key| self.rows.get(key))
    }

    /// The pending thinks in (due, key) order.
    pub(super) fn thinks(&mut self) -> &BTreeSet<(u64, EntryKey)> {
        self.settle();
        &self.thinks
    }

    /// The wild creatures of a faction, in key order.
    pub(super) fn of_factions(&mut self) -> impl Iterator<Item = &CreatureAiEntry> {
        self.settle();
        self.factions.iter().filter_map(|key| self.rows.get(key))
    }

    /// [`Self::thinks`] beside a read of the rows. The caller asked for `thinks` first and has
    /// changed no row since.
    pub(super) fn settled_thinks(&self) -> impl Iterator<Item = &(u64, EntryKey)> {
        debug_assert!(self.touched.is_empty());
        self.thinks.iter()
    }

    /// The creatures with a pending think, in no order.
    pub(super) fn thinking(&self) -> impl Iterator<Item = &CreatureAiEntry> {
        self.thinks
            .iter()
            .filter_map(|(_, key)| self.rows.get(key))
            .chain(self.touched_rows().filter(|entry| entry.due_us.is_some()))
    }

    pub(super) fn first_think(&self) -> Option<u64> {
        self.thinks
            .first()
            .map(|(due, _)| *due)
            .into_iter()
            .chain(self.touched_rows().filter_map(|entry| entry.due_us))
            .min()
    }

    pub(super) fn pending_thinks(&self) -> usize {
        self.thinks.len()
            + self
                .touched_rows()
                .filter(|entry| entry.due_us.is_some())
                .count()
    }

    /// The creatures a movement turn may change up to `through`, in key order: a goal to adopt,
    /// a path to search, a step to choose or a step that is due. One that only waits for a later
    /// step is not among them.
    pub(super) fn movement_work(&mut self, through: u64) -> Vec<EntryKey> {
        self.settle();
        let mut keys = self
            .steps
            .range(..=(through, [u8::MAX; 16]))
            .map(|(_, key)| *key)
            .chain(self.open.iter().copied())
            .collect::<Vec<_>>();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// The earliest step deadline of the creatures `counts` accepts.
    pub(super) fn first_step(&self, counts: impl Fn(&CreatureAiEntry) -> bool) -> Option<u64> {
        self.steps
            .iter()
            .find(|(_, key)| self.rows.get(key).is_some_and(&counts))
            .map(|(due, _)| *due)
            .into_iter()
            .chain(
                self.touched_rows()
                    .filter(|entry| counts(entry))
                    .filter_map(|entry| entry.motion.due),
            )
            .min()
    }

    /// The creatures whose path search waits for its budget or its plan.
    pub(super) fn path_waiting(&self) -> impl Iterator<Item = &CreatureAiEntry> {
        self.open
            .iter()
            .filter_map(|key| self.rows.get(key))
            .chain(self.touched_rows())
            .filter(|entry| entry.motion.pending.is_some())
    }

    pub(super) fn path_waits(&self) -> bool {
        self.path_waiting().next().is_some()
    }

    /// The creatures with a goal to adopt, a path to search or a step to choose, in key order.
    pub(super) fn open(&mut self) -> Vec<EntryKey> {
        self.settle();
        self.open.iter().copied().collect()
    }

    /// The creatures that lost or never had a step since the last call: their timer, if any, is
    /// to be cancelled.
    pub(super) fn take_stepless(&mut self) -> Vec<ExactActorRef> {
        self.settle();
        std::mem::take(&mut self.stepless)
            .iter()
            .filter_map(|key| self.rows.get(key))
            .filter(|entry| entry.motion.due.is_none())
            .map(|entry| entry.state.actor())
            .collect()
    }

    /// The creatures whose missed native swing waits for a movement, in key order.
    pub(super) fn watching(&mut self) -> Vec<EntryKey> {
        self.settle();
        self.watching.iter().copied().collect()
    }

    pub(super) fn watching_rows(&self) -> impl Iterator<Item = &CreatureAiEntry> {
        self.watching
            .iter()
            .filter_map(|key| self.rows.get(key))
            .chain(self.touched_rows())
    }
}
