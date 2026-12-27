//! Gives `oteryn-gameplay-dispatch-monsters` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::QualifiedPublishedWorldContext;
use crate::content::creature_reward::CreatureRewardTable;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{NativeEntryMovementCells, QualifiedPublishedWorldContext};
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::GameSessionId;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::foundation::{GameSessionId, MovementLocalPosition};
use crate::map::boot::BundleMap;
use crate::map::floor::CellBlocker;
use crate::movement::monster_map::CurrentMonsterMap;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::creature_death::CreatureDeathSubscribers;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::ReferenceParties;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData;
use oteryn_gameplay_dispatch_monsters::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_ai_cycle::PlayerBite;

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

    fn apply_monster_trap_steps(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        map: &BundleMap,
        now: u64,
    ) {
        oteryn_gameplay_dispatch_movement::gameplay_transport::paced_movement::monster_trap::apply_monster_trap_steps(runtime, states, attack, map, now);
    }

    fn apply_wave_curses(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        now: u64,
    ) {
        oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::apply_wave_curses(
            runtime, states, now,
        );
    }

    fn arena_match_tick(&self, runtime: &mut ChannelRuntimeV1) {
        crate::gameplay_transport::arena_match::tick(self, runtime);
    }

    fn chase_path_tile(
        &self,
        cells: &NativeEntryMovementCells,
        blocking: &dyn CellBlocker,
        cell: MovementLocalPosition,
    ) -> bool {
        oteryn_gameplay_dispatch_combat::gameplay_transport::attack::chase_path_tile(
            cells, blocking, cell,
        )
    }

    fn dispatch_shard_explosions(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        now: SemanticTimeMicros,
    ) {
        oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::dispatch_shard_explosions(runtime, states, now);
    }

    async fn drain_cloak_blood_with_permit(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::drain_cloak_blood_with_permit(self, permit).await
    }

    async fn drain_detached_malice_before_source_death(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::drain_detached_malice_before_source_death(self, permit, now).await
    }

    async fn drain_detached_rotten_before_source_death(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::drain_detached_rotten_before_source_death(self, permit, now).await
    }

    async fn drain_herald_fire_field_attack(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        now_us: u64,
    ) -> bool {
        ComposedFreshAdmission::drain_herald_fire_field_attack(self, permit, room, now_us).await
    }

    async fn drain_herald_floor_reset(&self, permit: &SpellLanePermit) -> bool {
        ComposedFreshAdmission::drain_herald_floor_reset(self, permit).await
    }

    async fn drain_primal_core_prefix_with_permit(
        &self,
        permit: &SpellLanePermit,
        target: ExactActorRef,
        cutoff: u64,
    ) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::drain_primal_core_prefix_with_permit(self, permit, target, cutoff)
            .await
    }

    async fn drain_retained_soul_war_uses(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), KillDrainError> {
        ComposedFreshAdmission::drain_retained_soul_war_uses(self, permit).await
    }

    async fn drain_selected_primal_source_work(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> Result<bool, DurabilityError> {
        ComposedFreshAdmission::drain_selected_primal_source_work(self, permit, now).await
    }

    async fn drain_uncredited_herald_defeat(&self) -> bool {
        ComposedFreshAdmission::drain_uncredited_herald_defeat(self).await
    }

    async fn drive_one_source_creature_death(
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
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::drive_one_source_creature_death(
            self,
            runtime,
            states,
            attack,
            room,
            native,
            map,
            parties,
            now,
            native_health_names,
        )
        .await
    }

    async fn drive_spite_global_due(
        &self,
        permit: &SpellLanePermit,
        now_us: u64,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::drive_spite_global_due(self, permit, now_us).await
    }

    fn encounter_phases_tick(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now_us: u64,
    ) -> Vec<(GameSessionId, &'static str)> {
        oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::tick(
            runtime, states, now_us,
        )
    }

    async fn finish_prepared_source_death_action(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), KillDrainError> {
        ComposedFreshAdmission::finish_prepared_source_death_action(self, permit).await
    }

    async fn finish_primal_normal_source(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::finish_primal_normal_source(self, permit).await
    }

    fn gc_shared_rotten_areas(&self, now: u64) {
        ComposedFreshAdmission::gc_shared_rotten_areas(self, now);
    }

    fn hazard_drops(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64) {
        crate::gameplay_transport::primal_menace::hazard_drops(self, runtime, now_ms);
    }

    fn modifiers_melee(&self, runtime: &mut ChannelRuntimeV1, source: ExactActorRef) {
        crate::gameplay_transport::tibiadrome::modifiers::melee(self, runtime, source);
    }

    fn next_source_work_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        native: &NativeGameplayState,
    ) -> Result<Option<u64>, ()> {
        ComposedFreshAdmission::next_source_work_due(self, runtime, states, native)
    }

    fn player_bite_vitals<'v>(&'v self, bite: PlayerBite<'v>) -> impl CreatureBiteVitals + 'v {
        ComposedFreshAdmission::player_bite_vitals(self, bite)
    }

    fn prepare_source_death_head(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()> {
        ComposedFreshAdmission::prepare_source_death_head(
            self, runtime, states, attack, room, native, now,
        )
    }

    fn primal_menace_tick(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        now_ms: u64,
    ) {
        crate::gameplay_transport::primal_menace::tick(self, runtime, room, content, now_ms);
    }

    fn primal_pods_tick(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64) {
        crate::gameplay_transport::primal_pods::tick(self, runtime, now_ms);
    }

    fn queue_herald_periodic_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        attack: &mut ChannelAttackStates,
    ) -> Result<bool, ()> {
        ComposedFreshAdmission::queue_herald_periodic_kill(self, runtime, states, attack)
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

    fn reward_table(&self) -> &CreatureRewardTable {
        ComposedFreshAdmission::reward_table(self)
    }

    async fn save_trained_levels(&self, due: Vec<(ExactActorRef, GameSessionId)>) {
        ComposedFreshAdmission::save_trained_levels(self, due).await;
    }

    async fn selected_creature_source_step_worked(
        &self,
        permit: &SpellLanePermit,
        now: u64,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::selected_creature_source_step_worked(self, permit, now).await
    }

    fn shared_rotten_area(&self, key: oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_area::CacheKey) -> Option< std::sync::Arc< std::sync::Mutex< oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_area::SharedCache, >, >, >{
        ComposedFreshAdmission::shared_rotten_area(self, key)
    }

    fn source_death_can_begin_without_timer_read(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now: u64,
    ) -> Result<bool, ()> {
        ComposedFreshAdmission::source_death_can_begin_without_timer_read(
            self, runtime, states, now,
        )
    }

    async fn taints_refresh(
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

    fn tibiadrome_tick(&self, runtime: &mut ChannelRuntimeV1) {
        crate::gameplay_transport::tibiadrome::tick(self, runtime);
    }

    async fn tick_creature_fields(
        &self,
        map: &mut CurrentMonsterMap<'_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        native: &NativeGameplayState,
        now: u64,
        native_health_names: &NativeHealthNamesData,
    ) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::tick_creature_fields(
            self,
            map,
            runtime,
            states,
            attack,
            native,
            now,
            native_health_names,
        )
        .await
    }

    fn tick_due_fire(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        now_us: u64,
    ) {
        oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::tick_due_fire(
            runtime, states, now_us,
        );
    }

    fn tick_linked_waves(&self, runtime: &mut ChannelRuntimeV1, cells: &NativeEntryMovementCells) {
        oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::tick_linked_waves(
            runtime, cells,
        );
    }

    async fn uncredited_source_corpse_worked(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::uncredited_source_corpse_worked(self, permit).await
    }

    fn wake_open_rooms(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &NativeEntryMovementCells,
        now_us: u64,
    ) {
        ComposedFreshAdmission::wake_open_rooms(self, runtime, states, cells, now_us);
    }
}
