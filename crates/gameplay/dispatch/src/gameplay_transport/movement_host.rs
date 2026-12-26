//! Gives `oteryn-gameplay-dispatch-movement` the owners it needs.
use super::ComposedFreshAdmission;
use super::LaneStepError;
use super::actor_spell::ChannelSpellStates;
use super::attack::ChannelAttackStates;
use super::connection::UseCommand;
use super::connection::{AdmittedSession, StepOutcome};
use super::equipment_move::equipment_effects_owner::WornEquipmentSpeed;
use super::item_move::LoopMoveResult;
use super::item_view::ItemKey;
use super::logout::{LogoutReply, LogoutZones};
use super::loop_move::{
    LaneGroundError, LoopGroundOverlay, SourceItemOrigin, SourceRelocationControlLost,
};
use super::owner_copy::OwnerCopies;
use super::paced_movement::MovementWitness;
use super::wire_position::WirePositionFrame;
use super::world_spatial::StepDirection;
use crate::content::PlacementRef;
use crate::content::daily_reward::DailyRewardContent;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::CheckoutResult;
use crate::durability::DurabilityError;
use crate::durability::character_equipment::{EquipmentSnapshot, MovementEquipmentSnapshot};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::map::WorldBase;
use crate::map::boot::BundleMap;
use crate::map::floor::CellBlocker;
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_movement::gameplay_transport::host::{MovementHost, MovementOwner};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::tutorial::TutorialEvent;
use oteryn_protocol_oteryn::channel_switch::SwitchLock;
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::Instant;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn movement(&self) -> MovementOwner<'_, 'a, 'f, 's, Self> {
        MovementOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl MovementHost for ComposedFreshAdmission<'_, '_, '_> {
    fn spell_states(&self) -> &Mutex<ChannelSpellStates> {
        &self.states.spell_states
    }

    fn attack(&self) -> &Mutex<ChannelAttackStates> {
        &self.states.attack
    }

    fn owner_copies(&self) -> &OwnerCopies {
        &self.states.owner_copies
    }

    fn admit_world_action(&self, actor: ExactActorRef) -> bool {
        self.states
            .world_gate
            .lock()
            .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
    }

    fn apply_monster_trap_steps(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        map: &BundleMap,
        now: u64,
    ) {
        super::paced_movement::monster_trap::apply_monster_trap_steps(
            runtime, states, attack, map, now,
        );
    }

    async fn begin_actor_step_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
    ) -> Option<Instant> {
        ComposedFreshAdmission::begin_actor_step_now(self, actor, holder).await
    }

    fn bundle_map(&self) -> Option<&BundleMap> {
        ComposedFreshAdmission::bundle_map(self)
    }

    fn close_chat_out_of_range(&self, runtime: &ChannelRuntimeV1, session: GameSessionId) {
        self.states.chat.close_out_of_range(runtime, session);
    }

    fn encounter_blocks_channel_switch(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        ComposedFreshAdmission::encounter_blocks_channel_switch(
            self, runtime, actor, session, position,
        )
    }

    async fn ensure_source_map_initialized(&self) -> bool {
        ComposedFreshAdmission::ensure_source_map_initialized(self).await
    }

    fn equipment_delta(
        &self,
        read: &MovementEquipmentSnapshot,
        source: &NativeGameplayState,
    ) -> Option<WornEquipmentSpeed> {
        ComposedFreshAdmission::equipment_delta(self, read, source)
    }

    async fn grant_tutorial_kit(
        &self,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) {
        ComposedFreshAdmission::grant_tutorial_kit(self, session, fence).await;
    }

    async fn logout_in_fight(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        in_protection_zone: Option<bool>,
    ) -> Option<u32> {
        ComposedFreshAdmission::logout_in_fight(self, actor, session, in_protection_zone).await
    }

    async fn logout_session_as(
        &self,
        admitted: AdmittedSession,
        channel_switch: bool,
    ) -> Result<LogoutReply, SwitchLock> {
        ComposedFreshAdmission::logout_session_as(self, admitted, channel_switch).await
    }

    async fn logout_zones(&self, actor: ExactActorRef) -> Option<LogoutZones> {
        ComposedFreshAdmission::logout_zones(self, actor).await
    }

    fn newhaven_travel_held(&self, session: GameSessionId) -> bool {
        self.states.newhaven_travel.held(session)
    }

    async fn optional_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        ComposedFreshAdmission::optional_spell_lane_permit(self).await
    }

    async fn ordinary_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<MovementPositionSnapshot>,
        witness: Option<MovementWitness>,
    ) -> (StepOutcome, Option<Duration>) {
        ComposedFreshAdmission::ordinary_paced_step(
            self, actor, session, direction, expected, witness,
        )
        .await
    }

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    fn player_trade_open(&self, session: GameSessionId) -> bool {
        self.states.player_trades.open(session)
    }

    fn player_trade_transitioning(&self, session: GameSessionId) -> bool {
        self.states.player_trades.transitioning(session)
    }

    async fn read_current_equipment(&self, session: GameSessionId) -> Option<EquipmentSnapshot> {
        super::equipment_move::read_current_equipment(self, session).await
    }

    async fn reconcile_tutorial_position_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
        cell: MovementLocalPosition,
    ) -> Result<(), LaneStepError> {
        ComposedFreshAdmission::reconcile_tutorial_position_durable(self, fence, cell).await
    }

    async fn record_actor_step_deadline_now(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
        due: Option<Instant>,
    ) {
        ComposedFreshAdmission::record_actor_step_deadline_now(self, actor, holder, due).await;
    }

    async fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::refresh_pvp_locks_for_use(self, actor, session).await
    }

    fn send_server_message(&self, session: GameSessionId, message: ServerMessage) {
        self.states.server_messages.send_current(session, message);
    }

    fn session_in_transition(&self, session: GameSessionId) -> bool {
        self.states.newhaven_travel.held(session)
            || self.states.dawnport_departures.held(session)
            || self
                .states
                .dawnport_trials
                .lock()
                .map_or(true, |held| held.contains(&session))
    }

    async fn source_boss_exit_after_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        moved_to: Option<WorldSpatialObservation>,
    ) {
        ComposedFreshAdmission::source_boss_exit_after_movement(self, actor, session, moved_to)
            .await;
    }

    fn speaker_name(&self, session: GameSessionId) -> Option<String> {
        self.states.chat.speaker_name(session)
    }

    async fn try_spell_lane_permit(&self) -> CheckoutResult<SpellLanePermit> {
        ComposedFreshAdmission::try_spell_lane_permit(self).await
    }

    fn tutorial_cell(&self, cell: MovementLocalPosition) -> bool {
        super::tutorial_session::tutorial_cell(cell)
    }

    async fn tutorial_enabled(&self) -> bool {
        ComposedFreshAdmission::tutorial_enabled(self).await
    }

    async fn tutorial_event_recorded(
        &self,
        fence: CurrentCharacterGameplayFence,
        event: TutorialEvent,
    ) -> bool {
        self.tutorial_event(fence, event).await.is_ok()
    }

    fn tutorial_notice(&self, session: GameSessionId, notice: TutorialNotice) {
        self.states.tutorial_sessions.notice(session, notice);
    }

    fn tutorial_step_owes_progress(
        &self,
        session: GameSessionId,
        cell: MovementLocalPosition,
    ) -> bool {
        self.states
            .tutorial_sessions
            .step_owes_progress(session, cell)
    }

    fn tutorial_vocation_settled(&self, session: GameSessionId) -> bool {
        self.states
            .tutorial_sessions
            .vocation(session)
            .is_ok_and(|pending| pending.is_none())
    }

    fn wire_position_frame(&self, runtime: &ChannelRuntimeV1) -> Option<WirePositionFrame> {
        ComposedFreshAdmission::wire_position_frame(self, runtime)
    }

    fn callback_content(&self) -> &[Callback] {
        ComposedFreshAdmission::callback_content(self)
    }

    fn chest_target(&self, placement: &[u8]) -> Option<&PlacementRef> {
        ComposedFreshAdmission::chest_target(self.chest, placement)
    }

    fn daily_content(&self) -> Option<(&NativeGameplayState, &'static DailyRewardContent)> {
        ComposedFreshAdmission::daily_content(self)
    }

    async fn items_saved_for_steps_near(&self, session: GameSessionId, spot: TilePos) -> bool {
        ComposedFreshAdmission::items_saved_for_steps_near(self, session, spot).await
    }

    async fn loop_ground(
        &self,
        base: &Arc<WorldBase>,
        index: Option<&ItemDefinitionIndex>,
    ) -> Option<Arc<LoopGroundOverlay>> {
        super::loop_move::loop_ground(self, base, index).await
    }

    async fn loop_ground_in_lane(
        &self,
        permit: &SpellLanePermit,
        base: &Arc<WorldBase>,
        index: &ItemDefinitionIndex,
    ) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
        super::loop_move::loop_ground_in_lane(self, permit, base, index).await
    }

    fn pvp_blocker<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        blocked: bool,
    ) -> impl CellBlocker + 'b {
        super::pvp_live::PvpBlocker {
            inner,
            cells: self.movement_cells(),
            blocked,
        }
    }

    async fn refresh_pvp_locks_result(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::refresh_pvp_locks_result(self, actor, session, generation).await
    }

    async fn relocate_door_item(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        (tile, key, revision): (TilePos, u64, u64),
        to: TilePos,
    ) -> Result<LoopMoveResult, SourceRelocationControlLost> {
        let origin = SourceItemOrigin::Door {
            tile,
            key,
            revision,
        };
        super::loop_move::relocate_source_item(self, permit, actor, command, item, origin, to).await
    }

    fn runtime_floor(&self, floor: i16) -> i16 {
        ComposedFreshAdmission::runtime_floor(self, floor)
    }

    async fn step_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        ComposedFreshAdmission::step_quest_callback(self, permit, actor, session, origin, entered)
            .await
    }
}
