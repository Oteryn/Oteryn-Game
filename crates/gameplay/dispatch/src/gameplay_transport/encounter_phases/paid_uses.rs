//! The items that a running encounter takes. The durable write and the effect are two steps,
//! so a use stays open here until its effect ran or its receipt says that nothing was taken.
//! No time ends an open use: a slow database only delays its answer.
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use std::sync::{Arc, Mutex, Weak};

/// More open uses than this are not started.
const MAX_OPEN: usize = 1024;

/// What the taken item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum PaidEffect {
    /// The rules of the fight that holds the claim of this command.
    Fight,
    /// One load of this energy cannon of Mimar's room.
    Cannon(ExactActorRef),
}

#[derive(Clone, Debug)]
pub(in crate::gameplay_transport) struct PaidUse {
    pub(in crate::gameplay_transport) command: CommandRef,
    /// The original use bytes, which the receipt must match.
    pub(in crate::gameplay_transport) wire: Vec<u8>,
    pub(in crate::gameplay_transport) fence: CurrentCharacterItemFence,
    pub(in crate::gameplay_transport) effect: PaidEffect,
    /// Alive while a caller still waits for the durable write.
    writer: Weak<()>,
}

/// The right to write one open use. Dropped without a settlement, the use is lost and its
/// receipt decides.
pub(in crate::gameplay_transport) struct PaidWriter {
    _alive: Arc<()>,
    /// An earlier attempt of the same command left its outcome open.
    pub(in crate::gameplay_transport) repeated: bool,
}

#[derive(Default, Debug)]
pub(in crate::gameplay_transport) struct PaidUses(Mutex<Vec<PaidUse>>);

impl PaidUses {
    /// Open a use right before its durable write, or take over an open one with the same
    /// command. `None` refuses the use.
    pub(in crate::gameplay_transport) fn open(
        &self,
        command: CommandRef,
        wire: &[u8],
        fence: CurrentCharacterItemFence,
        effect: PaidEffect,
    ) -> Option<PaidWriter> {
        let mut uses = self.0.lock().ok()?;
        let alive = Arc::new(());
        let writer = Arc::downgrade(&alive);
        let known = uses.iter_mut().find(|open| open.command == command);
        let repeated = known.is_some();
        if let Some(open) = known {
            if open.wire != wire || open.effect != effect {
                return None;
            }
            open.writer = writer;
        } else {
            if uses.len() >= MAX_OPEN {
                return None;
            }
            uses.push(PaidUse {
                command,
                wire: wire.to_vec(),
                fence,
                effect,
                writer,
            });
        }
        Some(PaidWriter {
            _alive: alive,
            repeated,
        })
    }

    pub(in crate::gameplay_transport) fn holds(&self, command: CommandRef) -> bool {
        self.0
            .lock()
            .is_ok_and(|uses| uses.iter().any(|open| open.command == command))
    }

    /// The effect of this use ran, or its item was not taken.
    pub(in crate::gameplay_transport) fn close(&self, command: CommandRef) {
        if let Ok(mut uses) = self.0.lock() {
            uses.retain(|open| open.command != command);
        }
    }

    /// The oldest uses that nobody waits for any more.
    pub(in crate::gameplay_transport) fn lost(&self, limit: usize) -> Vec<PaidUse> {
        self.0.lock().map_or_else(
            |_| Vec::new(),
            |uses| {
                uses.iter()
                    .filter(|open| open.writer.strong_count() == 0)
                    .take(limit)
                    .cloned()
                    .collect()
            },
        )
    }

    /// The uses of this session that nobody waits for any more.
    pub(in crate::gameplay_transport) fn lost_of(&self, session: GameSessionId) -> Vec<PaidUse> {
        let mut lost = self.lost(MAX_OPEN);
        lost.retain(|open| open.command.game_session_id() == session);
        lost
    }

    /// Whether a use of this session is still open.
    pub(in crate::gameplay_transport) fn owes(&self, session: GameSessionId) -> bool {
        self.0.lock().map_or(true, |uses| {
            uses.iter()
                .any(|open| open.command.game_session_id() == session)
        })
    }

    /// Whether this use is still open and no repeated command took it over meanwhile.
    pub(in crate::gameplay_transport) fn is_lost(&self, lost: &PaidUse) -> bool {
        self.0.lock().is_ok_and(|uses| {
            uses.iter().any(|open| {
                open.command == lost.command
                    && open.writer.strong_count() == 0
                    && Weak::ptr_eq(&open.writer, &lost.writer)
            })
        })
    }

    /// Ask for this use again after the others.
    pub(in crate::gameplay_transport) fn defer(&self, command: CommandRef) {
        if let Ok(mut uses) = self.0.lock()
            && let Some(index) = uses.iter().position(|open| open.command == command)
        {
            let open = uses.remove(index);
            uses.push(open);
        }
    }

    /// How many uses are still open.
    pub(in crate::gameplay_transport) fn len(&self) -> usize {
        self.0.lock().map_or(MAX_OPEN, |uses| uses.len())
    }

    /// The cannons with a load that is still open.
    pub(in crate::gameplay_transport) fn owed_cannons(&self) -> Vec<ExactActorRef> {
        self.0.lock().map_or_else(
            |_| Vec::new(),
            |uses| {
                uses.iter()
                    .filter_map(|open| match open.effect {
                        PaidEffect::Cannon(cannon) => Some(cannon),
                        PaidEffect::Fight => None,
                    })
                    .collect()
            },
        )
    }

    /// The other open loads of this cannon. Each keeps its place until it is settled.
    pub(in crate::gameplay_transport) fn cannon_loads(
        &self,
        cannon: ExactActorRef,
        except: CommandRef,
    ) -> usize {
        self.0.lock().map_or(MAX_OPEN, |uses| {
            uses.iter()
                .filter(|open| open.effect == PaidEffect::Cannon(cannon) && open.command != except)
                .count()
        })
    }
}

#[cfg(test)]
#[path = "paid_uses_tests.rs"]
mod tests;
