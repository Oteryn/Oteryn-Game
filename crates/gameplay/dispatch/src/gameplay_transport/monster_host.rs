//! Gives `oteryn-gameplay-dispatch-monsters` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::QualifiedPublishedWorldContext;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::GameSessionId;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::creature_death::CreatureDeathSubscribers;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;
use oteryn_gameplay_dispatch_monsters::gameplay_transport::host::{MonsterHost, MonsterOwner};

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn monsters(&self) -> MonsterOwner<'_, 'a, 'f, 's, Self> {
        MonsterOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl MonsterHost for ComposedFreshAdmission<'_, '_, '_> {
    fn death_subscribers() -> &'static CreatureDeathSubscribers {
        &crate::gameplay_transport::creature_death::SUBSCRIBERS
    }

    async fn drain_arena_matches(&self, now_us: u64) {
        ComposedFreshAdmission::drain_arena_matches(self, now_us).await;
    }

    async fn drain_bak_first_think_claims(&self) {
        ComposedFreshAdmission::drain_bak_first_think_claims(self).await;
    }

    async fn drain_cloak_blood_events(&self) -> bool {
        ComposedFreshAdmission::drain_cloak_blood_events(self).await
    }

    async fn drain_monster_melee_with_permit(
        &self,
        permit: SpellLanePermit,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Result<(), KillDrainError> {
        ComposedFreshAdmission::drain_monster_melee_with_permit(self, permit, now).await
    }

    fn monster_ai_room(&self) -> Option<&QualifiedNativeEntryRoom> {
        ComposedFreshAdmission::monster_ai_room(self)
    }

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>
    {
        ComposedFreshAdmission::optional_spell_lane_permit(self)
    }

    fn stale_facts_request(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        alone: bool,
    ) -> Option<MonsterTurnFactsRequest> {
        ComposedFreshAdmission::stale_facts_request(self, runtime, states, room, native, alone)
    }

    async fn drain_detached_megalomania_timer(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::drain_detached_megalomania_timer(self, permit, now).await
    }

    async fn drain_kill_rewards(&self, session: GameSessionId) -> DrainOutcome {
        ComposedFreshAdmission::drain_kill_rewards(self, session).await
    }

    async fn publish_source_death_portal(&self, creature: &str) -> bool {
        ComposedFreshAdmission::publish_source_death_portal(self, creature).await
    }

    async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::queued_spell_lane(self).await
    }

    async fn refresh(
        &self,
        root: &DurabilityRoot,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        map: &mut CurrentMonsterMap<'_, '_>,
        now: u64,
        published: Option<&QualifiedPublishedWorldContext>,
    ) -> Result<(), ()> {
        crate::gameplay_transport::soul_war_callbacks::taints::refresh(
            root, runtime, states, room, native, map, now, published,
        )
        .await
    }

    async fn refresh_taints(
        &self,
        root: &DurabilityRoot,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &mut CurrentMonsterMap<'_, '_>,
    ) -> Result<(), ()> {
        oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_callbacks::refresh_taints(
            root, runtime, states, map,
        )
        .await
    }

    fn reward_table(&self) -> &crate::content::creature_reward::CreatureRewardTable {
        ComposedFreshAdmission::reward_table(self)
    }

    async fn save_weapon_proficiency(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> TrainingSave {
        ComposedFreshAdmission::save_weapon_proficiency(self, actor, session, force).await
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }
}
