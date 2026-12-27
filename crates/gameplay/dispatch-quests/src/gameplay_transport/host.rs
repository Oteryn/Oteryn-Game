//! What the quest features use from the rest of the transport.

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
use crate::gameplay_transport::quest_callbacks::annihilator::StationAdmission;
use crate::gameplay_transport::quest_callbacks::court_warlock::{SourceBossRoster, SourceBossUse};
use crate::gameplay_transport::quest_callbacks::scene_items::ScenePublication;
use crate::gameplay_transport::quest_callbacks::scene_items::{PreparedSceneItems, SceneItem};
use crate::gameplay_transport::quest_callbacks::scripts::BossWaits;
use crate::gameplay_transport::quest_callbacks::{CallbackGuards, QuestToolUse};
use crate::gameplay_transport::quest_callbacks::{ObservedWorldCallback, ReadOnlyGate};
use crate::gameplay_transport::raid_live::RaidEffectProgress;
use crate::gameplay_transport::rotten_blood_callbacks::SourcePrefix;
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
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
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
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Raid;
use oteryn_gameplay_quests::quest::quest_scripts::Condition;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Trigger};
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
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

    fn commit_stone_move(
        &self,
        map: &BundleMap,
        movement: StoneMove,
    ) -> impl Future<Output = Option<MovementPositionSnapshot>>;

    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition);

    fn drain_kill_rewards(&self, session: GameSessionId) -> impl Future<Output = DrainOutcome>;

    fn drain_released_boss_clocks(&self) -> impl Future<Output = ()>;

    fn drive_claustrophobic_raid(
        &self,
        firing: [u8; 16],
        raid: Raid,
        now_ms: i64,
        progress: &mut RaidEffectProgress,
    ) -> impl Future<Output = Result<(), ()>>;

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

    fn lock_callback_guards(&self) -> impl Future<Output = CallbackGuards<'_>>;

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

    fn outburst_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal>;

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

    fn primal_template(&self) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal>;

    fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Result<Option<CommandReceipt>, DurabilityError>>;

    fn quest_turn_with<'a, T>(
        &'a self,
        other: &'a tokio::sync::Mutex<T>,
    ) -> impl Future<
        Output = (
            tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
            tokio::sync::MutexGuard<'a, T>,
        ),
    >;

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

    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;

    fn rotten_blood_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal>;

    fn soul_war_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal>;

    fn sparkle(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool;

    fn spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool;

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

    #[allow(clippy::too_many_arguments)]
    fn step_quest_trigger(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        trigger: Trigger,
        binding: Option<(&Callback, u64)>,
        daily_passage_arrival: bool,
    ) -> impl Future<Output = MovementPositionSnapshot>;

    fn tick_primal_pods(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64);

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

    fn use_quest_callback_with_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        tool_use: QuestToolUse<'_>,
    ) -> impl Future<Output = Option<UseOutcome>>;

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

    fn commit_dawnport_trial(
        &self,
        actor: ExactActorRef,
        slot: &mut RevisionSlot,
        retained: &RetainedNpcVocation,
        formula: &dyn BuildFormula,
        level: u32,
    ) -> impl Future<Output = Result<(), CharacterProgressionError>>;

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

    #[allow(clippy::too_many_arguments)]
    fn execute_quest_callback<'a>(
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
    ) -> impl Future<Output = UseDisposition>;

    fn first_failing<'a>(
        &self,
        map: &BundleMap,
        arg2: (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        conditions: &'a [Condition],
        waits: &BossWaits,
    ) -> Result<(), Option<&'a Condition>>;

    fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> impl Future<Output = Option<()>>;

    fn install_dawnport_trial(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        retained: &RetainedNpcVocation,
        formula: &CompiledTrainingFormula,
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

    fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<AdmissionEffects>, ()>>;

    fn resume_dawnport_departure(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn reward_occurrence(&self, mint: RewardClaimMintOutcome) -> [u8; 16];

    fn reward_use_unresolved(&self, error: &RewardClaimMintError) -> bool;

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

    fn source_boss_roster_current(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        source: &SourceBossUse<'_>,
        roster: &SourceBossRoster,
        party: &[CurrentCharacterItemFence],
    ) -> bool;

    fn source_prefix(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        native: &NativeGameplayState,
        kind: DueKind,
        now: u64,
    ) -> Result<Option<SourcePrefix>, ()>;

    fn session_premium_gate(&self, session: GameSessionId) -> impl Future<Output = PremiumGate>;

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
}
