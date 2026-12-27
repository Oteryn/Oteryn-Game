//! Gives `oteryn-gameplay-dispatch-activities` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use super::connection::FreshAdmissionAuthority;
use super::list_end::{LEFT_WITHIN, Leaving};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::durability::activity_handoff::boss_room::{BossRoomDefinition, QualifiedBossPadPrefix};
use crate::durability::activity_handoff::{ActivityEnterRequest, ActivityRefusal};
use crate::durability::character_death::{CommittedCharacterDeath, PlayerDeathOccurrence};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::soul_war::CurrentSoulWarEntryClock;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, HolderBusy};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch_activities::gameplay_transport::host::{
    ActivitiesHost, ActivitiesOwner, LeavingSessions,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::RegisteredRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, PlayerDeath,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, GameplayIdlePolicy, GraceExpiryResult, ResumeAttempt,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::logout::LogoutReply;
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, SessionDeath, TerminalRelease,
};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::time::Duration;

impl LeavingSessions for Leaving<'_> {
    fn released(self: Box<Self>) {
        Leaving::released(*self);
    }
}

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn activities(&self) -> ActivitiesOwner<'_, 'a, 'f, 's, Self> {
        ActivitiesOwner {
            hosted: Hosted {
                owners: self,
                host: self,
            },
            activity_runtimes: &self.activity_runtimes,
            evidence: self.evidence,
        }
    }
}

// A method that calls one of the same name calls the inherent one.
impl<'a> ActivitiesHost<'a> for ComposedFreshAdmission<'a, '_, '_> {
    fn runtime_view(&self, owner: &RegisteredRuntime<'a>) -> Self {
        ComposedFreshAdmission::runtime_view(self, owner)
    }

    fn drain_kill_rewards(
        &self,
        session: GameSessionId,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = DrainOutcome> + Send + '_>> {
        Box::pin(ComposedFreshAdmission::drain_kill_rewards(self, session))
    }

    async fn finish_activity_daily_kills(&self) -> bool {
        ComposedFreshAdmission::finish_activity_daily_kills(self).await
    }

    const HERALD_BOSS: &'static str = super::boss_activity::HERALD_BOSS;

    fn initial_helper_key(source: PinnedActivitySourceRoom) -> Option<&'static str> {
        super::soul_war_callbacks::initial_helper_key(source)
    }

    fn spawn_ghulosh_creatures(
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
    ) -> Result<(), ()> {
        super::monster_profile_cycle::native_callbacks::ghulosh::spawn_initial(runtime, room)
    }

    fn held_step(
        states: &ChannelSpellStates,
        attack: &ChannelAttackStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        limit: Duration,
    ) -> Option<Duration> {
        super::held_step(states, attack, actor, session, now, limit)
    }

    async fn leave_list(
        &self,
        fences: Vec<CurrentCharacterItemFence>,
    ) -> Option<Box<dyn LeavingSessions + Send + '_>> {
        let leaving = ComposedFreshAdmission::leave_list(self, fences, LEFT_WITHIN).await?;
        Some(Box::new(leaving))
    }

    async fn settle_moving_sessions(&self, sessions: &[GameSessionId]) -> Result<(), &'static str> {
        ComposedFreshAdmission::settle_moving_sessions(self, sessions).await
    }

    async fn qualify_source_pad_prefix(
        &self,
        definition: &BossRoomDefinition,
        request: &ActivityEnterRequest,
        wire: [u8; 32],
    ) -> Result<Result<Option<QualifiedBossPadPrefix>, ActivityRefusal>, ()> {
        self.quests()
            .qualify_source_pad_prefix(definition, request, wire)
            .await
    }

    async fn settle_activity_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.items().settle_activity_equipment(actor, session).await
    }

    async fn refresh_grizzly_kill_snapshot(&self, session: GameSessionId) {
        ComposedFreshAdmission::refresh_grizzly_kill_snapshot(self, session).await;
    }

    async fn current_soul_war_entry_clock_with_permit(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_handoff: [u8; 16],
    ) -> Result<Option<(CurrentSoulWarEntryClock, u64)>, ()> {
        ComposedFreshAdmission::current_soul_war_entry_clock_with_permit(
            self,
            permit,
            actor,
            session,
            expected_handoff,
        )
        .await
    }

    async fn emit_source_boss_exit_effect(&self, admitted: AdmittedSession) -> Result<u64, ()> {
        self.quests().emit_source_boss_exit_effect(admitted).await
    }

    async fn complete_activity_death_return(
        &self,
        admitted: AdmittedSession,
        occurrence: PlayerDeathOccurrence,
    ) -> bool {
        ComposedFreshAdmission::complete_activity_death_return(self, admitted, occurrence).await
    }

    async fn settle_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        death: PlayerDeath,
        releasing: bool,
    ) -> (SessionDeath, Option<CommittedCharacterDeath>) {
        ComposedFreshAdmission::settle_death(self, actor, session, death, releasing).await
    }

    fn gameplay_idle_now(&self) -> tokio::time::Instant {
        FreshAdmissionAuthority::gameplay_idle_now(self)
    }

    fn gameplay_idle_policy(&self) -> GameplayIdlePolicy {
        FreshAdmissionAuthority::gameplay_idle_policy(self)
    }

    async fn settle_debts(&self) -> usize {
        ComposedFreshAdmission::settle_debts(self).await
    }

    async fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        ComposedFreshAdmission::special_movement_policy(self, permit, actor, session).await
    }

    async fn resolve_runtime_view(&self, admitted: AdmittedSession) -> Result<Option<Self>, ()> {
        ComposedFreshAdmission::resolve_runtime_view(self, admitted).await
    }

    async fn expire_session_control_loss(&self, admitted: AdmittedSession) -> GraceExpiryResult {
        ComposedFreshAdmission::expire_session_control_loss(self, admitted).await
    }

    async fn finish_resumed_session(&self, admitted: AdmittedSession) {
        ComposedFreshAdmission::finish_resumed_session(self, admitted, false).await;
    }

    async fn hold_while_in_fight(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        ComposedFreshAdmission::hold_while_in_fight(self, actor, session).await
    }

    async fn keep_ground_read(&self) {
        ComposedFreshAdmission::keep_ground_read(self).await;
    }

    async fn logout_preflight(&self, admitted: AdmittedSession) -> Result<(), LogoutReply> {
        ComposedFreshAdmission::logout_preflight(self, admitted)
            .await
            .map(|_| ())
    }

    async fn logout_session(&self, admitted: AdmittedSession) -> LogoutReply {
        ComposedFreshAdmission::logout_session(self, admitted).await
    }

    async fn publish_activity_raid_presence(&self) -> Result<(), ()> {
        ComposedFreshAdmission::publish_activity_raid_presence(self).await
    }

    async fn reconcile_terminal_session(&self, admitted: AdmittedSession) -> GraceExpiryResult {
        ComposedFreshAdmission::reconcile_terminal_session(self, admitted).await
    }

    async fn release_abandoned(&self, admitted: AdmittedSession) -> GraceExpiryResult {
        FreshAdmissionAuthority::release_abandoned(self, admitted).await
    }

    async fn release_terminal_in_scope(
        &self,
        admitted: AdmittedSession,
        release: TerminalRelease,
    ) -> GraceExpiryResult {
        ComposedFreshAdmission::release_terminal_in_scope(self, admitted, release).await
    }

    async fn release_terminal_with_store(
        &self,
        admitted: AdmittedSession,
        release: TerminalRelease,
        store: FreshAdmissionStore,
    ) -> GraceExpiryResult {
        ComposedFreshAdmission::release_terminal_with_store(self, admitted, release, store, false)
            .await
    }

    async fn resume_lost(
        &self,
        retry: &AdmissionRetryBudget<'_>,
        attempt: ResumeAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        let mut wrote = false;
        ComposedFreshAdmission::resume_lost(self, retry, attempt, &mut wrote, None, None).await
    }

    async fn run_scope_owner_cycles(&self, shutdown: &CancellationToken) {
        ComposedFreshAdmission::run_scope_owner_cycles(self, shutdown).await;
    }

    async fn settle_activity_connection(
        &self,
        admitted: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        FreshAdmissionAuthority::settle_activity_connection(self, admitted).await
    }

    async fn settle_released_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        settled: &mut Option<PlayerDeath>,
    ) -> bool {
        ComposedFreshAdmission::settle_released_death(self, actor, session, settled).await
    }

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>
    {
        ComposedFreshAdmission::optional_spell_lane_permit(self)
    }

    fn queued_spell_lane(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        Box::pin(ComposedFreshAdmission::queued_spell_lane(self))
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }
}
