//! Everything that the movement uses from the rest of the transport. The other files of this
//! feature name no module outside it, except in tests.
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::CheckoutResult;
use crate::durability::character_equipment::{EquipmentSnapshot, MovementEquipmentSnapshot};
use crate::durability::character_gameplay_state::CurrentCharacterGameplayFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::logout::LogoutZones;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::OwnerCopies;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_admission::QuestSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::wire_position::WirePositionFrame;
use oteryn_gameplay_quests::tutorial::TutorialEvent;
use oteryn_protocol_oteryn::channel_switch::SwitchLock;
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::Instant;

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
pub trait MovementHost: Sync {
    /// Always locked after `runtime`, never before.
    fn spell_states(&self) -> &Mutex<ChannelSpellStates>;
    /// Always locked after the spell states, never before.
    fn attack(&self) -> &Mutex<ChannelAttackStates>;
    fn owner_copies(&self) -> &OwnerCopies;
    fn admit_world_action(&self, actor: ExactActorRef) -> bool;
    fn apply_monster_trap_steps(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        map: &BundleMap,
        now: u64,
    );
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
        fence: QuestSession,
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
    fn optional_spell_lane_permit(&self) -> impl Future<Output = Option<SpellLanePermit>>;
    /// One step after the checks of the tutorial.
    fn ordinary_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<MovementPositionSnapshot>,
        witness: Option<MovementWitness>,
    ) -> impl Future<Output = (StepOutcome, Option<Duration>)>;
    fn owner_now(&self) -> SemanticTimeMicros;
    fn player_trade_open(&self, session: GameSessionId) -> bool;
    fn player_trade_transitioning(&self, session: GameSessionId) -> bool;
    /// The worn equipment as the stored rows show it.
    fn read_current_equipment(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Option<EquipmentSnapshot>>;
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
}
