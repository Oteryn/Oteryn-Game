//! Gives `oteryn-gameplay-dispatch-monsters` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::combat::CapturedRewardPrincipal;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSink;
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

    fn record_creature_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        sink: KillSink<'_>,
        target: ExactActorRef,
        lethal: CapturedRewardPrincipal,
        now_ms: u64,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    ) {
        crate::gameplay_transport::kill_reward::record_creature_kill(
            runtime,
            sink,
            target,
            lethal,
            now_ms,
            observed_at,
        );
    }

    fn source_profile_pass_can_resume(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()> {
        ComposedFreshAdmission::source_profile_pass_can_resume(self, runtime, states, native, now)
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
}
