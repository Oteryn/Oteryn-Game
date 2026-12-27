//! What the quest features use from the rest of the transport.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::{PinnedActivitySourceRoom, QualifiedActivityRoomTemplate};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::{CheckoutResult, DurabilityError, HolderBusy};
use crate::durability::activity_handoff::{ActivityEnterRequest, ActivityRefusal, ActivityReturnReason};
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::command_replay::CommandReceipt;
use crate::durability::item_loop_move::HouseMoveBinding;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::monster_turn_facts::{FactArea, MonsterTurnFacts};
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::domain::premium::PremiumGate;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot, RuntimeScopeRefV1};
use crate::gameplay_transport::quest_callbacks::{CallbackGuards, QuestToolUse};
use crate::gameplay_transport::quest_callbacks::scene_items::{PreparedSceneItems, SceneItem};
use crate::gameplay_transport::quest_callbacks::scripts::{BossWaits, Guards};
use crate::gameplay_transport::raid_live::RaidEffectProgress;
use crate::map::WorldBase;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::{ActivityRefusalPrune, RegisteredRuntime};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::{NativeActivityCommit, NativeActivityOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::StoneMove;
use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::CombatLockFact;
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{LoopMove, LoopMoveResult};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::DrainOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundOverlay;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{Running, Turn};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Run;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::RegisteredSpellAccessOwner;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Raid;
use oteryn_gameplay_quests::quest::quest_scripts::Script;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, Trigger};
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation;
use std::sync::Arc;
use std::future::Future;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};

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

    fn admits(
        &self,
        map: &BundleMap,
        arg2: Guards<'_, '_>,
        turn: &Turn,
        script: &Script,
        waits: &BossWaits,
    ) -> bool;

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

    fn play(&self, arg1: Guards<'_, '_>, map: &BundleMap, running: Running);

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

    fn relocate_trial_players(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &Run,
        destination: Position,
    ) -> bool;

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

    fn step_dynamic_quest_portal(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = MovementPositionSnapshot>;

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
