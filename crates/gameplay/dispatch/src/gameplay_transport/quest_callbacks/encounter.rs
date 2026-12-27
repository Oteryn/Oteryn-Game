//! Source parties are the players standing on the exact staging tiles, not a social-party id.
use super::*;
#[cfg(test)]
use crate::content::{CollisionClass, LogicalCell};
use crate::map::{facts::QuestCallbackProjection, view::EntryFacts};
use oteryn_gameplay_quests::quest::world_callbacks::ActorRelativeSpawn;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::EncounterVisits;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::{
    EncounterVisit, ReturningVisit, RoomReturn,
};

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::OPEN_LOAD_US;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::cannon_window;
pub(in crate::gameplay_transport) mod escape_sources;
mod fight_item;
mod mimar;
mod moonsnow;
mod occupied;
pub(super) mod thalassara_access;

#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::encounter::{
    FollowUpStart, pending_encounter_matches, start_follow_up_wave,
};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::encounter::{
    ReservedEncounter, STEP_ORIGIN, koshei_defender,
};
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::cradle::KEY as CRADLE_BATTLE_LEVER;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn has_encounter_victory(
        &self,
        runtime: &ChannelRuntimeV1,
        callback: &Callback,
        source: &str,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.quests()
            .has_encounter_victory(runtime, callback, source, actor, session, position)
    }

    pub(in crate::gameplay_transport) async fn settle_quest_encounter_death(
        &self,
        target: ExactActorRef,
        creature: &str,
        position: MovementLocalPosition,
    ) -> bool {
        self.quests()
            .settle_quest_encounter_death(target, creature, position)
            .await
    }

    pub(super) fn spawn_relative_quest_creature(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        actor: ExactActorRef,
        spawn: &ActorRelativeSpawn,
    ) {
        self.quests()
            .spawn_relative_quest_creature(runtime, map, actor, spawn);
    }

    pub(in crate::gameplay_transport) fn encounter_blocks_channel_switch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.quests()
            .encounter_blocks_channel_switch(runtime, actor, session, position)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        preflight: bool,
        cause: QuestCause,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        self.quests().execute_quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            expected_revision,
            after,
            preflight,
            cause,
            reservation,
            projection,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn reserve_encounter_deployment(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        reservation: &mut personal_encounter::Reservation<'_>,
    ) -> Result<ReservedEncounter, UseDisposition> {
        self.quests().reserve_encounter_deployment(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            revision,
            after,
            cause,
            reservation,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn publish_reserved_encounter(
        &self,
        reserved: ReservedEncounter,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        lever: crate::map::facts::SourceBossLeverProjection,
        personal: Option<&mut personal_encounter::Reservation<'_>>,
    ) -> UseDisposition {
        self.quests().publish_reserved_encounter(
            reserved, runtime, states, actor, session, map, callback, key, revision, after, cause,
            lever, personal,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn deliver_coffin(
        &self,
        runtime_guard: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        states_guard: tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected: u64,
        after: EntryFacts,
        cause: QuestCause,
        permit: &SpellLanePermit,
        fence: Option<CurrentCharacterGameplayFence>,
        reservation: Option<&mut personal_encounter::Reservation<'_>>,
        kind: VampireCoffinKind,
    ) -> UseDisposition {
        self.quests()
            .deliver_coffin(
                runtime_guard,
                states_guard,
                actor,
                session,
                map,
                callback,
                key,
                expected,
                after,
                cause,
                permit,
                fence,
                reservation,
                kind,
            )
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn preflight_personal_quest_encounter(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        after: EntryFacts,
        cause: QuestCause,
        projection: Option<&QuestCallbackProjection>,
    ) -> UseDisposition {
        self.quests().preflight_personal_quest_encounter(
            runtime,
            states,
            actor,
            session,
            map,
            callback,
            key,
            expected_revision,
            after,
            cause,
            projection,
        )
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "encounter_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "elemental_tests.rs"]
mod elemental_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod departure_tests {
    use super::*;

    #[test]
    fn cradle_departure_retires_defender_after_ownership_generation_change() -> Result<(), String> {
        let (previous, _, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(71);
        let binding = previous.binding();
        let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
            binding.runtime_scope(),
            binding.node_id(),
            binding.node_registration_revision(),
            2,
            2,
            "runtime-scope-assignment:2",
            2,
            previous.content_pin().clone(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let room = world_callbacks::embedded_callbacks()?
            .iter()
            .find(|callback| callback.key == CRADLE_BATTLE_LEVER)
            .and_then(|callback| callback.effects.encounter.clone())
            .ok_or("Cradle battle encounter")?;
        let boss = room.monsters.first().ok_or("Cradle defender")?;
        // Model a visit retaining a live defender at successor reconciliation.
        let defender = runtime
            .admit_encounter_actor(&boss.creature, 20, local(boss.position))
            .map_err(|e| format!("{e:?}"))?;
        let mut visit = EncounterVisit {
            abandonment_scope: Some(previous.encounter_owner_scope()),
            room,
            participants: Vec::new(),
            creatures: vec![defender],
            native_claim: None,
            moonsnow: None,
            mimar: None,
            timira_wave: None,
            access: None,
            phosphorus: false,
            lease: None,
            recovery: None,
            follow_up: None,
            defeated: Vec::new(),
        };

        assert!(runtime.contains_live_creature(defender));
        assert!(!visit.retain_after_departure(&mut runtime, &ChannelSpellStates::default()));
        assert!(!runtime.contains_live_creature(defender));
        assert!(visit.creatures.is_empty());
        Ok(())
    }
}
