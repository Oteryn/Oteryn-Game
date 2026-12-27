//! What the quest features use from the rest of the transport.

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
use crate::gameplay_transport::quest_callbacks::scene_items::{PreparedSceneItems, SceneItem};
use crate::gameplay_transport::quest_callbacks::scripts::BossWaits;
use crate::gameplay_transport::rotten_blood_callbacks::SourcePrefix;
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
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::cosmetic_item_use::QuestItemCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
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
use oteryn_gameplay_dispatch_core::gameplay_transport::source_volatile_items::SourceVolatileProjection;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::RetainedNpcVocation;
use oteryn_gameplay_encounters::bosses::rotten_blood::RoomPosition;
use oteryn_gameplay_quests::quest::quest_scripts::Condition;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
use oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation;
use std::future::Future;
use std::sync::Arc;

/// The owners of one admission as the quest features use them.
pub struct QuestOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for QuestOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the quest features need from the composed admission. The dispatch implements it.
pub trait QuestHost: ImbuementHost + Sync {
    /// Why the activity owner could not answer; only its own log reads it.
    type ActivityError: Send;

    fn area_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        areas: &[FactArea],
    ) -> impl Future<Output = Option<Arc<MonsterTurnFacts>>>;

    fn callback_content(&self) -> &[Callback];

    fn combat_lock_fact(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = CombatLockFact>;

    fn command_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> impl Future<Output = Option<(SpellLanePermit, Option<bool>)>>;

    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition);

    fn drain_kill_rewards(&self, session: GameSessionId) -> impl Future<Output = DrainOutcome>;

    fn drain_released_boss_clocks(&self) -> impl Future<Output = ()>;

    fn ensure_pinned_source_runtime(
        &self,
        source: PinnedActivitySourceRoom,
        initial_boss: Option<(&str, MovementLocalPosition)>,
        capacity: usize,
    ) -> impl Future<Output = Result<RegisteredRuntime<'_>, ActivityRefusal>>;

    fn final_last_position(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> impl Future<Output = Option<FinalLastPosition>>;

    fn loop_ground(
        &self,
        base: &Arc<WorldBase>,
        index: Option<&ItemDefinitionIndex>,
    ) -> impl Future<Output = Option<Arc<LoopGroundOverlay>>>;

    fn move_loop_item_with_house_capacity(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
        house_capacity_v2: bool,
        binding: Option<HouseMoveBinding<'_>>,
        equipped_slot: Option<u8>,
    ) -> impl Future<Output = LoopMoveResult>;

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    #[allow(clippy::too_many_arguments)]
    fn prepare_scene_item_batch(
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
    ) -> impl Future<Output = Result<PreparedSceneItems, UseDisposition>>;

    fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Result<Option<CommandReceipt>, DurabilityError>>;

    fn refresh_and_apply_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Arc<RegisteredSpellAccessOwner>>;

    fn refresh_herald_rune_fields(&self) -> impl Future<Output = Option<()>>;

    fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<bool>, HolderBusy>>;

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;

    fn probe_loop_move_receipt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<Output = Result<ReceiptOutcome<ItemMoveOutcome>, HolderBusy>>;

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    >;

    fn walkable(&self, runtime: &ChannelRuntimeV1, at: MovementLocalPosition) -> bool;

    fn wire_observation(
        &self,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<WorldSpatialObservation>;

    fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Option<EquipmentSnapshot>>;

    fn checkpoint_timed_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = bool>;

    fn commit_retained_npc_vocation(
        &self,
        slot: &mut RevisionSlot,
        retained: &RetainedNpcVocation,
        formula: &dyn BuildFormula,
    ) -> impl Future<Output = Result<CommittedBuildChange, CharacterProgressionError>>;

    fn committed(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        callback: &Arc<RottenPortalCallback>,
    ) -> Result<(), ()>;

    fn complete_tutorial_islet_admission(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn consume_admitted_respawn(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        session: GameSessionId,
        actor: ExactActorRef,
        decided: Option<&AdmissionPosition>,
    ) -> impl Future<Output = bool>;

    fn first_failing<'a>(
        &self,
        map: &BundleMap,
        arg2: (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        conditions: &'a [Condition],
        waits: &BossWaits,
    ) -> Result<(), Option<&'a Condition>>;

    /// Resolve the durable selection of the World's main areas. `Some` names what differs
    /// permanently between this node's content and the stored World; `None` may be free later.
    fn initialize_cyclopedia_respawn(
        &self,
    ) -> impl Future<Output = Result<(), Option<&'static str>>>;

    fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> impl Future<Output = Option<()>>;

    fn npc_vocation_fence(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<CurrentCharacterGameplayFence>, DurabilityError>>;

    fn outcome(&self, disposition: UseDisposition) -> UseOutcome;

    fn prepare_quest_scene_moves<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &'a BundleMap,
        callback: &Callback,
        close: bool,
    ) -> Result<Option<PreparedSceneRelocations<'a>>, UseDisposition>;

    /// The cast facts of a Character with a class at their returned root revision.
    fn ready_cast_facts(
        &self,
        character_id: CharacterId,
    ) -> impl Future<Output = Option<(CharacterCastFacts, CharacterRevision)>>;

    fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<AdmissionEffects>, ()>>;

    fn reward_occurrence(&self, mint: RewardClaimMintOutcome) -> [u8; 16];

    fn reward_use_unresolved(&self, error: &RewardClaimMintError) -> bool;

    fn run_soulpits(&self, shutdown: &CancellationToken) -> impl Future<Output = RespawnExit>;

    fn same_authority(
        &self,
        a: &CurrentCharacterGameplayFence,
        b: &CurrentCharacterGameplayFence,
    ) -> bool;

    fn save_spell_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = TrainingSave>;

    fn selected_primal_source_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<Option<u64>, ()>;

    fn session_premium_gate(&self, session: GameSessionId) -> impl Future<Output = PremiumGate>;

    fn source_prefix(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        kind: DueKind,
        now: u64,
    ) -> Result<Option<SourcePrefix>, ()>;

    fn activity_connection(&self, session: GameSessionId) -> Option<AdmittedSession>;

    #[allow(clippy::result_unit_err)]
    fn activity_owners(&self) -> Result<Vec<RegisteredRuntime<'_>>, ()>;

    fn activity_runtime(
        &self,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Option<RegisteredRuntime<'_>>;

    fn boss_room_native_ready(runtime: &ChannelRuntimeV1, definition: &BossRoomDefinition) -> bool;

    fn ensure_activity_template_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> impl Future<Output = Result<(), ActivityRefusal>>;

    fn enter_native_boss_activity(
        &self,
        request: ActivityEnterRequest,
        wire: [u8; 32],
    ) -> impl Future<Output = Result<NativeActivityOutcome, Self::ActivityError>>;

    fn log_native_activity_error(command_id: u64, error: Self::ActivityError);

    fn prune_refused_activity_attempts(
        &self,
        policy: ActivityRefusalPrune,
    ) -> impl Future<Output = Result<(), ()>>;

    #[allow(clippy::result_unit_err)]
    fn publish_activity_commit(&self, commit: &NativeActivityCommit) -> Result<(), ()>;

    fn retry_native_activity(
        &self,
        admitted: AdmittedSession,
        command: u64,
        activity_key: &str,
    ) -> impl Future<Output = Result<Option<NativeActivityOutcome>, Self::ActivityError>>;

    fn return_native_activity(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        reason: ActivityReturnReason,
    ) -> impl Future<Output = Result<NativeActivityOutcome, ()>>;

    fn home_temple(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Option<MovementLocalPosition>>;

    fn weapon_roll(
        &self,
        root: Option<[u8; 32]>,
        command: CommandRef,
        target: u64,
        attack: i32,
    ) -> bool;

    fn create_source_pod(
        &self,
        projection: &SourceVolatileProjection,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<u64>;

    fn emit_source_pod_effect(
        &self,
        projection: &SourceVolatileProjection,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
        effect: u16,
    ) -> bool;

    fn source_volatile_projection(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<Arc<SourceVolatileProjection>>;

    fn world_clock_utc_ms(&self) -> Option<u64>;

    fn activity_source_room(
        &self,
        source: PinnedActivitySourceRoom,
    ) -> Option<&QualifiedNativeEntryRoom>;

    fn activity_template(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<&QualifiedActivityRoomTemplate>;

    fn offered_capability_set(&self) -> &'static [OfferedCapability];

    fn return_source_boss_exit(
        &self,
        admitted: AdmittedSession,
        proof: SourceBossExitProof,
    ) -> impl Future<Output = Result<NativeActivityOutcome, ()>>;

    fn bigfoot_tool_feedback(
        &self,
        request: QuestItemCommand,
        tool: &str,
        views: Option<&SessionItemView>,
        used_on: &oteryn_protocol_oteryn::world_object::MapUseTarget,
        target: Option<ItemKey>,
        inventory: &ItemUseInventory,
    ) -> impl Future<Output = Result<Option<UseDisposition>, ()>>;

    fn fluid_pour_target(
        &self,
        map: &BundleMap,
        callbacks: &[Callback],
        position: SpellTargetPosition,
    ) -> Option<WorldObjectTarget>;

    fn is_destroy_weapon(&self, item_id: u32) -> bool;

    fn item_id(&self, definition: &TypedDefinitionRef) -> Option<u32>;

    fn near(&self, a: RoomPosition, b: RoomPosition, r: u32) -> bool;

    fn commit_quest_travel(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        proof: DepartureProof,
        arrival: PendingArrival,
        capture: &TravelCapture,
    ) -> impl Future<Output = Option<Result<Option<PendingArrival>, CharacterProgressionError>>>;

    fn step_reward_is_current(
        &self,
        step: &PendingStepPublication,
        states: &ChannelSpellStates,
    ) -> bool;

    fn commit_step_reward<P: SourceStepCommitProof>(
        &self,
        step: &mut PendingStepPublication,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        proof: P,
    ) -> Result<bool, P>;
}
