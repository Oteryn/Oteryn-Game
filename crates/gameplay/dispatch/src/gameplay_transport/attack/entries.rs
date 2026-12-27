//! The Channel's attack entries with an index of their due swings.
//!
//! Every connection's combat tick asks for the due swings, so a scan for each tick grows with the
//! square of the players. The index names a due swing once: the first tick after its due time
//! makes the pass, whichever connection it comes from. A swing which that pass had to leave
//! waits for its own connection's tick, or for the Channel's housekeeping pass.

use super::ActorAttack;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, Index, IndexMut};

/// How often one pass visits every entry of the Channel. Below the 250 ms combat tick, so a lone
/// player's own tick makes each of them.
const HOUSEKEEPING_MICROS: u64 = 200_000;

/// Which swings a pass may make.
#[derive(Debug, Clone, Copy)]
pub(super) enum SwingCaller {
    /// The combat tick of one connection.
    Tick(GameSessionId),
    /// The owner of the swings that found the write connection busy.
    Starved,
    /// A fixture that drives the turns itself: every entry, each time.
    #[cfg(test)]
    Every,
}

/// The entries one pass visits.
#[derive(Debug)]
pub(super) struct SwingRows {
    /// Every entry is looked over: gone players, hidden attackers and lost targets.
    pub(super) housekeeping: bool,
    /// The entries that may swing; `None` is all of them.
    due: Option<BTreeSet<GameSessionId>>,
}

impl SwingRows {
    pub(super) fn may_swing(&self, entry: &ActorAttack) -> bool {
        self.due
            .as_ref()
            .is_none_or(|due| due.contains(&entry.session))
    }

    /// The entries that may swing, in the entries' own order.
    pub(super) fn swinging<'a>(&self, entries: &'a AttackEntries) -> Vec<&'a ActorAttack> {
        let Some(due) = &self.due else {
            return entries.iter().collect();
        };
        let mut rows: Vec<_> = due.iter().filter_map(|id| entries.at(*id)).collect();
        rows.sort_unstable();
        rows.into_iter().map(|index| &entries[index]).collect()
    }

    /// The entries this pass looks at, in the entries' own order.
    pub(super) fn visited(&self, entries: &AttackEntries) -> Vec<(ExactActorRef, GameSessionId)> {
        let name = |entry: &ActorAttack| (entry.actor, entry.session);
        if self.housekeeping {
            entries.iter().map(name).collect()
        } else {
            self.swinging(entries).into_iter().map(name).collect()
        }
    }
}

/// One entry per session. A changed entry is keyed again before the index is read.
#[derive(Debug, Default)]
pub(super) struct AttackEntries {
    rows: Vec<ActorAttack>,
    at: BTreeMap<GameSessionId, usize>,
    /// The swings no pass has visited since they came due, by due time.
    due: BTreeSet<(u64, GameSessionId)>,
    keyed: BTreeMap<GameSessionId, u64>,
    touched: BTreeSet<GameSessionId>,
    housekept_at: Option<u64>,
    /// How many entries the claims looked at.
    #[cfg(all(test, not(oteryn_pg_shard_secondary)))]
    pub(super) examined: u64,
}

impl Deref for AttackEntries {
    type Target = [ActorAttack];
    fn deref(&self) -> &[ActorAttack] {
        &self.rows
    }
}

impl<'a> IntoIterator for &'a AttackEntries {
    type Item = &'a ActorAttack;
    type IntoIter = std::slice::Iter<'a, ActorAttack>;
    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

impl Index<usize> for AttackEntries {
    type Output = ActorAttack;
    fn index(&self, index: usize) -> &ActorAttack {
        &self.rows[index]
    }
}

impl IndexMut<usize> for AttackEntries {
    fn index_mut(&mut self, index: usize) -> &mut ActorAttack {
        let entry = &mut self.rows[index];
        self.touched.insert(entry.session);
        entry
    }
}

/// When the next swing of `entry` is due, `0` for at once; `None` without a held target.
fn due_at(entry: &ActorAttack, interval: u64) -> Option<u64> {
    entry.state.target()?;
    Some(
        entry
            .state
            .next_due(interval)
            .map_or(0, SemanticTimeMicros::get),
    )
}

fn is_due(entry: &ActorAttack, now: u64, interval: u64) -> bool {
    due_at(entry, interval).is_some_and(|due| due <= now)
}

impl AttackEntries {
    fn at(&self, session: GameSessionId) -> Option<usize> {
        self.at.get(&session).copied()
    }

    pub(super) fn position(&self, actor: ExactActorRef, session: GameSessionId) -> Option<usize> {
        let index = self.at(session)?;
        if self.rows[index].actor == actor {
            return Some(index);
        }
        self.rows
            .iter()
            .position(|entry| entry.actor == actor && entry.session == session)
    }

    pub(super) fn holds_session(&self, session: GameSessionId) -> bool {
        self.at.contains_key(&session)
    }

    pub(super) fn get_mut(&mut self, index: usize) -> Option<&mut ActorAttack> {
        let entry = self.rows.get_mut(index)?;
        self.touched.insert(entry.session);
        Some(entry)
    }

    #[cfg(all(test, not(oteryn_pg_shard_secondary)))]
    pub(super) fn first_mut(&mut self) -> Option<&mut ActorAttack> {
        self.get_mut(0)
    }

    pub(super) fn try_reserve(
        &mut self,
        more: usize,
    ) -> Result<(), std::collections::TryReserveError> {
        self.rows.try_reserve(more)
    }

    pub(super) fn push(&mut self, entry: ActorAttack) {
        self.touched.insert(entry.session);
        self.at.insert(entry.session, self.rows.len());
        self.rows.push(entry);
    }

    pub(super) fn swap_remove(&mut self, index: usize) -> ActorAttack {
        let entry = self.rows.swap_remove(index);
        self.at.remove(&entry.session);
        self.touched.insert(entry.session);
        if let Some(moved) = self.rows.get(index) {
            self.at.insert(moved.session, index);
        }
        entry
    }

    pub(super) fn retain(&mut self, keep: impl FnMut(&ActorAttack) -> bool) {
        let before = self.rows.len();
        self.rows.retain(keep);
        if self.rows.len() != before {
            let left: BTreeMap<_, _> = self
                .rows
                .iter()
                .enumerate()
                .map(|(index, entry)| (entry.session, index))
                .collect();
            let old = std::mem::replace(&mut self.at, left);
            self.touched
                .extend(old.into_keys().filter(|id| !self.at.contains_key(id)));
        }
    }

    /// The entry of `source` goes on in the session `destination`.
    pub(super) fn move_session(&mut self, index: usize, destination: GameSessionId) {
        let source = std::mem::replace(&mut self.rows[index].session, destination);
        self.at.remove(&source);
        self.at.insert(destination, index);
        self.touched.extend([source, destination]);
    }

    fn settle(&mut self, interval: u64) {
        for session in std::mem::take(&mut self.touched) {
            let key = self.at.get(&session).and_then(|index| {
                let entry = &self.rows[*index];
                due_at(entry, interval)
                    .filter(|due| entry.visited_us.is_none_or(|visited| visited < *due))
            });
            #[cfg(all(test, not(oteryn_pg_shard_secondary)))]
            {
                self.examined += 1;
            }
            let old = match key {
                Some(due) => self.keyed.insert(session, due),
                None => self.keyed.remove(&session),
            };
            if old == key {
                continue;
            }
            if let Some(old) = old {
                self.due.remove(&(old, session));
            }
            if let Some(due) = key {
                self.due.insert((due, session));
            }
        }
    }

    /// The entries a pass of `caller` visits at `now`, or `None` when no swing waits for it.
    /// A claimed swing belongs to this pass: no other tick makes a pass for it.
    pub(super) fn claim(
        &mut self,
        caller: SwingCaller,
        now: SemanticTimeMicros,
        interval: u64,
    ) -> Option<SwingRows> {
        let own = match caller {
            #[cfg(test)]
            SwingCaller::Every => {
                return Some(SwingRows {
                    housekeeping: true,
                    due: None,
                });
            }
            SwingCaller::Starved => None,
            SwingCaller::Tick(session) => Some(session),
        };
        let now = now.get();
        self.settle(interval);
        let housekeeping = own.is_some()
            && self
                .housekept_at
                .is_none_or(|at| now < at || now - at >= HOUSEKEEPING_MICROS);
        let due: BTreeSet<GameSessionId> = if housekeeping || own.is_none() {
            #[cfg(all(test, not(oteryn_pg_shard_secondary)))]
            {
                self.examined += self.rows.len() as u64;
            }
            self.rows
                .iter()
                .filter(|entry| is_due(entry, now, interval))
                .map(|entry| entry.session)
                .collect()
        } else {
            self.due
                .iter()
                .take_while(|(due, _)| *due <= now)
                .map(|(_, session)| *session)
                .chain(own.filter(|own| {
                    self.at(*own)
                        .is_some_and(|index| is_due(&self.rows[index], now, interval))
                }))
                .collect()
        };
        if housekeeping {
            self.housekept_at = Some(now);
        } else if due.is_empty() {
            return None;
        }
        for session in &due {
            if let Some(index) = self.at(*session) {
                self[index].visited_us = Some(now);
            }
        }
        #[cfg(all(test, not(oteryn_pg_shard_secondary)))]
        {
            self.examined += due.len() as u64;
        }
        Some(SwingRows {
            housekeeping,
            due: Some(due),
        })
    }
}
