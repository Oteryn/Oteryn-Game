//! Gives `oteryn-gameplay-dispatch-movement` the owners it needs.
use super::AdmissionRetryBudget;
use super::ComposedFreshAdmission;
use super::LaneStepError;
use super::actor_spell::ChannelSpellStates;
use super::attack::ChannelAttackStates;
use super::connection::AdmittedSession;
use super::connection::{UseCommand, UseOutcome};
use super::equipment_move::equipment_effects_owner::WornEquipmentSpeed;
use super::item_move::LoopMoveResult;
use super::item_view::ItemKey;
use super::logout::{LogoutReply, LogoutZones};
use super::owner_copy::OwnerCopies;
use super::paced_movement::PendingStepPublication;
use super::quest_callbacks::CallbackPortals;
use super::timed_item_clock::ClockCheckpointError;
use super::wire_position::WirePositionFrame;
use super::world_spatial::StepDirection;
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
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::player_field::PendingPlayerField;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::player_field::entry::PreparedPlayerFieldEntry;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::field_step_ingress::PlayerFieldContact;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;
use oteryn_gameplay_dispatch_core::gameplay_transport::container_view::ContainerObservation;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::field_removal::PendingFieldRemoval;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::elemental_arrival::PendingElementalArrival;
use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::pale_count::PaleCountAccess;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::ItemMutationReceipt;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::RetainedNpcVocation;
use oteryn_gameplay_dispatch_movement::gameplay_transport::host::{MovementHost, MovementOwner};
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

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn movement(&self) -> MovementOwner<'_, 'a, 'f, 's, Self> {
        MovementOwner(Hosted {
            owners: self,
            host: self,
        })
    }

    /// The sources whose route a quest callback owns; `blocked` proves the landing of one of them.
    fn step_portals<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        blocked: Option<(MovementLocalPosition, &'b Callback, u64)>,
    ) -> CallbackPortals<'b> {
        CallbackPortals {
            inner,
            map: ComposedFreshAdmission::bundle_map(self),
            callbacks: ComposedFreshAdmission::callback_content(self),
            blocked_callback: blocked,
        }
    }
}

// A method that calls one of the same name calls the inherent one.
impl MovementHost for ComposedFreshAdmission<'_, '_, '_> {
    type FieldEntry = PreparedPlayerFieldEntry;
    type PlayerField = PendingPlayerField;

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

    async fn queued_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        ComposedFreshAdmission::queued_spell_lane_permit(self).await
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
        self.owners.wire_position_frame(runtime)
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

    async fn await_pending_commit(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        kind: &str,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), HolderBusy> {
        ComposedFreshAdmission::await_pending_commit(self, actor, session, kind, budget).await
    }

    fn blocked_step<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        position: MovementLocalPosition,
    ) -> Option<(&'b Callback, u64)> {
        self.step_portals(inner, None).blocked_step(position)
    }

    fn blocked_step_destination(&self, callback: &Callback) -> Option<MovementLocalPosition> {
        super::quest_callbacks::blocked_step_destination(callback)
    }

    async fn cake_errand_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) {
        ComposedFreshAdmission::cake_errand_step(self, permit, actor, session, entered).await;
    }

    fn callback_portals<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        blocked: Option<(MovementLocalPosition, &'b Callback, u64)>,
    ) -> impl CellBlocker + 'b {
        self.step_portals(inner, blocked)
    }

    async fn citizen_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> Result<MovementPositionSnapshot, HolderBusy> {
        ComposedFreshAdmission::citizen_step(self, actor, session, direction, origin, entered).await
    }

    async fn cyclopedia_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) {
        ComposedFreshAdmission::cyclopedia_step(self, actor, session, entered).await;
    }

    async fn daily_variant_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> Option<MovementPositionSnapshot> {
        ComposedFreshAdmission::daily_variant_step(self, permit, actor, session, origin, entered)
            .await
    }

    async fn dawnport_trial_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
        retained: Option<Box<RetainedNpcVocation>>,
    ) -> Option<()> {
        ComposedFreshAdmission::dawnport_trial_step(self, actor, session, entered, retained).await
    }

    async fn drain_herald_floor_reset(&self, permit: &SpellLanePermit) -> bool {
        ComposedFreshAdmission::drain_herald_floor_reset(self, permit).await
    }

    async fn echo_warden_step_in(&self, actor: ExactActorRef, session: GameSessionId, now_ms: u64) {
        super::echo_warden::step_in(self, actor, session, now_ms).await;
    }

    fn eject_erayo_visitor(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        map: &BundleMap,
        blocker: &dyn CellBlocker,
    ) -> Result<MovementPositionSnapshot, MovementError> {
        ComposedFreshAdmission::eject_erayo_visitor(
            self, runtime, actor, session, origin, map, blocker,
        )
    }

    async fn erayo_ring(&self, session: GameSessionId) -> Result<bool, ()> {
        ComposedFreshAdmission::erayo_ring(self, session).await
    }

    fn erayo_stairs(&self) -> MovementLocalPosition {
        super::quest_callbacks::erayo::stairs()
    }

    async fn herald_activity_room(&self) -> Option<&QualifiedActivityRoomTemplate> {
        ComposedFreshAdmission::herald_activity_room(self).await
    }

    fn is_erayo_hut_approach(&self, map: &BundleMap, origin: MovementLocalPosition) -> bool {
        super::quest_callbacks::erayo::is_hut_approach(map, origin)
    }

    fn is_mimar_floor_step(&self, origin: MovementLocalPosition, direction: CardinalStep) -> bool {
        ComposedFreshAdmission::is_mimar_floor_step(self, origin, direction)
    }

    fn is_reward_gate_cell(&self, at: MovementLocalPosition) -> bool {
        super::soul_war_world::is_reward_gate_cell(at)
    }

    fn make_believe_awaits_arrival(
        &self,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> bool {
        ComposedFreshAdmission::make_believe_awaits_arrival(self, session, at)
    }

    fn pale_count_blocker<'b>(
        &'b self,
        inner: &'b dyn CellBlocker,
        access: Option<PaleCountAccess>,
        generation: ScopeOwnershipGeneration,
        from: Option<MovementLocalPosition>,
        party_walkthrough: bool,
    ) -> impl CellBlocker + 'b {
        super::raid_live_world::PaleCountBlocker {
            inner,
            party_walkthrough: party_walkthrough.then_some(self.states.party_icon_updates.as_ref()),
            closed_lair: ComposedFreshAdmission::bundle_map(self).and_then(|_| {
                super::raid_live_world::PaleCountBlocker::closed_lair_from(access, generation, from)
            }),
        }
    }

    fn primal_pods_step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now_ms: u64,
    ) {
        super::primal_pods::step(self, runtime, states, actor, session, now_ms);
    }

    async fn primal_step_in(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        committed: MovementPositionSnapshot,
        now: u64,
    ) {
        super::primal_callbacks::step_in(self, permit, actor, session, committed, now).await;
    }

    async fn refresh_cyclopedia_speed(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<u16> {
        ComposedFreshAdmission::refresh_cyclopedia_speed(self, actor, session).await
    }

    async fn refresh_pvp_locks_for_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::refresh_pvp_locks_for_step(self, actor, session, generation).await
    }

    async fn resolve_rotten_movement_callbacks(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, HolderBusy> {
        ComposedFreshAdmission::resolve_rotten_movement_callbacks(self, permit).await
    }

    async fn resume_dawnport_departure(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::resume_dawnport_departure(self, actor, session).await
    }

    async fn rollback_blocked_quest_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        callback: &Callback,
    ) -> MovementPositionSnapshot {
        ComposedFreshAdmission::rollback_blocked_quest_step(
            self, actor, session, generation, origin, entered, callback,
        )
        .await
    }

    async fn rotten_blood_step_in(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        committed: MovementPositionSnapshot,
        now: u64,
    ) {
        super::rotten_blood_callbacks::step_in(self, permit, actor, session, committed, now).await;
    }

    async fn soul_war_committed_step(
        &self,
        step: &mut PendingStepPublication,
    ) -> Result<(), HolderBusy> {
        super::soul_war_world::committed_step(self, step).await
    }

    async fn soulpit_lobby_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        ComposedFreshAdmission::soulpit_lobby_step(self, permit, actor, session, entered).await
    }

    fn source_boss_publishing(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::source_boss_publishing(self, session)
    }

    async fn spell_lane_permit(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::spell_lane_permit(self).await
    }

    fn stage_herald_red_floor_step(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        source: HeraldRedFloors,
        actor: ExactActorRef,
        session: GameSessionId,
        step: MovementPositionSnapshot,
    ) -> bool {
        ComposedFreshAdmission::stage_herald_red_floor_step(
            self, runtime, states, source, actor, session, step,
        )
    }

    async fn step_blocked_quest_callback(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        binding: (&Callback, u64),
    ) -> MovementPositionSnapshot {
        ComposedFreshAdmission::step_blocked_quest_callback(
            self, permit, actor, session, origin, entered, binding,
        )
        .await
    }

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
    ) -> Result<PreparedPlayerFieldEntry, DurabilityError> {
        PreparedPlayerFieldEntry::capture(
            room, runtime, states, objects, actor, session, position, now_us, contact,
        )
    }

    async fn record_field_entry(
        &self,
        entry: &PreparedPlayerFieldEntry,
        tx: &mut Type2Transaction<'_>,
        write: &StandingTileWrite<'_>,
        step: &PlayerStepRead,
        room: &QualifiedNativeEntryRoom,
        mint_death: fn() -> Option<PlayerDeathOccurrence>,
    ) -> Result<Option<PendingPlayerField>, DurabilityError> {
        entry
            .record(&self.combat(), tx, write, step, room, mint_death)
            .await
    }

    fn park_field_removal(pending: PendingFieldRemoval) -> Box<dyn Any + Send> {
        oteryn_gameplay_dispatch_combat::gameplay_transport::field_removal::park(pending)
    }

    fn park_player_field(pending: PendingPlayerField) -> Box<dyn Any + Send> {
        oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::player_field::park(
            pending,
        )
    }

    fn stage_spite_step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: MovementPositionSnapshot,
    ) -> Result<(), ()> {
        super::spite_step::stage(self, runtime, states, actor, session, movement)
    }

    fn stage_spite_step_from_read(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: MovementPositionSnapshot,
        read: &StandingTileRead,
    ) -> Result<(), ()> {
        super::spite_step::stage_from_current_read(
            self, runtime, states, actor, session, movement, read,
        )
    }

    async fn step_grizzly_boss(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        ComposedFreshAdmission::step_grizzly_boss(self, permit, actor, session, origin, entered)
            .await
    }

    async fn wait_source_boss_publication(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::wait_source_boss_publication(self, session).await
    }

    fn wire_observation(
        &self,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<WorldSpatialObservation> {
        ComposedFreshAdmission::wire_observation(self, runtime, position)
    }

    async fn checkpoint_equipment_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> Result<(), ClockCheckpointError> {
        ComposedFreshAdmission::checkpoint_equipment_clock(self, actor, session, force).await
    }

    fn commit_moved_imbuements(&self, session: GameSessionId, removed: &[[u8; 16]]) {
        self.owners.commit_moved_imbuements(session, removed);
    }

    fn equipment_move_imbuement_debits(
        &self,
        session: GameSessionId,
        removed: &[[u8; 16]],
    ) -> Vec<ImbuementElapsed> {
        self.owners
            .equipment_move_imbuement_debits(session, removed)
    }

    async fn refresh_clock_equipment_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        house: bool,
    ) -> Result<bool, ClockCheckpointError> {
        ComposedFreshAdmission::refresh_clock_equipment_effects(self, actor, session, fence, house)
            .await
    }

    async fn task_board_lane_after_kills(&self) -> CheckoutOutcome<Option<SpellLanePermit>> {
        ComposedFreshAdmission::task_board_lane_after_kills(self).await
    }

    fn activity_connection(&self, session: GameSessionId) -> Option<AdmittedSession> {
        self.activity_runtimes.connection(session)
    }

    async fn at_locker(&self, actor: ExactActorRef, fence: CurrentCharacterItemFence) -> bool {
        super::inbox_container::at_locker(self, actor, fence).await
    }

    fn background_start(&self, lane: &'static str, len: usize) -> usize {
        crate::gameplay_transport::AdmissionOwners::background_start(&self.owners, lane, len)
    }

    fn background_unit<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output> {
        crate::gameplay_transport::AdmissionOwners::background_unit(
            &self.owners,
            lane,
            next,
            future,
        )
    }

    fn collect_probe(&self, command: &UseCommand) -> Option<Arc<CollectProbe>> {
        super::quest_collections::collect_probe(self, command)
    }

    fn has_pending_quest_callback(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::has_pending_quest_callback(self, session)
    }

    fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt) {
        ComposedFreshAdmission::mark_item_mutation(self, command, receipt);
    }

    async fn observe_browse_field(
        &self,
        actor: ExactActorRef,
        fence: Option<CurrentCharacterItemFence>,
        key: ItemKey,
    ) -> Option<ContainerObservation> {
        super::browse_field::observe(self, actor, fence, key).await
    }

    async fn observe_browse_field_with_retry(
        &self,
        actor: ExactActorRef,
        fence: Option<CurrentCharacterItemFence>,
        key: ItemKey,
    ) -> Option<ContainerObservation> {
        super::browse_field::observe_with_retry(self, actor, fence, key).await
    }

    async fn observe_inbox(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        requested: MailInboxRead,
    ) -> Option<ContainerObservation> {
        super::inbox_container::observe(self, actor, fence, requested).await
    }

    fn park_elemental_arrival(pending: PendingElementalArrival) -> Box<dyn Any + Send> {
        Box::new(
            super::actor_spell::native_combat_cast::UnresolvedSpellCommit::ElementalArrival(
                Box::new(pending),
            ),
        )
    }

    async fn post_moved(
        &self,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        item: [u8; 16],
        mailbox: MailPostTarget,
    ) -> Option<LoopMoveResult> {
        super::mail::post_moved(self, fence, command, item, mailbox).await
    }

    fn publish_quest_ground_add(
        &self,
        map: &BundleMap,
        at: TilePos,
        item: Option<&str>,
        subtype: u8,
    ) {
        ComposedFreshAdmission::publish_quest_ground_add(self, map, at, item, subtype);
    }

    async fn quest_after_move(&self, actor: ExactActorRef, command: UseCommand) -> bool {
        super::quest_collections::after_move(self, actor, command).await
    }

    async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::queued_spell_lane(self).await
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    async fn refresh_terrain_tools(&self) {
        ComposedFreshAdmission::refresh_terrain_tools(self).await;
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    fn bound_corpse_for_key(
        &self,
        runtime: &ChannelRuntimeV1,
        key: ItemKey,
    ) -> Option<VisibleRuntimeCorpse> {
        crate::gameplay_transport::item_ref_admission::bound_corpse_for_key(runtime, key)
    }

    async fn carried_up_to(
        &self,
        journal: &ChannelJournal,
        saved: SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<(Arc<ItemUseInventory>, u64)> {
        ComposedFreshAdmission::carried_up_to(self, journal, saved, fence).await
    }

    fn carries_a_collection(&self, carried: &ItemUseInventory) -> bool {
        crate::gameplay_transport::quest_collections::carries_a_collection(self, carried)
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

    fn owner_ms(&self) -> u64 {
        ComposedFreshAdmission::owner_ms(self)
    }

    async fn load_proficiency_equipment(
        &self,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
    ) -> Result<(), ClockCheckpointError> {
        ComposedFreshAdmission::load_proficiency_equipment(self, session, equipment).await
    }

    fn equipped_proficiency_defense(
        &self,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
    ) -> Option<(Option<String>, i32, i32)> {
        ComposedFreshAdmission::equipped_proficiency_defense(self, session, equipment)
    }

    async fn install_proficiency_equipment(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
    ) -> Option<()> {
        ComposedFreshAdmission::install_proficiency_equipment(
            self, runtime, actor, session, equipment,
        )
        .await
    }

    async fn install_house_proficiency_equipment(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        equipment: &EquipmentSnapshot,
    ) -> Option<()> {
        ComposedFreshAdmission::install_house_proficiency_equipment(
            self, runtime, actor, session, fence, equipment,
        )
        .await
    }

    fn vocation_key(&self, vocation: Vocation) -> &'static str {
        oteryn_gameplay_dispatch_combat::gameplay_transport::spell_character_facts::vocation_key(
            vocation,
        )
    }

    fn has_pending_paid_quest_callback(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::has_pending_paid_quest_callback(self, session)
    }

    fn house_entrance(&self, key: &str) -> Option<LocalPosition> {
        crate::gameplay_transport::house_query::entrance(key)
    }

    fn source_house_key(&self, id: u32) -> Option<&'static str> {
        crate::gameplay_transport::house_query::source_house_key(id)
    }

    async fn present_conditions(
        &self,
        actor: ExactActorRef,
        session: SaveSession,
    ) -> Option<ConditionValue> {
        ComposedFreshAdmission::present_conditions(self, actor, session).await
    }

    fn claims_use(&self, map: &BundleMap, position: TilePos, key: u64) -> bool {
        super::quest_callbacks::claims_use(self, map, position, key)
    }

    async fn commit_agent_jam(
        &self,
        permit: &SpellLanePermit,
        command: UseCommand,
        tool: [u8; 16],
        intent: Vec<u8>,
    ) -> Result<UseOutcome, Option<HolderBusy>> {
        ComposedFreshAdmission::commit_agent_jam(self, permit, command, tool, intent).await
    }
}
