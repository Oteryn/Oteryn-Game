//! Core part of `gameplay_transport::quest_callbacks::timed_encounter`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod shared_trial;

use super::*;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use crate::map::view::MapFacts;
use std::collections::VecDeque;
use world_callbacks::EncounterMonster;

pub struct TimedEncounter {
    pub callback: Callback,
    pub key: u64,
    pub revision: u64,
    pub content: [u8; 32],
    pub map: [u8; 32],
    pub scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    pub participant: Option<(ExactActorRef, GameSessionId)>,
    pub group: Option<Vec<(ExactActorRef, GameSessionId)>>,
    pub reset_at: u64,
    pub offering_count: Option<u16>,
    pub despawn_at: Option<u64>,
    pub spawned: Vec<ExactActorRef>,
    pub latch: Option<super::shared_latch::LatchRun>,
    pub merchant_loot: Option<Vec<(TilePos, u64)>>,
    pub ritual_waves: VecDeque<(u64, Vec<EncounterMonster>)>,
}

impl TimedEncounter {
    pub fn for_annihilator(
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        participants: &[(ExactActorRef, GameSessionId)],
        now: u64,
    ) -> Option<Self> {
        let reset_at = now.checked_add(super::annihilator::transfer_after_us())?;
        Some(Self {
            callback: callback.clone(),
            key,
            revision: revision.checked_add(1)?,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            group: Some(participants.to_vec()),
            reset_at,
            offering_count: None,
            despawn_at: None,
            ritual_waves: VecDeque::new(),
            spawned: Vec::new(),
            latch: None,
            merchant_loot: None,
        })
    }

    pub fn encounter(&self) -> Option<&world_callbacks::Encounter> {
        self.callback.effects.encounter.as_ref()
    }

    pub fn group_contains(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.group
            .as_ref()
            .is_some_and(|group| group.contains(&(actor, session)))
    }

    pub fn source_key(&self) -> u64 {
        self.key
    }

    pub fn reset_at(&self) -> u64 {
        self.reset_at
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the committed room and its owner fences"
    )]
    pub fn solo_room(
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        participant: (ExactActorRef, GameSessionId),
        due: u64,
        spawned: Vec<ExactActorRef>,
    ) -> Self {
        Self {
            callback: callback.clone(),
            key,
            revision,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: Some(participant),
            group: None,
            reset_at: due,
            offering_count: None,
            despawn_at: None,
            spawned,
            latch: None,
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        }
    }

    pub fn for_latch(
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        callback: &Callback,
        source: (u64, u64),
        spawned: Vec<ExactActorRef>,
        reset_at: u64,
        latch: super::shared_latch::LatchRun,
    ) -> Self {
        Self {
            callback: callback.clone(),
            key: source.0,
            revision: source.1,
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
            scope: runtime.encounter_owner_scope(),
            participant: None,
            group: None,
            reset_at,
            offering_count: None,
            despawn_at: None,
            spawned,
            latch: Some(latch),
            merchant_loot: None,
            ritual_waves: VecDeque::new(),
        }
    }

    pub fn holds_source_key(&self, key: u64) -> bool {
        (self.key == key
            && self.merchant_loot.is_none()
            && self.callback.effects.transient_spawn.is_none())
            || self
                .latch
                .as_ref()
                .is_some_and(|run| run.switches.iter().any(|(_, switch, _)| *switch == key))
    }

    pub fn owns_lured_damselfly(
        &self,
        runtime: &ChannelRuntimeV1,
        entrant: (ExactActorRef, GameSessionId),
        creature: ExactActorRef,
        now: u64,
    ) -> bool {
        oteryn_gameplay_quests::quest::world_callbacks::personal_trial::damselfly_lure(
            &self.callback,
        ) && self.scope == runtime.encounter_owner_scope()
            && self.participant == Some(entrant)
            && now < self.reset_at
            && self.spawned.contains(&creature)
    }

    pub fn overlaps_merchant_wave(&self, callback: &Callback) -> bool {
        if !self.callback.starts_merchant_wave()
            || !callback.starts_merchant_wave()
            || self.merchant_loot.is_some()
        {
            return false;
        }
        callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|room| self.overlaps_room(room))
    }

    pub fn overlaps_solo_room(&self, room: &world_callbacks::Encounter) -> bool {
        self.callback
            .effects
            .encounter
            .as_ref()
            .and_then(|active| active.timing)
            .is_some_and(|timing| timing.eject_to.is_some())
            && self.overlaps_room(room)
    }

    fn overlaps_room(&self, requested: &world_callbacks::Encounter) -> bool {
        self.callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|active| {
                active.room_min.floor == requested.room_min.floor
                    && active.room_min.x <= requested.room_max.x
                    && requested.room_min.x <= active.room_max.x
                    && active.room_min.y <= requested.room_max.y
                    && requested.room_min.y <= active.room_max.y
            })
    }

    pub fn contains_participant(
        &self,
        runtime: &ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        now: u64,
    ) -> bool {
        let participant = if self.group.is_some() {
            self.group_contains(actor, session)
        } else {
            now < self.reset_at
                && self
                    .participant
                    .is_none_or(|participant| participant == (actor, session))
        };
        self.callback.shared_encounter_offering().is_none()
            && participant
            && self.scope == runtime.encounter_owner_scope()
            && self.content == runtime.content_pin().server_artifact_digest()
            && self.map == map.overlay.base().digest()
            && self.revision == map.facts.object_revision(self.key)
            && self
                .encounter()
                .is_some_and(|room| super::encounter::room_contains(room, position))
    }

    pub fn latch_due_us(&self) -> Option<u64> {
        self.latch
            .as_ref()
            .map(|latch| latch.warning.unwrap_or(self.reset_at))
    }

    /// Count one committed shared offering. The threshold arms the spawn and
    /// returns its deadline for the owner scheduler.
    pub fn contribute(&mut self, now: u64) -> Option<u64> {
        let (count, timing) = self.offering_count.as_mut().zip(
            self.callback
                .effects
                .encounter
                .as_ref()
                .and_then(|encounter| encounter.timing),
        )?;
        let rule = timing.shared_offerings?;
        *count += 1;
        if *count != rule.threshold {
            return None;
        }
        self.offering_count = None;
        let spawn_at = now.saturating_add(u64::from(timing.spawn_after_ms) * 1_000);
        self.despawn_at = Some(spawn_at.saturating_add(u64::from(rule.despawn_after_ms) * 1_000));
        self.reset_at = now.saturating_add(u64::from(timing.reset_after_ms) * 1_000);
        Some(spawn_at)
    }
}
