//! Core part of `gameplay_transport::quest_callbacks::personal_encounter`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use std::sync::Mutex;

pub type Scope = (RuntimeScopeRefV1, ScopeOwnershipGeneration);

pub fn scope(runtime: &ChannelRuntimeV1) -> Scope {
    (
        runtime.binding().runtime_scope(),
        runtime.binding().scope_generation(),
    )
}

/// Volatile Channel-owned encounter credit. A window is shared by everyone
/// using the exit and never consumed by the first player through.
#[derive(Debug, Default)]
pub struct CombatGates(pub Mutex<CombatGateState>);

#[derive(Debug, Default)]
pub struct CombatGateState {
    pub scope: Option<Scope>,
    gates: std::collections::BTreeMap<&'static str, Defeats>,
}

#[derive(Debug, Default)]
pub struct Defeats {
    members: u8,
    opened_until_ms: u64,
}

impl Defeats {
    pub fn credit(&mut self, member: usize, count: usize, now_ms: u64, window_ms: u32) {
        if self.is_open(now_ms) {
            return;
        }
        self.members |= 1 << member;
        if self.members.count_ones() as usize == count {
            self.opened_until_ms = now_ms.saturating_add(u64::from(window_ms));
            self.members = 0;
        }
    }

    pub fn is_open(&self, now_ms: u64) -> bool {
        now_ms < self.opened_until_ms
    }
}

impl CombatGates {
    pub fn record(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        creature: &str,
        now_ms: u64,
    ) {
        if runtime.owner_fence().is_err() {
            return;
        }
        let Some(spawn) = runtime.creature_death_spawn_cell(actor).and_then(native) else {
            return;
        };
        let Ok(mut state) = self.0.lock() else {
            return;
        };
        let current = scope(runtime);
        if state.scope != Some(current) {
            state.scope = Some(current);
            state.gates.clear();
        }
        for (key, gate) in world_callbacks::combat_gates() {
            if let Some(member) = gate
                .members
                .iter()
                .position(|member| member.creature == creature && tile(member.spawn) == spawn)
            {
                state.gates.entry(key).or_default().credit(
                    member,
                    gate.members.len(),
                    now_ms,
                    gate.window_ms,
                );
            }
        }
    }

    pub fn allows(&self, runtime: &ChannelRuntimeV1, callback: &Callback, now_ms: u64) -> bool {
        if callback.effects.combat_gate.is_none() {
            return true;
        }
        runtime.owner_fence().is_ok()
            && self.0.lock().is_ok_and(|state| {
                state.scope == Some(scope(runtime))
                    && state
                        .gates
                        .get(callback.key.as_str())
                        .is_some_and(|gate| gate.is_open(now_ms))
            })
    }
}

pub const MAX_PERSONAL_ENCOUNTERS: usize = 64;
// Match the phased roster accepted by the callback validator and stage_quest_entry.
const MAX_PERSONAL_ENCOUNTER_ACTORS: usize = 16;

#[derive(Clone, PartialEq, Eq)]
pub struct Origin {
    pub character: [u8; 16],
    pub cause: QuestCause,
    definition: [u8; 32],
    pub quest: String,
    pub revision: u64,
}

impl Origin {
    pub fn new(
        character: [u8; 16],
        cause: QuestCause,
        definition: [u8; 32],
        quest: &str,
        revision: u64,
    ) -> Self {
        Self {
            character,
            cause,
            definition,
            quest: quest.into(),
            revision,
        }
    }
}

pub struct Cohort {
    scope: Scope,
    pub callback: String,
    pub origin: Origin,
    pub preparing: bool,
    pub actors: Vec<ExactActorRef>,
}

#[derive(Default)]
pub struct Cohorts(Mutex<Vec<Cohort>>);

impl Cohorts {
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_for_test(&self) -> Result<(), &'static str> {
        self.0.lock().map_err(|_| "encounter cohorts")?.clear();
        Ok(())
    }

    /// Completion retires only the original character/session's eligible projections.
    pub fn complete(
        &self,
        runtime: &mut ChannelRuntimeV1,
        character: &[u8; 16],
        session: GameSessionId,
        quest: &str,
        observed_revision: u64,
    ) -> Result<usize, UseDisposition> {
        if runtime.owner_fence().is_err() {
            return Err(UseDisposition::Rejected);
        }
        let current_scope = scope(runtime);
        let matches = |cohort: &Cohort| {
            cohort.scope == current_scope
                && &cohort.origin.character == character
                && cohort.origin.quest == quest
                && cohort.origin.revision <= observed_revision
                && matches!(cohort.origin.cause, QuestCause::Use(command) | QuestCause::Step(command)
                    if command.game_session_id() == session)
        };
        let mut cohorts = self.0.lock().map_err(|_| UseDisposition::Rejected)?;
        if cohorts
            .iter()
            .any(|cohort| matches(cohort) && cohort.preparing)
        {
            return Err(UseDisposition::Occupied);
        }
        let mut removed = 0;
        let mut index = 0;
        while index < cohorts.len() {
            if !matches(&cohorts[index]) {
                index += 1;
                continue;
            }
            for actor in cohorts[index].actors.iter().copied() {
                if runtime.contains_live_creature(actor) {
                    runtime
                        .remove_encounter_actor(actor)
                        .map_err(|_| UseDisposition::Rejected)?;
                    removed += 1;
                }
            }
            cohorts.swap_remove(index);
        }
        Ok(removed)
    }

    pub fn one_owned_live_creature(
        &self,
        runtime: &ChannelRuntimeV1,
        character: [u8; 16],
        session: GameSessionId,
        callback: &str,
        qualifies: impl Fn(ExactActorRef) -> bool,
    ) -> Option<ExactActorRef> {
        let current_scope = scope(runtime);
        let cohorts = self.0.lock().ok()?;
        let cohort = cohorts.iter().find(|cohort| {
            cohort.scope == current_scope
                && cohort.origin.character == character
                && cohort.callback == callback
                && !cohort.preparing
                && matches!(cohort.origin.cause, QuestCause::Use(command) | QuestCause::Step(command)
                    if command.game_session_id() == session)
        })?;
        let mut actors = cohort
            .actors
            .iter()
            .copied()
            .filter(|actor| qualifies(*actor));
        let actor = actors.next()?;
        actors.next().is_none().then_some(actor)
    }

    /// Reserve before the durable write. This is projection bookkeeping, never mutation authority.
    pub fn reserve<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
        callback: &str,
        origin: Origin,
    ) -> Result<Reservation<'a>, UseDisposition> {
        let scope = scope(runtime);
        let mut cohorts = self.0.lock().map_err(|_| UseDisposition::Rejected)?;
        cohorts.retain(|cohort| {
            cohort.scope.0 != scope.0
                || (cohort.scope.1 == scope.1
                    && (cohort.preparing
                        || cohort.actors.iter().any(|actor| {
                            runtime.contains_live_creature(*actor)
                                || (VampireCoffinKind::for_callback(&cohort.callback).is_some()
                                    && runtime.corpse_projection_pinned(*actor))
                        })))
        });
        if cohorts
            .iter()
            .any(|cohort| cohort.scope == scope && cohort.callback == callback)
        {
            return Err(UseDisposition::Occupied);
        }
        if cohorts.len() >= MAX_PERSONAL_ENCOUNTERS {
            return Err(UseDisposition::Exhausted);
        }
        cohorts
            .try_reserve(1)
            .map_err(|_| UseDisposition::Exhausted)?;
        cohorts.push(Cohort {
            scope,
            callback: callback.into(),
            origin: origin.clone(),
            preparing: true,
            actors: Vec::new(),
        });
        Ok(Reservation {
            pool: self,
            scope,
            callback: callback.into(),
            origin,
            published: false,
        })
    }
}

pub struct Reservation<'a> {
    pub pool: &'a Cohorts,
    scope: Scope,
    pub callback: String,
    pub origin: Origin,
    pub published: bool,
}

impl Reservation<'_> {
    /// Called only after the fenced Quest receipt and atomic carrier/map publication succeeded.
    pub fn publish(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actors: Vec<ExactActorRef>,
    ) -> Result<(), UseDisposition> {
        if self.scope != scope(runtime)
            || actors.is_empty()
            || actors.len() > MAX_PERSONAL_ENCOUNTER_ACTORS
            || actors.iter().enumerate().any(|(index, actor)| {
                !runtime.contains_live_creature(*actor) || actors[..index].contains(actor)
            })
        {
            return Err(UseDisposition::Rejected);
        }
        let mut cohorts = self.pool.0.lock().map_err(|_| UseDisposition::Rejected)?;
        let cohort = cohorts
            .iter_mut()
            .find(|cohort| {
                cohort.scope == self.scope
                    && cohort.callback == self.callback
                    && cohort.origin == self.origin
                    && cohort.preparing
            })
            .ok_or(UseDisposition::Rejected)?;
        cohort.actors = actors;
        cohort.preparing = false;
        self.published = true;
        Ok(())
    }

    /// The staged carrier already proved the roster while the Channel owner was
    /// exclusively borrowed. Nothing can retire this reservation until publication.
    pub fn publish_staged(&mut self, runtime: &ChannelRuntimeV1, actors: Vec<ExactActorRef>) {
        let mut cohorts = self
            .pool
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cohort) = cohorts.iter_mut().find(|cohort| {
            cohort.scope == scope(runtime)
                && cohort.callback == self.callback
                && cohort.origin == self.origin
                && cohort.preparing
        }) {
            cohort.actors = actors;
            cohort.preparing = false;
            self.published = true;
        }
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if !self.published
            && let Ok(mut cohorts) = self.pool.0.lock()
        {
            cohorts.retain(|cohort| {
                !(cohort.scope == self.scope
                    && cohort.callback == self.callback
                    && cohort.origin == self.origin
                    && cohort.preparing)
            });
        }
    }
}

#[cfg(test)]
mod roster_tests;
