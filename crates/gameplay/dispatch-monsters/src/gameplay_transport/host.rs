//! Everything that the monsters use from the rest of the transport. The other files of this feature
//! name no module outside it, except in tests.
use crate::combat::CapturedRewardPrincipal;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSink;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;
use std::future::Future;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::element;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::creature_blow::{CreatureBlow, SpellBlow};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{ChannelAttackStates, in_protection_zone_rule};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::visual_position;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::turn_catalogue::TurnCatalogue;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_scene::wire_position;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::source_vitals::CharmSourceVitals;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::composed::CurrentComposed;
#[cfg(test)]
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::{area_sight_origin, composed::source_top_creature};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::{CurrentTarget, PreparationError, ReferenceParties, SourceShape, current_player_combat_facts, current_registered_player_combat_facts, phosphorus_field, prepare_source_reader_checked, record_hits, record_native_player_hit};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::prey::PreyActivity;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::phosphorus::owns_final_curse;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::raid_notices::ServerMessageHub;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks as soul_war;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_scene;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::source_names;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks;

use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;

/// The admission owners and the host, as the methods of this package see them.
pub struct MonsterOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for MonsterOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the monsters need from the composed admission.
pub trait MonsterHost: Sync {
    fn drain_arena_matches(&self, now_us: u64) -> impl Future<Output = ()>;

    fn drain_bak_first_think_claims(&self) -> impl Future<Output = ()>;

    fn drain_cloak_blood_events(&self) -> impl Future<Output = bool>;

    fn drain_monster_melee_with_permit(
        &self,
        permit: SpellLanePermit,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> impl Future<Output = Result<(), KillDrainError>>;

    fn monster_ai_room(&self) -> Option<&QualifiedNativeEntryRoom>;

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    fn record_creature_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        sink: KillSink<'_>,
        target: ExactActorRef,
        lethal: CapturedRewardPrincipal,
        now_ms: u64,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    );

    fn source_profile_pass_can_resume(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()>;

    fn stale_facts_request(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        alone: bool,
    ) -> Option<MonsterTurnFactsRequest>;
}
