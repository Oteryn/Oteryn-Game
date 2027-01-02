//! Core part of `gameplay_transport::gameplay_idle_presence`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use super::connection::AdmittedSession;
use super::connection::GameplayIdleState;
use crate::durability::raid_schedule::MAX_RAID_ACTIVITY_PLAYERS;
use crate::durability::raid_schedule::RaidActivityPlayer;
use crate::durability::raid_schedule::RaidActivitySnapshot;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use oteryn_gameplay_encounter_rules::raid::CHECK_INTERVAL_MS;
use oteryn_gameplay_encounter_rules::raid::LUA_RAID_ACTIVE_IDLE_MS;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::time::Instant;

#[derive(Clone, Copy)]
pub struct Observation {
    actor: ExactActorRef,
    connection_generation: u64,
    idle: GameplayIdleState,
}

#[derive(Clone)]
pub struct Publication {
    pub reset_epoch: u64,
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    window: i64,
    expected: usize,
    sources: Vec<(GameSessionId, ExactActorRef, Option<Instant>)>,
}

impl Publication {
    /// The stored report gives every raid check of its window the same answer as `current`.
    fn still_answers(&self, current: &Self, now: Instant, now_ms: i64) -> bool {
        self.reset_epoch == current.reset_epoch
            && self.scope == current.scope
            && self.generation == current.generation
            && self.window == current.window
            && self.expected == current.expected
            && self.sources.len() == current.sources.len()
            && self
                .sources
                .iter()
                .zip(&current.sources)
                .all(|(stored, seen)| {
                    stored.0 == seen.0
                        && stored.1 == seen.1
                        && activity_is_covered(stored.2, seen.2, now, now_ms)
                })
    }
}

/// A later action of a player who already counts as active until the next check window changes
/// no answer, so it needs no write. Every command would otherwise store the whole report again.
pub fn activity_is_covered(
    stored: Option<Instant>,
    seen: Option<Instant>,
    now: Instant,
    now_ms: i64,
) -> bool {
    match (stored, seen) {
        (Some(stored), Some(seen)) if stored < seen => {
            let next_window = (now_ms / CHECK_INTERVAL_MS + 1).saturating_mul(CHECK_INTERVAL_MS);
            matches!(active_until(stored, now, now_ms), Ok(Some(until)) if until > next_window)
        }
        (stored, seen) => stored == seen,
    }
}

pub struct PendingPublication {
    pub publication: Publication,
    pub players: Option<Vec<RaidActivityPlayer>>,
}

#[derive(Default)]
pub struct Presence {
    sessions: HashMap<GameSessionId, Observation>,
    published: Option<Publication>,
}

#[derive(Default)]
pub struct GameplayIdlePresence {
    inner: Mutex<Presence>,
}

impl GameplayIdlePresence {
    pub fn observe(&self, admitted: AdmittedSession) {
        let Some(actor) = admitted.runtime_actor else {
            return;
        };
        let Ok(mut presence) = self.inner.lock() else {
            return;
        };
        match presence.sessions.get(&admitted.game_session_id) {
            Some(previous)
                if previous.connection_generation > admitted.continuity.connection_generation =>
            {
                return;
            }
            // The complete census below refuses a partial projection.
            None if presence.sessions.len() >= MAX_RAID_ACTIVITY_PLAYERS => return,
            _ => {}
        }
        presence.sessions.insert(
            admitted.game_session_id,
            Observation {
                actor,
                connection_generation: admitted.continuity.connection_generation,
                idle: admitted.continuity.gameplay_idle,
            },
        );
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut presence) = self.inner.lock() {
            presence.sessions.remove(&session);
        }
    }

    /// Same-process House handoff recovery may carry the original idle owner
    /// state only for the exact retained physical actor and GameSession.
    pub fn retained_idle(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> Option<GameplayIdleState> {
        let presence = self.inner.lock().ok()?;
        let retained = presence.sessions.get(&session)?;
        (retained.actor == actor).then_some(retained.idle)
    }

    pub fn pending(
        &self,
        runtime: &ChannelRuntimeV1,
        reset_epoch: u64,
        now: Instant,
        now_ms: i64,
    ) -> Result<Option<PendingPublication>, ()> {
        let expected = runtime.current_player_session_count().map_err(|_| ())?;
        if expected > MAX_RAID_ACTIVITY_PLAYERS || now_ms < 0 {
            return Err(());
        }
        let presence = self.inner.lock().map_err(|_| ())?;
        let mut sources = Vec::with_capacity(expected);
        for (&session, observation) in &presence.sessions {
            // Physical grace actors remain players. A removed/rebound slot is
            // not counted just because a connection's final copy still exists.
            if runtime
                .player_control_facts(observation.actor, session)
                .is_ok()
                || runtime
                    .house_actor_state(observation.actor, session)
                    .is_ok()
            {
                sources.push((session, observation.actor, observation.idle.last_activity()));
            }
        }
        sources.sort_unstable_by_key(|(session, _, _)| *session.as_bytes());
        let publication = Publication {
            reset_epoch,
            scope: runtime.binding().runtime_scope(),
            generation: runtime.binding().scope_generation(),
            window: now_ms / CHECK_INTERVAL_MS,
            expected,
            sources,
        };
        if presence
            .published
            .as_ref()
            .is_some_and(|published| published.still_answers(&publication, now, now_ms))
        {
            return Ok(None);
        }
        if publication.sources.len() != expected
            || publication
                .sources
                .iter()
                .any(|(_, _, since)| since.is_none())
        {
            // Replace a previously complete report with unknown immediately;
            // leaving the old row usable would invent facts about a new actor.
            return Ok(Some(PendingPublication {
                publication,
                players: None,
            }));
        }
        let mut players = Vec::new();
        for &(session, _, since) in &publication.sources {
            if let Some(active_until_ms) = active_until(since.ok_or(())?, now, now_ms)? {
                players.push(RaidActivityPlayer {
                    session,
                    active_until_ms,
                });
            }
        }
        Ok(Some(PendingPublication {
            publication,
            players: Some(players),
        }))
    }

    pub fn acknowledge(&self, publication: Publication) -> Result<(), ()> {
        self.inner.lock().map_err(|_| ())?.published = Some(publication);
        Ok(())
    }
}

pub fn active_until(since: Instant, now: Instant, now_ms: i64) -> Result<Option<i64>, ()> {
    let elapsed = now.saturating_duration_since(since).as_millis();
    if elapsed >= u128::from(LUA_RAID_ACTIVE_IDLE_MS) {
        return Ok(None);
    }
    let remaining = u128::from(LUA_RAID_ACTIVE_IDLE_MS) - elapsed;
    Ok(Some(
        now_ms
            .checked_add(i64::try_from(remaining).map_err(|_| ())?)
            .ok_or(())?,
    ))
}

impl AdmissionOwners<'_, '_, '_> {
    /// Publish only a changed source/roster or the next source check window.
    /// SQL proves the node, physical scope generation and active World reset again.
    pub async fn publish_raid_activity(&self, now_ms: i64) -> Result<(), ()> {
        let pending = {
            let runtime = self.runtime.lock().await;
            if runtime.binding().world_id() != self.world_id {
                return Err(());
            }
            self.states.gameplay_idle_presence.pending(
                &runtime,
                self.reset_epoch,
                Instant::now(),
                now_ms,
            )?
        };
        let Some(PendingPublication {
            publication,
            players,
        }) = pending
        else {
            return Ok(());
        };
        let snapshot = RaidActivitySnapshot {
            world: self.world_id,
            scope: publication.scope,
            generation: publication.generation,
            reset_epoch: self.reset_epoch,
            observed_at_ms: now_ms,
            players,
        };
        if !self
            .root
            .publish_raid_activity_snapshot(self.holder, snapshot)
            .await
            .map_err(|_| ())?
        {
            return Err(());
        }
        self.states.gameplay_idle_presence.acknowledge(publication)
    }
}
