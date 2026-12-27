//! What the activity features use from the rest of the transport.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::durability::activity_handoff::boss_room::{BossRoomDefinition, QualifiedBossPadPrefix};
use crate::durability::activity_handoff::{ActivityEnterRequest, ActivityRefusal};
use crate::durability::character_death::{CommittedCharacterDeath, PlayerDeathOccurrence};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::soul_war::CurrentSoulWarEntryClock;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, HolderBusy};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityRuntimeRegistry, RegisteredRuntime,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, PlayerDeath,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, GameplayIdlePolicy,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::FreshEvidenceSource;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionOwners, SessionDeath};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

/// The owners of one admission as the activity features use them.
pub struct ActivitiesOwner<'o, 'a, 'f, 's, H> {
    pub hosted: Hosted<'o, 'a, 'f, 's, H>,
    pub activity_runtimes: &'o Arc<ActivityRuntimeRegistry<'a>>,
    pub evidence: &'a FreshEvidenceSource,
}

impl<'o, 'a, 'f, 's, H> std::ops::Deref for ActivitiesOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.hosted
    }
}

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H> {
    /// The activity features over `view`, which [`ActivitiesHost::runtime_view`] made of the host.
    pub fn view_of<'v>(&'v self, view: &'v H) -> ActivitiesOwner<'v, 'a, 'f, 's, H>
    where
        H: Deref<Target = AdmissionOwners<'a, 'f, 's>>,
    {
        ActivitiesOwner {
            hosted: Hosted {
                owners: view,
                host: view,
            },
            activity_runtimes: self.activity_runtimes,
            evidence: self.evidence,
        }
    }
}

/// Sessions that left the list of their Channel. Dropped without `released`, their play goes on.
pub trait LeavingSessions {
    /// The end is durable. A late change of these sessions is refused from now on.
    fn released(self: Box<Self>);
}

/// What the activity features need from the composed admission. The dispatch implements it.
pub trait ActivitiesHost<'a>: ImbuementHost + Sync {
    /// The same admission over the runtime owners of `owner`.
    fn runtime_view(&self, owner: &RegisteredRuntime<'a>) -> Self;

    fn drain_kill_rewards(
        &self,
        session: GameSessionId,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = DrainOutcome> + Send + '_>>;

    fn finish_activity_daily_kills(&self) -> impl Future<Output = bool>;

    /// The Herald of Fire's activity, whose party views are seeded before its first player.
    const HERALD_BOSS: &'static str;

    /// The helper that a source room's boss is created with, if it has one.
    fn initial_helper_key(source: PinnedActivitySourceRoom) -> Option<&'static str>;

    /// Creates Ghulosh's first creatures in its private room.
    fn spawn_ghulosh_creatures(
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
    ) -> Result<(), ()>;

    /// How long an in-fight actor of a closed client is still held; `None` when nothing holds it.
    fn held_step(
        states: &ChannelSpellStates,
        attack: &ChannelAttackStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
        limit: Duration,
    ) -> Option<Duration>;

    /// Saves the lists of these sessions and keeps them closed; `None` when nothing may end.
    fn leave_list(
        &self,
        fences: Vec<CurrentCharacterItemFence>,
    ) -> impl Future<Output = Option<Box<dyn LeavingSessions + Send + '_>>>;

    fn settle_moving_sessions(
        &self,
        sessions: &[GameSessionId],
    ) -> impl Future<Output = Result<(), &'static str>>;

    fn qualify_source_pad_prefix(
        &self,
        definition: &BossRoomDefinition,
        request: &ActivityEnterRequest,
        wire: [u8; 32],
    ) -> impl Future<Output = Result<Result<Option<QualifiedBossPadPrefix>, ActivityRefusal>, ()>>;

    fn settle_activity_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn refresh_grizzly_kill_snapshot(&self, session: GameSessionId) -> impl Future<Output = ()>;

    fn current_soul_war_entry_clock_with_permit(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_handoff: [u8; 16],
    ) -> impl Future<Output = Result<Option<(CurrentSoulWarEntryClock, u64)>, ()>>;

    fn emit_source_boss_exit_effect(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Result<u64, ()>>;

    fn complete_activity_death_return(
        &self,
        admitted: AdmittedSession,
        occurrence: PlayerDeathOccurrence,
    ) -> impl Future<Output = bool>;

    fn settle_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        death: PlayerDeath,
        releasing: bool,
    ) -> impl Future<Output = (SessionDeath, Option<CommittedCharacterDeath>)>;

    fn gameplay_idle_now(&self) -> tokio::time::Instant;

    fn gameplay_idle_policy(&self) -> GameplayIdlePolicy;

    fn settle_debts(&self) -> impl Future<Output = usize>;

    fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<bool>, HolderBusy>>;

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    fn queued_spell_lane(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;
}
