//! Everything that the monsters use from the rest of the transport. The other files of this feature
//! name no module outside it, except in tests.
use crate::content::QualifiedPublishedWorldContext;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::GameSessionId;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::creature_death::CreatureDeathSubscribers;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::content::creature_reward::CreatureRewardTable;
use crate::content::{NativeEntryMovementCells, QualifiedPublishedWorldContext};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::monster_ai_cycle::PlayerBite;
use crate::map::boot::BundleMap;
use crate::map::floor::CellBlocker;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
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
    /// The fixed table of what reads a creature death.
    fn death_subscribers() -> &'static CreatureDeathSubscribers;

    fn drain_arena_matches(&self, now_us: u64) -> impl Future<Output = ()>;

    fn drain_bak_first_think_claims(&self) -> impl Future<Output = ()>;

    fn drain_cloak_blood_events(&self) -> impl Future<Output = bool>;

    fn monster_ai_room(&self) -> Option<&QualifiedNativeEntryRoom>;

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    fn stale_facts_request(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        alone: bool,
    ) -> Option<MonsterTurnFactsRequest>;

    fn drain_detached_megalomania_timer(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn drain_kill_rewards(&self, session: GameSessionId) -> impl Future<Output = DrainOutcome>;

    fn publish_source_death_portal(&self, creature: &str) -> impl Future<Output = bool>;

    fn queued_spell_lane(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;

    #[allow(clippy::too_many_arguments)]
    fn refresh(
        &self,
        root: &DurabilityRoot,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        map: &mut CurrentMonsterMap<'_, '_>,
        now: u64,
        published: Option<&QualifiedPublishedWorldContext>,
    ) -> impl Future<Output = Result<(), ()>>;

    fn refresh_taints(
        &self,
        root: &DurabilityRoot,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &mut CurrentMonsterMap<'_, '_>,
    ) -> impl Future<Output = Result<(), ()>>;

    fn save_weapon_proficiency(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = TrainingSave>;

    fn schedule_quest_refresh(&self, session: GameSessionId);

    fn apply_monster_trap_steps(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        map: &BundleMap,
        now: u64,
    );

    fn apply_wave_curses(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        now: u64,
    );

    fn arena_match_tick(&self, runtime: &mut ChannelRuntimeV1);

    fn chase_path_tile(
        &self,
        cells: &NativeEntryMovementCells,
        blocking: &dyn CellBlocker,
        cell: MovementLocalPosition,
    ) -> bool;

    fn dispatch_shard_explosions(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        now: SemanticTimeMicros,
    );

    fn drain_cloak_blood_with_permit(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn drain_detached_malice_before_source_death(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn drain_detached_rotten_before_source_death(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn drain_herald_fire_field_attack(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        now_us: u64,
    ) -> impl Future<Output = bool>;

    fn drain_herald_floor_reset(&self, permit: &SpellLanePermit) -> impl Future<Output = bool>;

    fn drain_primal_core_prefix_with_permit(
        &self,
        permit: &SpellLanePermit,
        target: ExactActorRef,
        cutoff: u64,
    ) -> impl Future<Output = Result<(), DurabilityError>>;

    fn drain_retained_soul_war_uses(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<(), KillDrainError>>;

    fn drain_selected_primal_source_work(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> impl Future<Output = Result<bool, DurabilityError>>;

    fn drain_uncredited_herald_defeat(&self) -> impl Future<Output = bool>;

    #[allow(clippy::too_many_arguments)]
    fn drive_one_source_creature_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        map: &mut CurrentMonsterMap<'_, '_>,
        parties: &ReferenceParties,
        now: u64,
        native_health_names: &NativeHealthNamesData,
    ) -> impl Future<Output = Result<bool, KillDrainError>> + Send;

    fn drive_spite_global_due(
        &self,
        permit: &SpellLanePermit,
        now_us: u64,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn encounter_phases_tick(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now_us: u64,
    ) -> Vec<(GameSessionId, &'static str)>;

    fn finish_prepared_source_death_action(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<(), KillDrainError>>;

    fn finish_primal_normal_source(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<(), DurabilityError>>;

    fn gc_shared_rotten_areas(&self, now: u64);

    fn hazard_drops(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64);

    fn modifiers_melee(&self, runtime: &mut ChannelRuntimeV1, source: ExactActorRef);

    fn next_source_work_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        native: &NativeGameplayState,
    ) -> Result<Option<u64>, ()>;

    fn player_bite_vitals<'v>(&'v self, bite: PlayerBite<'v>) -> impl CreatureBiteVitals + 'v;

    fn prepare_source_death_head(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()>;

    fn primal_menace_tick(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        now_ms: u64,
    );

    fn primal_pods_tick(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64);

    fn queue_herald_periodic_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        attack: &mut ChannelAttackStates,
    ) -> Result<bool, ()>;

    fn refresh_taints(
        &self,
        root: &DurabilityRoot,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &mut CurrentMonsterMap<'_, '_>,
    ) -> impl Future<Output = Result<(), ()>> + Send;

    fn reward_table(&self) -> &CreatureRewardTable;

    fn save_trained_levels(
        &self,
        due: Vec<(ExactActorRef, GameSessionId)>,
    ) -> impl Future<Output = ()>;

    fn selected_creature_source_step_worked(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn shared_rotten_area(&self, key: oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_area::CacheKey) -> Option< std::sync::Arc< std::sync::Mutex< oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_area::SharedCache, >, >, >;

    fn source_death_can_begin_without_timer_read(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now: u64,
    ) -> Result<bool, ()>;

    #[allow(clippy::too_many_arguments)]
    fn taints_refresh(
        &self,
        root: &DurabilityRoot,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        map: &mut CurrentMonsterMap<'_, '_>,
        now: u64,
        published: Option<&QualifiedPublishedWorldContext>,
    ) -> impl Future<Output = Result<(), ()>> + Send;

    fn tibiadrome_tick(&self, runtime: &mut ChannelRuntimeV1);

    #[allow(clippy::too_many_arguments)]
    fn tick_creature_fields(
        &self,
        map: &mut CurrentMonsterMap<'_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        native: &NativeGameplayState,
        now: u64,
        native_health_names: &NativeHealthNamesData,
    ) -> impl Future<Output = Result<(), DurabilityError>> + Send;

    fn tick_due_fire(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now_us: u64,
    );

    fn tick_linked_waves(&self, runtime: &mut ChannelRuntimeV1, cells: &NativeEntryMovementCells);

    fn uncredited_source_corpse_worked(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn wake_open_rooms(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &NativeEntryMovementCells,
        now_us: u64,
    );
}
