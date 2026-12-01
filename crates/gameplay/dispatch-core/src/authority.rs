use crate::{
    ExactActorRef, GameSessionId,
    connection::{
        AdmissionRefusal, AdmittedSession, FreshAdmissionAttempt, ResumeAttempt, StepOutcome,
        UseCommand, UseOutcome,
    },
    input_gate::InputPermit,
};
use oteryn_gameplay_npc::npc_command::NpcTalkOutcome;
use oteryn_protocol_oteryn::{
    achievement_notices::AchievementWatermark,
    attack::{AttackIntentDisposition, FightModes},
    npc_service::NpcTalkIntent,
    world_object::WorldObjectTarget,
    world_spatial::StepDirection,
    world_spatial_entities::EntityRef,
};
use std::future::Future;

/// One bounded read of the account's immutable achievement facts and its watermark.
/// Production supplies all keys, with names and points resolved by the active catalogue.
/// `None` facts retain the watermark-only contract for injected transport authorities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AchievementNoticeObservation {
    pub watermark: AchievementWatermark,
    pub facts: Option<Vec<oteryn_protocol_oteryn::achievement_notices::AchievementEarned>>,
}

/// Native depot page data from one owner read. Item identities never enter the
/// ordinal-only depot wire reply. This observation grants neither reach nor custody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotObservation {
    pub reply: oteryn_protocol_oteryn::depot::DepotReply,
    /// Exact instance identities, paired with the corresponding reply ordinals.
    pub items: Vec<(u64, [u8; 16])>,
}

/// Admission, recovery and input gating supplied by the session owner.
pub trait AdmissionAuthority {
    fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>>;

    fn resume(
        &self,
        attempt: ResumeAttempt<'_>,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>>;

    fn enter_input(&self, session: GameSessionId) -> impl Future<Output = Option<InputPermit<'_>>>;
}

/// Paced movement owned by the admitted actor's channel.
pub trait MovementAuthority {
    fn paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> impl Future<Output = (StepOutcome, Option<std::time::Duration>)>;
}

/// World object and event use owned by gameplay.
pub trait WorldUseAuthority {
    fn use_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: WorldObjectTarget,
    ) -> impl Future<Output = UseOutcome>;

    fn use_event_world_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: WorldObjectTarget,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>>;
}

/// NPC dialogue for the admitted actor.
pub trait NpcAuthority {
    fn npc_talk(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: NpcTalkIntent,
    ) -> impl Future<Output = NpcTalkOutcome>;
}

/// Player attack target and fight-mode commands owned by the channel.
pub trait CombatAuthority {
    fn attack_target(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        target: Option<EntityRef>,
    ) -> impl Future<Output = AttackIntentDisposition>;

    fn fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        modes: FightModes,
    ) -> impl Future<Output = AttackIntentDisposition>;
}
