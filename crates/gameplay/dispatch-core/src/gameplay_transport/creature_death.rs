//! The death of a creature as one typed event.
//!
//! The kill owner and the source death owner publish it; the features subscribe. The order of
//! every list is the order of the calls and part of the contract: a subscriber reads what the
//! subscribers before it wrote. All subscribers run under the runtime lock of the publisher,
//! inside its turn, and never await.
use super::actor_spell::ChannelSpellStates;
use super::echo_warden::rewards::EchoDeathReward;
use super::hazard::HazardDeathDrop;
use super::kill_reward::{KillSettlementQueue, PendingKillSettlement};
use crate::combat::{CapturedRewardPrincipal, LootDefinitionRef};
use crate::content::creature_reward::CreatureRewardTable;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{QualifiedNativeDeathEvent, QualifiedNativeEntryRoom};
use crate::domain::forge_creature::ForgeCreature;
use crate::foundation::{
    CarrierError, ChannelRuntimeV1, CharacterId, ExactActorRef, GameSessionId,
    MovementLocalPosition, RewardDamageShare,
};
use oteryn_gameplay_domain::domain::charm_data::CharmCatalogueRead;
use oteryn_gameplay_encounters::bosses::hazard_primal::HazardAreaEffects;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;
use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};
use std::collections::BTreeSet;

/// The owners a subscriber may reach during the death turn.
pub struct DeathScene<'a> {
    pub runtime: &'a mut ChannelRuntimeV1,
    pub queue: &'a KillSettlementQueue,
    pub states: Option<&'a ChannelSpellStates>,
}

/// A committed lethal hit, before any projection of the death.
#[derive(Debug, Clone, Copy)]
pub struct LethalHit {
    pub target: ExactActorRef,
    pub lethal: CapturedRewardPrincipal,
    pub now_ms: u64,
    pub observed_at: Option<SemanticTimeMicros>,
}

impl LethalHit {
    /// The observed time of the hit, or the turn's own time without one.
    pub fn at_us(&self) -> u64 {
        self.observed_at
            .map_or(self.now_ms.saturating_mul(1000), |at| at.get())
    }
}

/// The same death once its corpse projection is recorded.
#[derive(Debug, Clone, Copy)]
pub struct ProjectedDeath<'a> {
    pub hit: LethalHit,
    /// Whether this call made the projection.
    pub first: bool,
    /// The creature key of a defeated boss.
    pub defeated: Option<&'a str>,
}

/// The same death once its creature is known.
#[derive(Debug, Clone, Copy)]
pub struct RecognisedDeath<'a> {
    pub hit: LethalHit,
    pub first: bool,
    /// Neither a summon nor a familiar.
    pub wild: bool,
    pub creature: &'a str,
}

/// What the publisher does after a subscriber.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeathFlow {
    /// Call the next subscriber.
    Next,
    /// Record the death of this linked creature first, then call the next subscriber.
    Linked(ExactActorRef),
    /// The subscriber took the death over: no later subscriber and no reward.
    Handled,
}

pub type LethalSubscriber = fn(&mut DeathScene<'_>, &LethalHit) -> DeathFlow;
pub type ProjectedSubscriber = fn(&mut DeathScene<'_>, &ProjectedDeath<'_>) -> DeathFlow;
pub type RecognisedSubscriber = fn(&mut DeathScene<'_>, &RecognisedDeath<'_>);
/// Completes the settlement entry before the queue takes it; the last value is the wall clock
/// of the lethal hit in microseconds.
pub type EntrySubscriber = fn(&mut DeathScene<'_>, &mut PendingKillSettlement, Option<i64>);

/// Values one feature gives the reward plan of a death. The kill owner asks for each at its
/// own place in the plan, so these have names instead of a position in a list.
#[allow(clippy::type_complexity)]
pub struct DeathContributions {
    pub hazard_drop: fn(
        &ChannelRuntimeV1,
        ExactActorRef,
        [u8; 16],
        &BTreeSet<[u8; 16]>,
        Option<(u32, u32)>,
    ) -> Option<HazardDeathDrop>,
    pub hazard_effects: fn(
        &ChannelRuntimeV1,
        ExactActorRef,
        GameSessionId,
        ExactActorRef,
    ) -> Option<HazardAreaEffects>,
    pub echo_draw: fn(&ChannelRuntimeV1, [u8; 16], &str, u32, u32) -> Option<u32>,
    pub echo_recipients: fn(&ChannelRuntimeV1, u8, &[RewardDamageShare]) -> EchoDeathReward,
    pub echo_scroll:
        fn(&ChannelRuntimeV1, &CreatureRewardTable, [u8; 16]) -> Option<LootDefinitionRef>,
    pub echo_catalyst:
        fn(&ChannelRuntimeV1, &CreatureRewardTable, [u8; 16]) -> Option<LootDefinitionRef>,
    pub soul_cores: fn(
        &ChannelRuntimeV1,
        &CreatureRewardTable,
        &str,
        [u8; 16],
        bool,
        bool,
    ) -> Option<Vec<LootDefinitionRef>>,
    /// Whether a quest counts the death of a creature without a reward row.
    pub quest_tracks: fn(&KillSettlementQueue, &str) -> bool,
    pub party_activity: fn(
        &ChannelRuntimeV1,
        CharacterId,
        &[RewardDamageShare],
        &[SharedExperienceActivity],
    ) -> Result<Option<Vec<SharedExperienceActivity>>, CarrierError>,
    pub gut_bonus: fn(
        &ChannelSpellStates,
        &ChannelRuntimeV1,
        &dyn CharmCatalogueRead,
        ExactActorRef,
        GameSessionId,
        &str,
        &GameplayDecisionRoot,
        DecisionOccurrenceId,
    ) -> u32,
    pub atelier_gems: fn(
        &CreatureRewardTable,
        [u8; 32],
        [u8; 16],
        [u8; 16],
        ForgeCreature,
    ) -> Option<Vec<(LootDefinitionRef, u32)>>,
}

/// One copied death handler of the source, as the canonical event cursor reaches it.
pub struct CopiedDeathEvent<'a> {
    pub room: &'a QualifiedNativeEntryRoom,
    pub native: &'a NativeGameplayState,
    pub begin: &'a SourceCreatureDeathSeal,
    pub event: &'a QualifiedNativeDeathEvent,
    /// The time retained with the event's action; a replay reads the same value.
    pub action_now_us: u64,
    pub now_us: u64,
    /// The donor's fixed tiles of a death script on this map, empty outside its room.
    pub fixed_tiles: &'a dyn Fn(&ChannelRuntimeV1) -> Vec<MovementLocalPosition>,
}

/// A copied handler that needs no durable action. The first entry whose `handles` accepts the
/// event name runs it; `Ok(false)` keeps the event for a later turn.
pub struct CopiedDeathSubscriber {
    pub handles: fn(&str) -> bool,
    pub run: fn(
        &mut ChannelRuntimeV1,
        &mut ChannelSpellStates,
        &CopiedDeathEvent<'_>,
    ) -> Result<bool, ()>,
}

/// Every subscriber of a creature's death, in call order.
pub struct CreatureDeathSubscribers {
    pub lethal: &'static [LethalSubscriber],
    pub projected: &'static [ProjectedSubscriber],
    pub recognised: &'static [RecognisedSubscriber],
    pub entry: &'static [EntrySubscriber],
    pub copied: &'static [CopiedDeathSubscriber],
    pub contributions: DeathContributions,
}
