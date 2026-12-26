//! Core part of `gameplay_transport::monster_profile_cycle::rotten_area`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::rotten_area::PreparedRottenAreaRead;
use crate::durability::quest_state::rotten_area::QualifiedRottenAreaTarget;
use crate::durability::quest_state::rotten_area::QualifiedRottenAreaThink;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_gameplay_encounters::bosses::rotten_blood::area_icons;
use oteryn_gameplay_encounters::bosses::rotten_blood::area_icons::RottenAreaEffect;
use oteryn_gameplay_encounters::bosses::rotten_blood::area_icons::RottenAreaIconOwner;
use oteryn_gameplay_entities::carrier::rotten_blood::RottenBloodIconSource;
use oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::SourceActorReservation;
use oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::SourceActorReservationProof;
use oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::source_reservation_seal;
use sha2::Digest;
use sha2::Sha256;
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct Alias {
    login: [u8; 32],
    pub value: u64,
    pub touched: u64,
    touched_us: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CacheData {
    pub owner: RottenAreaIconOwner,
    pub aliases: Vec<Alias>,
    next_alias: u64,
}

impl CacheData {
    pub fn empty(&self) -> bool {
        self.aliases.is_empty()
    }
    pub fn gc(&mut self, now_us: u64) {
        self.aliases.retain(|alias| {
            now_us.saturating_sub(alias.touched_us) < area_icons::PARTY_CACHE_SECONDS * 1_000_000
        });
        let identities = self
            .aliases
            .iter()
            .map(|alias| alias.value)
            .collect::<Vec<_>>();
        self.owner.retain_cached_identities(&identities);
    }
    pub fn alias(&mut self, login: [u8; 32], now: u64, now_us: u64) -> Option<u64> {
        if login == [0; 32] {
            return None;
        }
        if let Some(alias) = self.aliases.iter_mut().find(|a| a.login == login) {
            alias.touched = now;
            alias.touched_us = now_us;
            return Some(alias.value);
        }
        let value = self.next_alias.checked_add(1)?;
        self.aliases.try_reserve(1).ok()?;
        self.aliases.push(Alias {
            login,
            value,
            touched: now,
            touched_us: now_us,
        });
        self.next_alias = value;
        Some(value)
    }
}

/// Pure source weak caches and one continuation claim, never icon/KV state.
#[derive(Debug, Default)]
pub struct SharedCache {
    pub data: CacheData,
    pub busy: Option<[u8; 16]>,
    pub version: u64,
}

#[derive(Debug, Clone)]
pub struct CohortProof {
    pub targets: Vec<QualifiedRottenAreaTarget>,
    affected: Vec<ExactActorRef>,
    pub event: [u8; 16],
    pub binding: [u8; 32],
}

impl CohortProof {
    pub fn new(targets: Vec<QualifiedRottenAreaTarget>) -> Option<Self> {
        let first = targets.first()?;
        let parent = *first.affected_actors().first()?;
        let event = first.event_identity();
        let mut affected = Vec::new();
        affected
            .try_reserve_exact(targets.len().checked_add(1)?)
            .ok()?;
        affected.push(parent);
        let mut hash = Sha256::new();
        hash.update(b"oteryn:rotten-area-native-cohort:v1");
        for target in &targets {
            if target.affected_actors() != [parent] || affected.contains(&target.actor()) {
                return None;
            }
            affected.push(target.actor());
            hash.update(target.event_identity());
            hash.update(target.source_binding_digest());
        }
        Some(Self {
            targets,
            affected,
            event,
            binding: hash.finalize().into(),
        })
    }
}

impl source_reservation_seal::Sealed for CohortProof {}

impl SourceActorReservationProof for CohortProof {
    fn owner(&self) -> (ExactActorRef, GameSessionId) {
        (self.targets[0].actor(), self.targets[0].session())
    }
    fn event_identity(&self) -> [u8; 16] {
        self.event
    }
    fn source_binding_digest(&self) -> [u8; 32] {
        self.binding
    }
    fn affected_actors(&self) -> &[ExactActorRef] {
        &self.affected
    }
    fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.targets.iter().all(|t| t.current_for(runtime))
    }
}

#[derive(Debug, Clone)]
pub struct Job {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterGameplayFence,
    pub input: QualifiedRottenAreaThink,
}

#[derive(Debug, Clone, Copy)]
pub struct Effect {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub value: RottenAreaEffect,
}

#[derive(Debug)]
pub struct Pending {
    pub proof: CohortProof,
    pub reservation: Option<SourceActorReservation>,
    pub icon: Arc<RottenBloodIconSource>,
    pub cache: Arc<Mutex<SharedCache>>,
    pub version: u64,
    pub data: CacheData,
    pub jobs: Vec<Job>,
    pub effects: Vec<Effect>,
    pub job_cursor: usize,
    pub effect_cursor: usize,
    pub read: bool,
    pub read_plan: PreparedRottenAreaRead,
    pub scope: crate::foundation::RuntimeScopeRefV1,
    pub generation: u64,
    pub now_us: u64,
}

#[derive(Debug, Default)]
pub struct AreaState {
    pub pending: Option<Pending>,
    pub completed: Vec<(ExactActorRef, u64)>,
}

impl AreaState {
    pub fn complete(&mut self, actor: ExactActorRef, sequence: u64) {
        self.completed.retain(|(old, _)| *old != actor);
        self.completed.push((actor, sequence));
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn pending_for(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.pending.as_ref().is_some_and(|p| {
            p.proof
                .targets
                .iter()
                .any(|t| t.actor() == actor && t.session() == session)
        })
    }
}

pub type CacheKey = ([u8; 16], [u8; 32], u64);
