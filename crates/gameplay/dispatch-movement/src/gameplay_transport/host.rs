//! Everything that the movement uses from the rest of the transport. The other files of this
//! feature name no module outside it, except in tests.
use crate::content::PlacementRef;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::QualifiedActivityRoomTemplate;
use crate::content::bosses::activity_template::herald::HeraldRedFloors;
use crate::content::daily_reward::DailyRewardContent;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::CheckoutResult;
use crate::durability::DurabilityError;
use crate::durability::channel_batch::{ConditionValue, SaveSession};
use crate::durability::character_death::PlayerDeathOccurrence;
use crate::durability::character_equipment::{EquipmentSnapshot, MovementEquipmentSnapshot};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::imbuement::ImbuementElapsed;
use crate::durability::item_loop_move::MailInboxRead;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::mail::MailPostTarget;
use crate::durability::quest_state::collect_outcome::CollectProbe;
use crate::durability::spell_item_transaction::{
    PlayerStepRead, StandingTileRead, StandingTileWrite,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{CheckoutOutcome, HolderBusy};
use crate::foundation::CommandRef;
use crate::foundation::LocalPosition;
use crate::foundation::ScopeOwnershipGeneration;
use crate::foundation::VisibleRuntimeCorpse;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::map::boot::BundleMap;
use crate::map::floor::CellBlocker;
use crate::map::overlay::TilePos;
use crate::movement::{CardinalStep, MovementError};
use crate::spell::Vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::field_step_ingress::{
    PlayerFieldContact, StepFieldEntry, StepFieldReceipt,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;
use oteryn_gameplay_dispatch_core::gameplay_transport::container_view::ContainerObservation;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::field_removal::PendingFieldRemoval;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
use oteryn_gameplay_dispatch_core::gameplay_transport::logout::LogoutZones;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::elemental_arrival::PendingElementalArrival;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::OwnerCopies;
use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::pale_count::PaleCountAccess;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::ItemMutationReceipt;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::RetainedNpcVocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::wire_position::WirePositionFrame;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::tutorial::TutorialEvent;
use oteryn_gameplay_world::world_runtime::LocalObjectRuntime;
use oteryn_protocol_oteryn::channel_switch::SwitchLock;
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::any::Any;
use std::future::Future;
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::time::Instant;

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{holder_wait_guarded, repeatable_read_refusal};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{command_refused, flag_checkout, park_command, transient_preparation};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{fixture_checkout, item_command_retry_deadline};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{ReceiptOutcome, ReceiptReadFailure, record_committed, record_unresolved};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{Trap, transform_trap, trap};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::monsters::settle_authored_monster_puzzles;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::note_creature_step;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{COMMAND_HOLDER_WINDOW, operation_deadline, within_operation, without_command_parking};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::qualified_protection_zone;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::actor_movement::prepare_bundle_player_step;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::node_metrics::{RuntimeUser, wait_runtime};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::{PendingStepPublication, PublicationKind, RewardStepReceipt, StepCallback, StepDrainError, StepPublications, movement_failure, unmoved_step_at_deadline};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::blocking::BlockedStepLog;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{ghost_swimming_blocked, snow_at, swimming_at};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::qualifies_source;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionOwners, flag_busy, item_fence_of, quest_callbacks, report_checkout_failure, spell_item_durability_error, without_holder_wait};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::sees;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::LoopMoveResult;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{LaneGroundError, SourceRelocationControlLost, retryable_move_error};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::map_door::doorway_occupied;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::{PlayerDoorAccess, player_bundle_doors};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{SnowDeparture, command_movement_policy, movement_policy_outcome};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::door::{DOORWAY_DOORS, DepartedDoorway};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{MapHandleTarget, placement_key_for_target, resolve_map_handle};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionRetryBudget, LaneStepError, checkout_outcome, flag_lane_checkout, operator_event, park_step};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmissionRefusal, AdmittedSession, StepOutcome, UseCommand, UseOutcome};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::creature_push::PUSH_DELAY;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::WornEquipmentSpeed;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::logout::LogoutReply;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::MovementWitness;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::{TileEntries, tile_entries, tile_position, transform};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::vitals::take_life;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{MapTargetRefusal, MapViewSource, resolve_map_target};
pub(crate) use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, StepDirection, StepDisposition,
};

/// The owners of one admission as the movement uses them.
pub struct MovementOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for MovementOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the movement needs from owners that the core does not hold. The dispatch implements it.
pub trait MovementHost: ImbuementHost + Sync {
    /// A player's entry into the field of another player, before its effect is recorded.
    type FieldEntry: StepFieldEntry;
    /// The recorded effect of that entry until the step installs it.
    type PlayerField: StepFieldReceipt;

    /// Always locked after `runtime`, never before.
    fn spell_states(&self) -> &Mutex<ChannelSpellStates>;
    /// Always locked after the spell states, never before.
    fn attack(&self) -> &Mutex<ChannelAttackStates>;
    fn owner_copies(&self) -> &OwnerCopies;
    fn admit_world_action(&self, actor: ExactActorRef) -> bool;
    fn begin_actor_step_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
    ) -> impl Future<Output = Option<Instant>>;
    fn bundle_map(&self) -> Option<&BundleMap>;
    fn close_chat_out_of_range(&self, runtime: &ChannelRuntimeV1, session: GameSessionId);
    fn encounter_blocks_channel_switch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool;
    fn ensure_source_map_initialized(&self) -> impl Future<Output = bool>;
    /// The speed of the worn equipment that `read` shows.
    fn equipment_delta(
        &self,
        read: &MovementEquipmentSnapshot,
        source: &NativeGameplayState,
    ) -> Option<WornEquipmentSpeed>;
    /// Saves the items of the session and grants the kit of the tutorial.
    fn grant_tutorial_kit(
        &self,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> impl Future<Output = ()>;
    fn logout_in_fight(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        in_protection_zone: Option<bool>,
    ) -> impl Future<Output = Option<u32>>;
    fn logout_session_as(
        &self,
        admitted: AdmittedSession,
        channel_switch: bool,
    ) -> impl Future<Output = Result<LogoutReply, SwitchLock>>;
    fn logout_zones(&self, actor: ExactActorRef) -> impl Future<Output = Option<LogoutZones>>;
    fn newhaven_travel_held(&self, session: GameSessionId) -> bool;
    fn queued_spell_lane_permit(&self) -> impl Future<Output = Option<SpellLanePermit>>;
    fn owner_now(&self) -> SemanticTimeMicros;
    fn player_trade_open(&self, session: GameSessionId) -> bool;
    fn player_trade_transitioning(&self, session: GameSessionId) -> bool;
    fn reconcile_tutorial_position_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
        cell: MovementLocalPosition,
    ) -> impl Future<Output = Result<(), LaneStepError>>;
    fn record_actor_step_deadline_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
        due: Option<Instant>,
    ) -> impl Future<Output = ()>;
    fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;
    fn send_server_message(&self, session: GameSessionId, message: ServerMessage);
    /// Whether the session travels to or from another place now.
    fn session_in_transition(&self, session: GameSessionId) -> bool;
    fn source_boss_exit_after_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        moved_to: Option<WorldSpatialObservation>,
    ) -> impl Future<Output = ()>;
    fn speaker_name(&self, session: GameSessionId) -> Option<String>;
    fn try_spell_lane_permit(&self) -> impl Future<Output = CheckoutResult<SpellLanePermit>>;
    fn tutorial_cell(&self, cell: MovementLocalPosition) -> bool;
    fn tutorial_enabled(&self) -> impl Future<Output = bool>;
    /// Whether the event is recorded.
    fn tutorial_event_recorded(
        &self,
        fence: CurrentCharacterGameplayFence,
        event: TutorialEvent,
    ) -> impl Future<Output = bool>;
    fn tutorial_notice(&self, session: GameSessionId, notice: TutorialNotice);
    fn tutorial_step_owes_progress(
        &self,
        session: GameSessionId,
        cell: MovementLocalPosition,
    ) -> bool;
    /// Whether no choice of a vocation is open.
    fn tutorial_vocation_settled(&self, session: GameSessionId) -> bool;
    fn wire_position_frame(&self, runtime: &ChannelRuntimeV1) -> Option<WirePositionFrame>;
    fn callback_content(&self) -> &[Callback];
    /// The chest placement that `placement` names, if any.
    fn chest_target(&self, placement: &[u8]) -> Option<&PlacementRef>;
    fn daily_content(&self) -> Option<(&NativeGameplayState, &'static DailyRewardContent)>;
    fn items_saved_for_steps_near(
        &self,
        session: GameSessionId,
        spot: TilePos,
    ) -> impl Future<Output = bool>;
    /// `inner` and the protection zones, which a combat lock closes.
    fn pvp_blocker<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        blocked: bool,
    ) -> impl CellBlocker + 'b;
    fn refresh_pvp_locks_result(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> impl Future<Output = Result<(), DurabilityError>>;
    fn runtime_floor(&self, floor: i16) -> i16;
    fn step_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = MovementPositionSnapshot>;
    /// Waits for the open commit of the actor.
    fn await_pending_commit(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        kind: &str,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = Result<(), HolderBusy>>;
    /// The callback that owns the blocked source at `position`, with its placement.
    fn blocked_step<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        position: MovementLocalPosition,
    ) -> Option<(&'b Callback, u64)>;
    fn blocked_step_destination(&self, callback: &Callback) -> Option<MovementLocalPosition>;
    fn cake_errand_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = ()>;
    /// `inner` and the sources whose route a quest callback owns.
    fn callback_portals<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        blocked: Option<(MovementLocalPosition, &'b Callback, u64)>,
    ) -> impl CellBlocker + 'b;
    fn citizen_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = Result<MovementPositionSnapshot, HolderBusy>>;
    fn cyclopedia_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = ()>;
    fn daily_variant_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = Option<MovementPositionSnapshot>>;
    fn dawnport_trial_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        retained: Option<Box<RetainedNpcVocation>>,
    ) -> impl Future<Output = Option<()>>;
    fn drain_herald_floor_reset(&self, permit: &SpellLanePermit) -> impl Future<Output = bool>;
    fn echo_warden_step_in(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now_ms: u64,
    ) -> impl Future<Output = ()>;
    fn eject_erayo_visitor(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        map: &BundleMap,
        blocker: &dyn CellBlocker,
    ) -> Result<MovementPositionSnapshot, MovementError>;
    fn erayo_ring(&self, session: GameSessionId) -> impl Future<Output = Result<bool, ()>>;
    fn erayo_stairs(&self) -> MovementLocalPosition;
    fn herald_activity_room(&self) -> impl Future<Output = Option<&QualifiedActivityRoomTemplate>>;
    fn is_erayo_hut_approach(&self, map: &BundleMap, origin: MovementLocalPosition) -> bool;
    fn is_mimar_floor_step(&self, origin: MovementLocalPosition, direction: CardinalStep) -> bool;
    fn is_reward_gate_cell(&self, at: MovementLocalPosition) -> bool;
    fn make_believe_awaits_arrival(
        &self,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> bool;
    /// `inner` and the lair of the Pale Count while it is closed for a step from `from`.
    fn pale_count_blocker<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        access: Option<PaleCountAccess>,
        generation: ScopeOwnershipGeneration,
        from: Option<MovementLocalPosition>,
        party_walkthrough: bool,
    ) -> impl CellBlocker + 'b;
    fn primal_pods_step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now_ms: u64,
    );
    fn primal_step_in(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        committed: MovementPositionSnapshot,
        now: u64,
    ) -> impl Future<Output = ()>;
    fn refresh_cyclopedia_speed(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Option<u16>>;
    fn refresh_pvp_locks_for_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> impl Future<Output = Result<(), DurabilityError>>;
    fn resolve_rotten_movement_callbacks(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<bool, HolderBusy>>;
    fn resume_dawnport_departure(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;
    /// Returns the actor to `origin` when the callback of its blocked source did not run.
    fn rollback_blocked_quest_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        callback: &Callback,
    ) -> impl Future<Output = MovementPositionSnapshot>;
    fn rotten_blood_step_in(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        committed: MovementPositionSnapshot,
        now: u64,
    ) -> impl Future<Output = ()>;
    fn soul_war_committed_step(
        &self,
        step: &mut PendingStepPublication,
    ) -> impl Future<Output = Result<(), HolderBusy>>;
    fn soulpit_lobby_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = MovementPositionSnapshot>;
    fn source_boss_publishing(&self, session: GameSessionId) -> bool;
    fn spell_lane_permit(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn stage_herald_red_floor_step(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        source: HeraldRedFloors,
        actor: ExactActorRef,
        session: GameSessionId,
        step: MovementPositionSnapshot,
    ) -> bool;
    fn step_blocked_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        binding: (&Callback, u64),
    ) -> impl Future<Output = MovementPositionSnapshot>;
    #[allow(
        clippy::too_many_arguments,
        reason = "capture the actual field, actor and room owners"
    )]
    fn capture_field_entry(
        room: &QualifiedNativeEntryRoom,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &LocalObjectRuntime,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        now_us: u64,
        contact: PlayerFieldContact,
    ) -> Result<Self::FieldEntry, DurabilityError>;
    /// Records the effect of the entry in the transaction of the step.
    fn record_field_entry(
        &self,
        entry: &Self::FieldEntry,
        tx: &mut Type2Transaction<'_>,
        write: &StandingTileWrite<'_>,
        step: &PlayerStepRead,
        room: &QualifiedNativeEntryRoom,
        mint_death: fn() -> Option<PlayerDeathOccurrence>,
    ) -> impl Future<Output = Result<Option<Self::PlayerField>, DurabilityError>> + Send;
    fn park_field_removal(pending: PendingFieldRemoval) -> Box<dyn Any + Send>;
    fn park_player_field(pending: Self::PlayerField) -> Box<dyn Any + Send>;
    /// Retains the committed step for the Spite listener.
    #[allow(clippy::result_unit_err)]
    fn stage_spite_step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: MovementPositionSnapshot,
    ) -> Result<(), ()>;
    /// The same with the Items that the step already read at its destination.
    #[allow(clippy::result_unit_err)]
    fn stage_spite_step_from_read(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: MovementPositionSnapshot,
        read: &StandingTileRead,
    ) -> Result<(), ()>;
    fn step_grizzly_boss(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> impl Future<Output = MovementPositionSnapshot>;
    fn wait_source_boss_publication(&self, session: GameSessionId) -> impl Future<Output = bool>;
    fn wire_observation(
        &self,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<WorldSpatialObservation>;
    fn checkpoint_equipment_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = Result<(), ClockCheckpointError>>;
    fn commit_moved_imbuements(&self, session: GameSessionId, removed: &[[u8; 16]]);
    fn equipment_move_imbuement_debits(
        &self,
        session: GameSessionId,
        removed: &[[u8; 16]],
    ) -> Vec<ImbuementElapsed>;
    fn refresh_clock_equipment_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        house: bool,
    ) -> impl Future<Output = Result<bool, ClockCheckpointError>>;
    fn task_board_lane_after_kills(
        &self,
    ) -> impl Future<Output = CheckoutOutcome<Option<SpellLanePermit>>>;
    /// The connection of the session in an activity room.
    fn activity_connection(&self, session: GameSessionId) -> Option<AdmittedSession>;
    fn at_locker(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = bool>;
    fn background_start(&self, lane: &'static str, len: usize) -> usize;
    fn background_unit<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output>;
    fn collect_probe(&self, command: &UseCommand) -> Option<Arc<CollectProbe>>;
    fn has_pending_quest_callback(&self, session: GameSessionId) -> bool;
    fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt);
    fn observe_browse_field(
        &self,
        actor: ExactActorRef,
        fence: Option<CurrentCharacterItemFence>,
        key: ItemKey,
    ) -> impl Future<Output = Option<ContainerObservation>>;
    fn observe_browse_field_with_retry(
        &self,
        actor: ExactActorRef,
        fence: Option<CurrentCharacterItemFence>,
        key: ItemKey,
    ) -> impl Future<Output = Option<ContainerObservation>>;
    fn observe_inbox(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        requested: MailInboxRead,
    ) -> impl Future<Output = Option<ContainerObservation>>;
    fn park_elemental_arrival(pending: PendingElementalArrival) -> Box<dyn Any + Send>;
    fn post_moved(
        &self,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        item: [u8; 16],
        mailbox: MailPostTarget,
    ) -> impl Future<Output = Option<LoopMoveResult>>;
    fn publish_quest_ground_add(
        &self,
        map: &BundleMap,
        at: TilePos,
        item: Option<&str>,
        subtype: u8,
    );
    fn quest_after_move(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<Output = bool>;
    fn queued_spell_lane(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;
    fn refresh_terrain_tools(&self) -> impl Future<Output = ()>;
    fn schedule_quest_refresh(&self, session: GameSessionId);

    fn bound_corpse_for_key(
        &self,
        runtime: &ChannelRuntimeV1,
        key: ItemKey,
    ) -> Option<VisibleRuntimeCorpse>;

    fn carried_up_to(
        &self,
        journal: &ChannelJournal,
        saved: SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Option<(Arc<ItemUseInventory>, u64)>>;

    fn carries_a_collection(&self, carried: &ItemUseInventory) -> bool;

    fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> impl Future<Output = Option<()>>;

    fn owner_ms(&self) -> u64;

    fn load_proficiency_equipment(
        &self,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
    ) -> impl Future<Output = Result<(), ClockCheckpointError>>;
    /// The weapon of the proficiency, its defence and its shield modifier.
    fn equipped_proficiency_defense(
        &self,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
    ) -> Option<(Option<String>, i32, i32)>;
    fn install_proficiency_equipment(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
    ) -> impl Future<Output = Option<()>>;
    fn install_house_proficiency_equipment(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        equipment: &EquipmentSnapshot,
    ) -> impl Future<Output = Option<()>>;

    fn vocation_key(&self, vocation: Vocation) -> &'static str;

    fn has_pending_paid_quest_callback(&self, session: GameSessionId) -> bool;

    /// The street tile of the House with this key.
    fn house_entrance(&self, key: &str) -> Option<LocalPosition>;

    /// The key of the House with this source identity on the map.
    fn source_house_key(&self, id: u32) -> Option<&'static str>;

    fn present_conditions(
        &self,
        actor: ExactActorRef,
        session: SaveSession,
    ) -> impl Future<Output = Option<ConditionValue>>;

    fn claims_use(&self, map: &BundleMap, position: TilePos, key: u64) -> bool;

    fn commit_agent_jam(
        &self,
        permit: &SpellLanePermit,
        command: UseCommand,
        tool: [u8; 16],
        intent: Vec<u8>,
    ) -> impl Future<Output = Result<UseOutcome, Option<HolderBusy>>>;
}
