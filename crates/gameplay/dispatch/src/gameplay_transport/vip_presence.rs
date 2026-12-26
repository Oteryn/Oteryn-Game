//! S04a presence: World hints are advisory; only current fenced SQL truth is disclosed.
use super::chat_intent::host::AdmittedSession;
use super::chat_intent::host::ComposedFreshAdmission;
use crate::chat::{ChatText, relay::RelayDestination};
use crate::domain::character_name::CharacterName;
use crate::durability::vip_presence::VipPresenceRow;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::CharacterId;
use oteryn_protocol_oteryn::vip_presence::{self as wire, PresenceBatch, PresenceEntry, Status};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

// Accepted VIP0 section 8.2 / VIP0-RL-09 and -16.
const RECONCILE: Duration = Duration::from_secs(60);
// Leave time for several 250 ms refresh ticks and the authoritative SQL read.
const RENEWAL_LEAD: Duration = Duration::from_secs(1);
const CONFIRM: Duration = Duration::from_millis(wire::CONFIRMED_FOR_MS as u64);

struct Known {
    target: [u8; 16],
    visible: bool,
    value: PresenceEntry,
    // Track the initial or last announced session independently of
    // quiet updates to the displayed status.
    seen_session: Option<GameSessionId>,
}

struct Hint {
    online: bool,
    session: Option<GameSessionId>,
    expires: Instant,
}

struct Watcher {
    generation: u64,
    serial: u64,
    ready: bool,
    due: Instant,
    dirty: bool,
    known: BTreeMap<u64, Known>,
    hints: BTreeMap<[u8; 16], Hint>,
}

/// The existing Channel chat runtime owns this bounded index of its own sessions.
/// Each session holds at most 100 entries/hints; an unwatched target allocates nothing.
#[derive(Default)]
pub(super) struct VipPresenceRuntime {
    sessions: Mutex<HashMap<GameSessionId, Watcher>>,
}

struct ReadPlan {
    generation: u64,
    serial: u64,
    hints: BTreeMap<[u8; 16], Hint>,
}

enum Refresh {
    Read(ReadPlan),
    Send(PresenceBatch),
}

impl VipPresenceRuntime {
    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(&session);
        }
    }

    pub(super) fn hint(&self, target: CharacterId, online: bool, session: Option<GameSessionId>) {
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
    pub(super) fn invalidate(&self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            for watcher in sessions.values_mut() {
                watcher.dirty = true;
            }
        }
    }

    fn begin(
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

    fn complete(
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

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Called after committed login/terminal logout, including sessions without CHAT.
    /// The caller supplies the CharacterId from the admission or canonical terminal row.
    /// A login carries the committed session for the watcher’s authoritative recheck.
    pub(super) async fn vip_presence_publish_target(
        &self,
        target: CharacterId,
        online_session: Option<GameSessionId>,
    ) {
        let Some(relay) = self.states.chat.relay() else {
            return;
        };
        let evidence = online_session
            .map(|session| super::chat_intent::host::canonical_uuid(session.as_bytes()));
        let (Ok(name), Ok(text)) = (
            CharacterName::parse("Game"),
            ChatText::parse(evidence.as_deref().unwrap_or("presence")),
        ) else {
            return;
        };
        // No durable gameplay result depends on a best-effort relay send; the existing relay
        // bound and replay window apply and the indexed correction read recovers lost hints.
        let _ = relay
            .send(
                RelayDestination::Presence {
                    target,
                    online: online_session.is_some(),
                },
                name,
                text,
            )
            .await;
    }

    pub(super) async fn refresh_vip_presence(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        let selected = admitted.continuity.selected_capabilities;
        if !selected.contains(wire::CAPABILITY_VIP_PRESENCE_V1)
            || !selected.contains(oteryn_protocol_oteryn::vip::CAPABILITY_VIP_V1)
            || !selected.contains(oteryn_protocol_oteryn::chat::CAPABILITY_CHAT_V1)
        {
            return None;
        }
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return None;
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || fence.runtime_scope
                != crate::foundation::RuntimeScopeRefV1::channel(
                    admitted.world_id,
                    admitted.channel_id,
                )
            || self
                .runtime
                .lock()
                .await
                .player_control_facts(actor, admitted.game_session_id)
                .is_err()
        {
            return None;
        }
        let ready = self
            .states
            .chat
            .relay()
            .is_some_and(super::chat_relay::ChatRelay::is_ready);
        let social =
            selected.contains(oteryn_protocol_oteryn::channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1);
        let refresh = self.states.chat.vip.begin(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
            ready,
            Instant::now() + RENEWAL_LEAD,
        )?;
        let (batch, channel_moves) = match refresh {
            Refresh::Send(batch) => (batch, Vec::new()),
            Refresh::Read(plan) => {
                let rows = self
                    .root
                    .read_current_vip_presence(self.character, self.holder, fence)
                    .await
                    .ok();
                // A listener lost during the database read grants no ONLINE confirmation.
                let rows = self
                    .states
                    .chat
                    .relay()
                    .is_some_and(super::chat_relay::ChatRelay::is_ready)
                    .then_some(rows)
                    .flatten();
                // chsw: the target's Channel is negotiated by capability 513.
                let rows = rows.map(|mut rows| {
                    if !social {
                        rows.iter_mut().for_each(|row| row.channel = None);
                    }
                    rows
                });
                self.states.chat.vip.complete(
                    admitted.game_session_id,
                    plan,
                    rows,
                    Instant::now(),
                )?
            }
        };
        // Social Channel clients render the announcement bit as their own notice.
        for entry in batch
            .entries
            .iter()
            .filter(|entry| !social && entry.announce && !channel_moves.contains(&entry.entry))
        {
            let verb = if entry.status == Status::Online {
                "in"
            } else {
                "out"
            };
            self.states.chat.push_party_spell_feedback(
                admitted.game_session_id,
                &format!("{} has logged {verb}.", entry.name),
            );
        }
        wire::encode(&batch).ok()
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "vip_presence_tests.rs"]
mod tests;
