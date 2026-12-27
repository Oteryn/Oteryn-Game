//! Gives `oteryn-gameplay-dispatch-quests` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom, QualifiedActivityRoomTemplate,
};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::premium::PremiumGate;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use crate::durability::activity_handoff::{
    ActivityEnterRequest, ActivityRefusal, ActivityReturnReason,
};
use crate::durability::boss_encounter::SourceBossLever;
use crate::durability::character_build::BuildFormula;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::command_replay::CommandReceipt;
use crate::durability::creature_source_items::RottenPortalCallback;
use crate::durability::item_loop_move::HouseMoveBinding;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::monster_turn_facts::{FactArea, MonsterTurnFacts};
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::reward_claim_mint::{RewardClaimMintError, RewardClaimMintOutcome};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{CheckoutResult, DurabilityError, HolderBusy};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
    MovementPositionSnapshot, RuntimeScopeRefV1,
};
use crate::map::WorldBase;
use crate::map::boot::BundleMap;
use crate::map::floor::PreparedSceneRelocations;
use crate::map::view::EntryFacts;
use crate::spell::mana_training::CompiledTrainingFormula;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityRefusalPrune, RegisteredRuntime,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::StoneMove;
use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::CombatLockFact;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{LoopMove, LoopMoveResult};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundOverlay;
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    NativeActivityCommit, NativeActivityOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::DueKind;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::RetainedNpcVocation;
use oteryn_gameplay_dispatch_quests::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::annihilator::StationAdmission;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::court_warlock::{
    SourceBossRoster, SourceBossUse,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::ScenePublication;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::{
    PreparedSceneItems, SceneItem,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::BossWaits;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::{
    CallbackGuards, QuestToolUse,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::{
    ObservedWorldCallback, ReadOnlyGate,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live::RaidEffectProgress;
use oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_callbacks::SourcePrefix;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Raid;
use oteryn_gameplay_quests::quest::quest_scripts::Condition;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Trigger};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation;
use std::sync::Arc;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn quests(&self) -> QuestOwner<'_, 'a, 'f, 's, Self> {
        QuestOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl QuestHost for ComposedFreshAdmission<'_, '_, '_> {
    type ActivityError = super::native_activity::NativeActivityError;

    async fn area_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        areas: &[FactArea],
    ) -> Option<Arc<MonsterTurnFacts>> {
        ComposedFreshAdmission::area_facts(self, room, native, areas).await
    }

    fn callback_content(&self) -> &[Callback] {
        ComposedFreshAdmission::callback_content(self)
    }

    async fn combat_lock_fact(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> CombatLockFact {
        ComposedFreshAdmission::combat_lock_fact(self, actor, session).await
    }

    async fn command_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Option<(SpellLanePermit, Option<bool>)> {
        ComposedFreshAdmission::command_special_movement_policy(self, actor, session, refresh_locks)
            .await
    }

    async fn commit_stone_move(
        &self,
        map: &BundleMap,
        movement: StoneMove,
    ) -> Option<MovementPositionSnapshot> {
        ComposedFreshAdmission::commit_stone_move(self, map, movement).await
    }

    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        ComposedFreshAdmission::complete_consumable(self, command, disposition);
    }

    async fn drain_kill_rewards(&self, session: GameSessionId) -> DrainOutcome {
        ComposedFreshAdmission::drain_kill_rewards(self, session).await
    }

    async fn drain_released_boss_clocks(&self) {
        ComposedFreshAdmission::drain_released_boss_clocks(self).await;
    }

    async fn drive_claustrophobic_raid(
        &self,
        firing: [u8; 16],
        raid: Raid,
        now_ms: i64,
        progress: &mut RaidEffectProgress,
    ) -> Result<(), ()> {
        ComposedFreshAdmission::drive_claustrophobic_raid(self, firing, raid, now_ms, progress)
            .await
    }

    async fn ensure_pinned_source_runtime(
        &self,
        source: PinnedActivitySourceRoom,
        initial_boss: Option<(&str, MovementLocalPosition)>,
        capacity: usize,
    ) -> Result<RegisteredRuntime<'_>, ActivityRefusal> {
        ComposedFreshAdmission::ensure_pinned_source_runtime(self, source, initial_boss, capacity)
            .await
    }

    async fn final_last_position(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> Option<FinalLastPosition> {
        ComposedFreshAdmission::final_last_position(self, session, actor).await
    }

    async fn lock_callback_guards(&self) -> CallbackGuards<'_> {
        ComposedFreshAdmission::lock_callback_guards(self).await
    }

    async fn loop_ground(
        &self,
        base: &Arc<WorldBase>,
        index: Option<&ItemDefinitionIndex>,
    ) -> Option<Arc<LoopGroundOverlay>> {
        super::loop_move::loop_ground(self, base, index).await
    }

    async fn move_loop_item_with_house_capacity(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
        house_capacity_v2: bool,
        binding: Option<HouseMoveBinding<'_>>,
        equipped_slot: Option<u8>,
    ) -> LoopMoveResult {
        super::loop_move::move_loop_item_with_house_capacity(
            self,
            actor,
            command,
            request,
            house_capacity_v2,
            binding,
            equipped_slot,
        )
        .await
    }

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>
    {
        ComposedFreshAdmission::optional_spell_lane_permit(self)
    }

    fn outburst_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        ComposedFreshAdmission::outburst_template(self, key)
    }

    async fn prepare_scene_item_batch(
        &self,
        map: &BundleMap,
        native_state: &NativeGameplayState,
        index: &ItemDefinitionIndex,
        command: UseCommand,
        key: u64,
        fence: CurrentCharacterItemFence,
        context: &QuestWorldContext,
        items: Vec<SceneItem>,
        checked_drop: bool,
        close: bool,
    ) -> Result<PreparedSceneItems, UseDisposition> {
        ComposedFreshAdmission::prepare_scene_item_batch(
            self,
            map,
            native_state,
            index,
            command,
            key,
            fence,
            context,
            items,
            checked_drop,
            close,
        )
        .await
    }

    fn primal_template(&self) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        ComposedFreshAdmission::primal_template(self)
    }

    async fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
        ComposedFreshAdmission::probe_owner_receipt(self, reference, command_type, payload, fence)
            .await
    }

    async fn quest_turn_with<'a, T>(
        &'a self,
        other: &'a tokio::sync::Mutex<T>,
    ) -> (
        tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'a, T>,
    ) {
        ComposedFreshAdmission::quest_turn_with(self, other).await
    }

    async fn refresh_and_apply_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        ComposedFreshAdmission::refresh_and_apply_spell_access(self, actor, session).await
    }

    async fn refresh_herald_rune_fields(&self) -> Option<()> {
        super::loop_move::refresh_herald_rune_fields(self).await
    }

    async fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::refresh_pvp_locks_for_use(self, actor, session).await
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    fn rotten_blood_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        ComposedFreshAdmission::rotten_blood_template(self, key)
    }

    fn soul_war_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        ComposedFreshAdmission::soul_war_template(self, key)
    }

    fn sparkle(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool {
        super::primal_pods::sparkle(self, runtime, position, now_ms)
    }

    fn spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool {
        super::primal_pods::spawn(self, runtime, position, now_ms)
    }

    async fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        ComposedFreshAdmission::special_movement_policy(self, permit, actor, session).await
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }

    async fn step_quest_trigger(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        trigger: Trigger,
        binding: Option<(&Callback, u64)>,
        daily_passage_arrival: bool,
    ) -> MovementPositionSnapshot {
        ComposedFreshAdmission::step_quest_trigger(
            self,
            permit,
            actor,
            session,
            origin,
            entered,
            trigger,
            binding,
            daily_passage_arrival,
        )
        .await
    }

    fn tick_primal_pods(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64) {
        super::primal_pods::tick(self, runtime, now_ms);
    }

    async fn probe_loop_move_receipt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Result<
        super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>,
        super::HolderBusy,
    > {
        super::connection::FreshAdmissionAuthority::probe_loop_move_receipt(self, actor, command)
            .await
    }

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    > {
        ComposedFreshAdmission::try_spell_lane_permit(self)
    }

    async fn use_quest_callback_with_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        tool_use: QuestToolUse<'_>,
    ) -> Option<UseOutcome> {
        ComposedFreshAdmission::use_quest_callback_with_tool(
            self, actor, command, map, target, tool_use,
        )
        .await
    }

    fn walkable(&self, runtime: &ChannelRuntimeV1, at: MovementLocalPosition) -> bool {
        super::arena_match::walkable(self, runtime, at)
    }

    fn wire_observation(
        &self,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<WorldSpatialObservation> {
        ComposedFreshAdmission::wire_observation(self, runtime, position)
    }

    async fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<EquipmentSnapshot> {
        ComposedFreshAdmission::worn_equipment(self, actor, session).await
    }

    async fn checkpoint_timed_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        ComposedFreshAdmission::checkpoint_timed_equipment(self, actor, session, force).await
    }

    async fn commit_dawnport_trial(
        &self,
        actor: ExactActorRef,
        slot: &mut RevisionSlot,
        retained: &RetainedNpcVocation,
        formula: &dyn BuildFormula,
        level: u32,
    ) -> Result<(), CharacterProgressionError> {
        ComposedFreshAdmission::commit_dawnport_trial(self, actor, slot, retained, formula, level)
            .await
    }

    fn committed(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        callback: &Arc<RottenPortalCallback>,
    ) -> Result<(), ()> {
        crate::gameplay_transport::rotten_blood_callbacks::advanced::step::committed(
            self, runtime, states, callback,
        )
    }

    async fn complete_tutorial_islet_admission(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::complete_tutorial_islet_admission(self, budget, actor, session)
            .await
    }

    async fn consume_admitted_respawn(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        session: GameSessionId,
        actor: ExactActorRef,
        decided: Option<&AdmissionPosition>,
    ) -> bool {
        ComposedFreshAdmission::consume_admitted_respawn(self, budget, session, actor, decided)
            .await
    }

    async fn execute_quest_callback<'a>(
        &'a self,
        permit: &SpellLanePermit,
        guards: &mut Option<CallbackGuards<'a>>,
        required_position: Option<MovementPositionSnapshot>,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        expected_revision: u64,
        cause: QuestCause,
        fence: Option<CurrentCharacterGameplayFence>,
        slot: Option<&mut RevisionSlot>,
        observed_world: Option<&ObservedWorldCallback>,
        optional_pvp: Option<bool>,
        read_only_gate: Option<&ReadOnlyGate>,
        selected_tool: Option<&([u8; 16], Vec<u8>)>,
        scene_publication: Option<&mut Option<ScenePublication>>,
        publication: Option<&std::sync::atomic::AtomicBool>,
        ingress_settled: bool,
        final_position: Option<&mut Option<MovementPositionSnapshot>>,
        source_boss_use: Option<&mut Option<(EntryFacts, SourceBossLever)>>,
        stations: Option<&StationAdmission>,
        stage_refused: Option<&mut bool>,
    ) -> UseDisposition {
        ComposedFreshAdmission::execute_quest_callback(
            self,
            permit,
            guards,
            required_position,
            actor,
            session,
            map,
            callback,
            key,
            expected_revision,
            cause,
            fence,
            slot,
            observed_world,
            optional_pvp,
            read_only_gate,
            selected_tool,
            scene_publication,
            publication,
            ingress_settled,
            final_position,
            source_boss_use,
            stations,
            stage_refused,
        )
        .await
    }

    fn first_failing<'a>(
        &self,
        map: &BundleMap,
        arg2: (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        conditions: &'a [Condition],
        waits: &BossWaits,
    ) -> Result<(), Option<&'a Condition>> {
        ComposedFreshAdmission::first_failing(self, map, arg2, turn, conditions, waits)
    }

    async fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> Option<()> {
        ComposedFreshAdmission::install_admission_suppressions(
            self, runtime, actor, session, effects,
        )
        .await
    }

    async fn install_dawnport_trial(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        retained: &RetainedNpcVocation,
        formula: &CompiledTrainingFormula,
    ) -> Option<()> {
        ComposedFreshAdmission::install_dawnport_trial(self, actor, session, retained, formula)
            .await
    }

    async fn npc_vocation_fence(
        &self,
        session: GameSessionId,
    ) -> Result<Option<CurrentCharacterGameplayFence>, DurabilityError> {
        ComposedFreshAdmission::npc_vocation_fence(self, session).await
    }

    fn outcome(&self, disposition: UseDisposition) -> UseOutcome {
        crate::gameplay_transport::bundle_chest::outcome(disposition)
    }

    fn prepare_quest_scene_moves<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &'a BundleMap,
        callback: &Callback,
        close: bool,
    ) -> Result<Option<PreparedSceneRelocations<'a>>, UseDisposition> {
        ComposedFreshAdmission::prepare_quest_scene_moves(
            self, runtime, states, map, callback, close,
        )
    }

    async fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        ComposedFreshAdmission::read_admission_effects(self, session).await
    }

    async fn resume_dawnport_departure(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::resume_dawnport_departure(self, actor, session).await
    }

    fn reward_occurrence(&self, mint: RewardClaimMintOutcome) -> [u8; 16] {
        crate::gameplay_transport::bundle_chest::reward_occurrence(mint)
    }

    fn reward_use_unresolved(&self, error: &RewardClaimMintError) -> bool {
        ComposedFreshAdmission::reward_use_unresolved(self, error)
    }

    fn same_authority(
        &self,
        a: &CurrentCharacterGameplayFence,
        b: &CurrentCharacterGameplayFence,
    ) -> bool {
        crate::gameplay_transport::vocation_choice::same_authority(a, b)
    }

    async fn save_spell_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> TrainingSave {
        ComposedFreshAdmission::save_spell_training(self, actor, session, force).await
    }

    fn selected_primal_source_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<Option<u64>, ()> {
        crate::gameplay_transport::primal_callbacks::selected_primal_source_due(
            runtime, states, native, now,
        )
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn source_boss_roster_current(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        source: &SourceBossUse<'_>,
        roster: &SourceBossRoster,
        party: &[CurrentCharacterItemFence],
    ) -> bool {
        ComposedFreshAdmission::source_boss_roster_current(
            self, runtime, actor, source, roster, party,
        )
    }

    fn source_prefix(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        kind: DueKind,
        now: u64,
    ) -> Result<Option<SourcePrefix>, ()> {
        crate::gameplay_transport::rotten_blood_callbacks::source_prefix(
            runtime, states, native, kind, now,
        )
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn activity_connection(&self, session: GameSessionId) -> Option<AdmittedSession> {
        self.activity_runtimes.connection(session)
    }

    fn activity_owners(&self) -> Result<Vec<RegisteredRuntime<'_>>, ()> {
        self.activity_runtimes.activity_owners()
    }

    fn activity_runtime(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Option<RegisteredRuntime<'_>> {
        self.activity_runtimes.get(scope, generation)
    }

    fn boss_room_native_ready(runtime: &ChannelRuntimeV1, definition: &BossRoomDefinition) -> bool {
        super::native_activity::boss_room_native_ready(runtime, definition)
    }

    async fn ensure_activity_template_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        ComposedFreshAdmission::ensure_activity_template_runtime(self, definition).await
    }

    async fn enter_native_boss_activity(
        &self,
        request: ActivityEnterRequest,
        wire: [u8; 32],
    ) -> Result<NativeActivityOutcome, Self::ActivityError> {
        ComposedFreshAdmission::enter_native_boss_activity(self, request, wire).await
    }

    fn log_native_activity_error(command_id: u64, error: Self::ActivityError) {
        oteryn_gameplay_dispatch_activities::gameplay_transport::boss_activity::log_native_activity_error(command_id, error);
    }

    async fn prune_refused_activity_attempts(
        &self,
        policy: ActivityRefusalPrune,
    ) -> Result<(), ()> {
        ComposedFreshAdmission::prune_refused_activity_attempts(self, policy).await
    }

    fn publish_activity_commit(&self, commit: &NativeActivityCommit) -> Result<(), ()> {
        ComposedFreshAdmission::publish_activity_commit(self, commit)
    }

    async fn retry_native_activity(
        &self,
        admitted: AdmittedSession,
        command: u64,
        activity_key: &str,
    ) -> Result<Option<NativeActivityOutcome>, Self::ActivityError> {
        ComposedFreshAdmission::retry_native_activity(self, admitted, command, activity_key).await
    }

    async fn return_native_activity(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        reason: ActivityReturnReason,
    ) -> Result<NativeActivityOutcome, ()> {
        ComposedFreshAdmission::return_native_activity(self, admitted, command_id, reason).await
    }
}
