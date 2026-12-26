//! Core part of `gameplay_transport::vip_presence`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::vip_presence::VipPresenceRow;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::CharacterId;
use oteryn_protocol_oteryn::vip_presence as wire;
use oteryn_protocol_oteryn::vip_presence::PresenceBatch;
use oteryn_protocol_oteryn::vip_presence::PresenceEntry;
use oteryn_protocol_oteryn::vip_presence::Status;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

// Accepted VIP0 section 8.2 / VIP0-RL-09 and -16.
const RECONCILE: Duration = Duration::from_secs(60);

pub const CONFIRM: Duration = Duration::from_millis(wire::CONFIRMED_FOR_MS as u64);

pub struct Known {
    pub target: [u8; 16],
    pub visible: bool,
    value: PresenceEntry,
    // Track the initial or last announced session independently of
    // quiet updates to the displayed status.
    seen_session: Option<GameSessionId>,
}

pub struct Hint {
    pub online: bool,
    pub session: Option<GameSessionId>,
    expires: Instant,
}

pub struct Watcher {
    generation: u64,
    serial: u64,
    pub ready: bool,
    due: Instant,
    dirty: bool,
    known: BTreeMap<u64, Known>,
    hints: BTreeMap<[u8; 16], Hint>,
}

/// The existing Channel chat runtime owns this bounded index of its own sessions.
/// Each session holds at most 100 entries/hints; an unwatched target allocates nothing.
#[derive(Default)]
pub struct VipPresenceRuntime {
    sessions: Mutex<HashMap<GameSessionId, Watcher>>,
}

pub struct ReadPlan {
    generation: u64,
    serial: u64,
    hints: BTreeMap<[u8; 16], Hint>,
}

pub enum Refresh {
    Read(ReadPlan),
    Send(PresenceBatch),
}

impl VipPresenceRuntime {
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(&session);
        }
    }

    pub fn hint(&self, target: CharacterId, online: bool, session: Option<GameSessionId>) {
        let expires = Instant::now() + CONFIRM;
        if let Ok(mut sessions) = self.sessions.lock() {
            for watcher in sessions.values_mut() {
                if watcher.ready
                    && watcher
                        .known
                        .values()
                        .any(|entry| entry.target == *target.as_bytes())
                {
                    watcher.hints.insert(
                        *target.as_bytes(),
                        Hint {
                            online,
                            session,
                            expires,
                        },
                    );
                }
            }
        }
    }

    /// A local VIP list/consent write invalidates every local observer. Other nodes reconcile
    /// the same durable rows; in particular no ONLINE survives its ten-second confirmation.
    pub fn invalidate(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            for watcher in sessions.values_mut() {
                watcher.dirty = true;
            }
        }
    }

    pub fn begin(
        &self,
        session: GameSessionId,
        generation: u64,
        ready: bool,
        now: Instant,
    ) -> Option<Refresh> {
        let mut sessions = self.sessions.lock().ok()?;
        if sessions
            .get(&session)
            .is_some_and(|watcher| watcher.generation > generation)
        {
            return None;
        }
        if sessions
            .get(&session)
            .is_some_and(|watcher| watcher.generation != generation)
        {
            sessions.remove(&session);
        }
        let watcher = sessions.entry(session).or_insert_with(|| Watcher {
            generation,
            serial: 0,
            ready,
            due: now,
            dirty: true,
            known: BTreeMap::new(),
            hints: BTreeMap::new(),
        });
        if !ready {
            let changed = watcher.ready || watcher.dirty;
            watcher.ready = false;
            watcher.dirty = false;
            watcher.hints.clear();
            for known in watcher.known.values_mut() {
                known.visible = false;
            }
            return changed.then(|| Refresh::Send(unconfirm(watcher)));
        }
        if !watcher.ready {
            watcher.ready = true;
            watcher.dirty = true;
            // Missed transitions after LISTEN reconnect are correction, never login notices.
            watcher.hints.clear();
        }
        watcher.hints.retain(|_, hint| now < hint.expires);
        if !watcher.dirty && watcher.hints.is_empty() && now < watcher.due {
            return None;
        }
        watcher.serial = watcher.serial.checked_add(1)?;
        watcher.dirty = false;
        watcher.due = now + RECONCILE;
        Some(Refresh::Read(ReadPlan {
            generation,
            serial: watcher.serial,
            hints: std::mem::take(&mut watcher.hints),
        }))
    }

    pub fn complete(
        &self,
        session: GameSessionId,
        plan: ReadPlan,
        rows: Option<Vec<VipPresenceRow>>,
        now: Instant,
    ) -> Option<(PresenceBatch, Vec<u64>)> {
        let mut sessions = self.sessions.lock().ok()?;
        let watcher = sessions.get_mut(&session)?;
        if watcher.generation != plan.generation || watcher.serial != plan.serial || !watcher.ready
        {
            return None;
        }
        let Some(rows) = rows.filter(|rows| rows.len() <= wire::MAX_ENTRIES) else {
            watcher.due = now + CONFIRM;
            // A failed read only demotes the view. Keep a fresh-login hint
            // until it can be checked, unless a newer hint arrived meanwhile.
            for (target, hint) in plan.hints {
                if hint.session.is_some() && now < hint.expires {
                    watcher.hints.entry(target).or_insert(hint);
                }
            }
            return Some((unconfirm(watcher), Vec::new()));
        };
        let previous = std::mem::take(&mut watcher.known);
        let mut entries = Vec::with_capacity(rows.len());
        let mut channel_moves = Vec::new();
        for row in rows {
            let prior = previous
                .get(&row.entry)
                .filter(|entry| entry.target == *row.target.as_bytes());
            // VIP0 §8.2 requires authoritative confirmation of the hinted
            // transition. Capability 513 separately announces Channel changes.
            let moved = row.notify
                && row.visible
                && row.status == Status::Online
                && prior.is_some_and(|old| {
                    old.visible
                        && old.value.status == Status::Online
                        && matches!((old.value.channel, row.channel), (Some(a), Some(b)) if a != b)
                });
            let announced_transition = row.notify
                && row.visible
                && prior.is_some_and(|old| {
                    old.visible
                        && plan.hints.get(row.target.as_bytes()).is_some_and(|hint| {
                            if let Some(session) = hint.session {
                                return row.online_session == Some(session)
                                    && old.seen_session != Some(session)
                                    && now < hint.expires;
                            }
                            matches!(
                                (old.value.status, row.status, hint.online),
                                (Status::Offline, Status::Online, true)
                                    | (Status::Online, Status::Offline, false)
                            )
                        })
                });
            if moved && !announced_transition {
                channel_moves.push(row.entry);
            }
            let seen_session = if announced_transition
                || moved
                || !row.notify
                || !row.visible
                || prior.is_none_or(|old| !old.visible)
            {
                row.online_session
            } else {
                prior.and_then(|old| old.seen_session)
            };
            let announce = moved || announced_transition;
            let value = PresenceEntry {
                channel: row.channel.filter(|_| row.status == Status::Online),
                entry: row.entry,
                name: row.name,
                status: row.status,
                announce,
                confirmed_for_ms: if row.status == Status::Online {
                    wire::CONFIRMED_FOR_MS
                } else {
                    0
                },
            };
            watcher.known.insert(
                row.entry,
                Known {
                    target: *row.target.as_bytes(),
                    visible: row.visible,
                    value: value.clone(),
                    seen_session,
                },
            );
            entries.push(value);
        }
        watcher.due = now
            + if entries.iter().any(|entry| entry.status == Status::Online) {
                CONFIRM
            } else {
                RECONCILE
            };
        Some((PresenceBatch { entries }, channel_moves))
    }
}

fn unconfirm(watcher: &mut Watcher) -> PresenceBatch {
    let entries = watcher
        .known
        .values_mut()
        .map(|known| {
            if known.value.status == Status::Online {
                known.value.status = Status::Unconfirmed;
                known.value.channel = None;
            }
            known.value.announce = false;
            known.value.confirmed_for_ms = 0;
            known.value.clone()
        })
        .collect();
    PresenceBatch { entries }
}
