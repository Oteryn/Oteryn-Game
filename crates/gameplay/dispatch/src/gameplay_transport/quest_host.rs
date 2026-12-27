//! Gives `oteryn-gameplay-dispatch-quests` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use super::cyclopedia::RespawnInitRefusal;
use super::paced_movement::PendingStepReward;
use super::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom, QualifiedActivityRoomTemplate,
};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::premium::PremiumGate;
use crate::domain::{CharacterId, CharacterRevision};
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use crate::durability::activity_handoff::{
    ActivityEnterRequest, ActivityRefusal, ActivityReturnReason,
};
use crate::durability::character_build::{BuildFormula, CommittedBuildChange};
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::command_replay::CommandReceipt;
use crate::durability::creature_source_items::RottenPortalCallback;
use crate::durability::item_loop_move::HouseMoveBinding;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::monster_turn_facts::{FactArea, MonsterTurnFacts};
use crate::durability::npc_travel::PendingArrival;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::reward_claim_mint::{RewardClaimMintError, RewardClaimMintOutcome};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{CheckoutResult, DurabilityError, HolderBusy};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
    RuntimeScopeRefV1, SourceStepCommitProof,
};
use crate::map::WorldBase;
use crate::map::boot::BundleMap;
use crate::map::floor::PreparedSceneRelocations;
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use crate::spell::cast::CharacterCastFacts;
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{
    ActivityRefusalPrune, RegisteredRuntime,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::CombatLockFact;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::cosmetic_item_use::QuestItemCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{LoopMove, LoopMoveResult};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{ItemKey, SessionItemView};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundOverlay;
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{
    NativeActivityCommit, NativeActivityOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::catalogue::teleport::DepartureProof;
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_travel::TravelCapture;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::PendingStepPublication;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::DueKind;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_boss_exit::SourceBossExitProof;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::RetainedNpcVocation;
use oteryn_gameplay_dispatch_quests::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::{
    PreparedSceneItems, SceneItem,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::BossWaits;
use oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_callbacks::SourcePrefix;
use oteryn_gameplay_encounters::bosses::rotten_blood::RoomPosition;
use oteryn_gameplay_quests::quest::quest_scripts::Condition;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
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

    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        ComposedFreshAdmission::complete_consumable(self, command, disposition);
    }

    async fn drain_kill_rewards(&self, session: GameSessionId) -> DrainOutcome {
        ComposedFreshAdmission::drain_kill_rewards(self, session).await
    }

    async fn drain_released_boss_clocks(&self) {
        ComposedFreshAdmission::drain_released_boss_clocks(self).await;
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

    async fn commit_retained_npc_vocation(
        &self,
        slot: &mut RevisionSlot,
        retained: &RetainedNpcVocation,
        formula: &dyn BuildFormula,
    ) -> Result<CommittedBuildChange, CharacterProgressionError> {
        crate::gameplay_transport::vocation_choice::commit_retained_npc_vocation(
            slot,
            self.root,
            self.character,
            self.holder,
            retained,
            formula,
        )
        .await
    }

    fn committed(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        callback: &Arc<RottenPortalCallback>,
    ) -> Result<(), ()> {
        crate::gameplay_transport::rotten_blood_callbacks::committed(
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

    async fn initialize_cyclopedia_respawn(&self) -> Result<(), Option<&'static str>> {
        ComposedFreshAdmission::initialize_cyclopedia_respawn(self)
            .await
            .map_err(|refusal| match refusal {
                RespawnInitRefusal::Retry => None,
                RespawnInitRefusal::Permanent(reason) => Some(reason),
            })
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

    async fn ready_cast_facts(
        &self,
        character_id: CharacterId,
    ) -> Option<(CharacterCastFacts, CharacterRevision)> {
        let CastFactsLoad::Ready {
            facts,
            character_revision,
        } = load_character_cast_facts(self.root, self.character, character_id).await
        else {
            return None;
        };
        Some((facts, character_revision))
    }

    async fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        ComposedFreshAdmission::read_admission_effects(self, session).await
    }

    fn reward_occurrence(&self, mint: RewardClaimMintOutcome) -> [u8; 16] {
        crate::gameplay_transport::bundle_chest::reward_occurrence(mint)
    }

    fn reward_use_unresolved(&self, error: &RewardClaimMintError) -> bool {
        ComposedFreshAdmission::reward_use_unresolved(self, error)
    }

    async fn run_soulpits(&self, shutdown: &CancellationToken) -> RespawnExit {
        ComposedFreshAdmission::run_soulpits(self, shutdown).await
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
        oteryn_gameplay_dispatch_monsters::gameplay_transport::primal_callbacks::selected_primal_source_due(
            runtime, states, native, now,
        )
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn source_prefix(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        kind: DueKind,
        now: u64,
    ) -> Result<Option<SourcePrefix>, ()> {
        oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::source_prefix(
            runtime, states, native, kind, now,
        )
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

    async fn home_temple(&self, session: GameSessionId) -> Option<MovementLocalPosition> {
        ComposedFreshAdmission::home_temple(self, session).await
    }

    fn weapon_roll(
        &self,
        root: Option<[u8; 32]>,
        command: CommandRef,
        target: u64,
        attack: i32,
    ) -> bool {
        crate::gameplay_transport::quest_callbacks::weapon_roll(root, command, target, attack)
    }

    fn create_source_pod(
        &self,
        projection: &super::source_volatile_items::SourceVolatileProjection,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<u64> {
        super::source_volatile_items::SourceVolatileProjectionOwner::create_pod(
            projection, self, runtime, position,
        )
    }

    fn emit_source_pod_effect(
        &self,
        projection: &super::source_volatile_items::SourceVolatileProjection,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
        effect: u16,
    ) -> bool {
        super::source_volatile_items::SourceVolatileProjectionOwner::emit_effect(
            projection, self, runtime, position, effect,
        )
    }

    fn source_volatile_projection(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<Arc<super::source_volatile_items::SourceVolatileProjection>> {
        ComposedFreshAdmission::source_volatile_projection(self, runtime)
    }

    fn world_clock_utc_ms(&self) -> Option<u64> {
        super::connection::FreshAdmissionAuthority::world_clock_utc_ms(self)
    }

    fn activity_source_room(
        &self,
        source: PinnedActivitySourceRoom,
    ) -> Option<&QualifiedNativeEntryRoom> {
        self.activity_runtimes.source_room(source)
    }

    fn activity_template(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<&QualifiedActivityRoomTemplate> {
        self.activity_runtimes.template(key, revision)
    }

    fn offered_capability_set(&self) -> &'static [OfferedCapability] {
        super::connection::authority::FreshAdmissionAuthority::offered_capabilities(self)
    }

    async fn return_source_boss_exit(
        &self,
        admitted: AdmittedSession,
        proof: SourceBossExitProof,
    ) -> Result<NativeActivityOutcome, ()> {
        ComposedFreshAdmission::return_source_boss_exit(self, admitted, proof).await
    }

    async fn bigfoot_tool_feedback(
        &self,
        request: QuestItemCommand,
        tool: &str,
        views: Option<&SessionItemView>,
        used_on: &oteryn_protocol_oteryn::world_object::MapUseTarget,
        target: Option<ItemKey>,
        inventory: &ItemUseInventory,
    ) -> Result<Option<UseDisposition>, ()> {
        ComposedFreshAdmission::bigfoot_tool_feedback(
            self, request, tool, views, used_on, target, inventory,
        )
        .await
    }

    fn fluid_pour_target(
        &self,
        map: &BundleMap,
        callbacks: &[Callback],
        position: SpellTargetPosition,
    ) -> Option<WorldObjectTarget> {
        oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::fluid_pour_target(
            map, callbacks, position,
        )
    }

    fn is_destroy_weapon(&self, item_id: u32) -> bool {
        oteryn_gameplay_dispatch_house::gameplay_transport::house_furnishing::is_destroy_weapon(
            item_id,
        )
    }

    fn item_id(&self, definition: &TypedDefinitionRef) -> Option<u32> {
        oteryn_gameplay_dispatch_house::gameplay_transport::house_destroy::item_id(definition)
    }

    fn near(&self, a: RoomPosition, b: RoomPosition, r: u32) -> bool {
        oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::near(a, b, r)
    }

    async fn commit_quest_travel(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        proof: DepartureProof,
        arrival: PendingArrival,
        capture: &TravelCapture,
    ) -> Option<Result<Option<PendingArrival>, CharacterProgressionError>> {
        super::npc_command::catalogue::teleport::commit(self, actor, fence, proof, arrival, capture)
            .await
    }

    fn step_reward_is_current(
        &self,
        step: &PendingStepPublication,
        states: &ChannelSpellStates,
    ) -> bool {
        step.reward_is_current(self, states)
    }

    fn commit_step_reward<P: SourceStepCommitProof>(
        &self,
        step: &mut PendingStepPublication,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        proof: P,
    ) -> Result<bool, P> {
        step.commit_reward(&self.movement(), runtime, states, proof)
    }
}
