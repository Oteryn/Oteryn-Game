//! Gives `oteryn-gameplay-dispatch-combat` what it needs from the composed admission.
use crate::content::NativeEntryMovementCells;
use crate::domain::CharacterId;
use crate::durability::{CheckoutResult, DurabilityError, HolderBusy, character_equipment};
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_death::CommittedCharacterDeath;
use crate::durability::character_progression::{CharacterProgressionError, CurrentCharacterGameplayFence};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::cyclopedia_character::combat::CombatSnapshotReceipt;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::spell_item_transaction::StandingTileWrite;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::foundation::runtime_actor_spell_types::CombatBatchReceipt;
use crate::map::boot::BundleMap;
use crate::spell::SpellDefinition;
use crate::spell::delayed_execution::{Error, FireReport};
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::NativeCastDispatch;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::from_memory::{CarriedRune, CastGuards, MemoryCast};
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::{ParameterCastDispatch, ParameterCastPass};
use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{ChannelSpellStates, SpellCastOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::analytics_spool::Cause;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::entries::SwingCaller;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementAvailability;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::KeptCaster;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::StepDrainError;
use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_gameplay_dispatch_core::gameplay_transport::seam_rooms::SeamRooms;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_dispatch_core::gameplay_transport::wire_position::WirePositionFrame;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_v2::{ParameterSpellCastIntent, ParameterSpellCastResult};
use oteryn_protocol_oteryn::pvp_expert::ExpertFightModes;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::Arc;
use tokio::sync::MutexGuard;
use super::ComposedFreshAdmission;
use oteryn_gameplay_dispatch_combat::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn combat(&self) -> CombatOwner<'_, 'a, 'f, 's, Self> {
        CombatOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl CombatHost for ComposedFreshAdmission<'_, '_, '_> {
    async fn apply_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
        death: &CommittedCharacterDeath,
    ) -> Result<(), CharacterProgressionError> {
        ComposedFreshAdmission::apply_player_death_items(self, permit, fence, death).await
    }

    async fn auto_attack_turn(
        &self,
        now: Option<SemanticTimeMicros>,
        caller: SwingCaller,
        starved: &mut bool,
    ) {
        ComposedFreshAdmission::auto_attack_turn(self, now, caller, starved).await;
    }

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        ComposedFreshAdmission::bind_use_receipt_owner(self, command, receipt)
    }

    async fn bounty_talisman_for_session(
        &self,
        session: GameSessionId,
    ) -> Result<BountyTalismanSnapshot, CharacterProgressionError> {
        ComposedFreshAdmission::bounty_talisman_for_session(self, session).await
    }

    fn bundle_map(&self) -> Option<&BundleMap> {
        ComposedFreshAdmission::bundle_map(self)
    }

    fn cake_regeneration_deadline(&self) -> Option<std::time::Instant> {
        ComposedFreshAdmission::cake_regeneration_deadline(self)
    }

    async fn carried_copy(
        &self,
        journal: &ChannelJournal,
        session: SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<Arc<ItemUseInventory>> {
        ComposedFreshAdmission::carried_copy(self, journal, session, fence).await
    }

    async fn cast_actor_spell(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: SpellCastIntent,
    ) -> SpellCastOutcome {
        ComposedFreshAdmission::cast_actor_spell(self, actor, game_session_id, command_id, intent)
            .await
    }

    async fn cast_native_combat_inner<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        rune: Option<ItemSpellCastIntent>,
        legacy: Option<LegacyRuneUse>,
        parameter: Option<ParameterSpellCastIntent>,
        parameter_output: &mut Option<ParameterSpellCastResult>,
        access: &A,
        reconcile_only: bool,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        ComposedFreshAdmission::cast_native_combat_inner(
            self,
            actor,
            session,
            command_id,
            intent,
            rune,
            legacy,
            parameter,
            parameter_output,
            access,
            reconcile_only,
            lane,
        )
        .await
    }

    async fn cast_new_from_memory<A: CurrentSpellAccessOwner + Sync>(
        &self,
        arg1: (
            ExactActorRef,
            CommandRef,
            &SpellDefinition,
            &SpellCastIntent,
        ),
        arg2: (KeptCaster, CurrentCharacterItemFence),
        access: &A,
        arg4: CastGuards<'_>,
        objects: &LocalObjectRuntime,
        rune: Option<CarriedRune<'_>>,
    ) -> MemoryCast {
        ComposedFreshAdmission::cast_new_from_memory(self, arg1, arg2, access, arg4, objects, rune)
            .await
    }

    async fn cast_parameters_inner<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &ParameterSpellCastIntent,
        access: &A,
        cast_pass: ParameterCastPass<'_>,
    ) -> ParameterCastDispatch {
        ComposedFreshAdmission::cast_parameters_inner(
            self, actor, session, command_id, intent, access, cast_pass,
        )
        .await
    }

    fn cast_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::cast_spell_lane_permit(self)
    }

    async fn cast_world_items_inner<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        reconcile_only: bool,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        ComposedFreshAdmission::cast_world_items_inner(
            self,
            actor,
            session,
            command_id,
            intent,
            access,
            reconcile_only,
            lane,
        )
        .await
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

    async fn current_legacy_rune_revision(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        rune: &ItemSpellCastIntent,
        legacy: &LegacyRuneUse,
    ) -> Result<u64, NativeCastDispatch> {
        ComposedFreshAdmission::current_legacy_rune_revision(
            self, permit, actor, session, command_id, rune, legacy,
        )
        .await
    }

    async fn drain_native_ai_timer_unit(&self) -> Result<FireReport, Error> {
        ComposedFreshAdmission::drain_native_ai_timer_unit(self).await
    }

    async fn drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<MovementPositionSnapshot>, StepDrainError> {
        ComposedFreshAdmission::drain_step_publication(self, actor, session).await
    }

    fn effective_rooms(&self) -> &SeamRooms<'_> {
        ComposedFreshAdmission::effective_rooms(self)
    }

    async fn equipped_field_damage(
        &self,
        tx: &mut Type2Transaction<'_>,
        write: &StandingTileWrite<'_>,
        element: DotElement,
        damage: u32,
        initial: bool,
        cycle: [u8; 32],
    ) -> Result<u32, DurabilityError> {
        ComposedFreshAdmission::equipped_field_damage(
            self, tx, write, element, damage, initial, cycle,
        )
        .await
    }

    async fn gourmet_checkpoint(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        super::item_use::gourmet::checkpoint(self, actor, session, force).await
    }

    fn imbuement_availability(&self, session: Option<GameSessionId>) -> ImbuementAvailability {
        ComposedFreshAdmission::imbuement_availability(self, session)
    }

    fn journal_of(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> Option<(&ChannelJournal, SaveSession)> {
        ComposedFreshAdmission::journal_of(self, fence)
    }

    async fn list_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Option<TrainingSave> {
        ComposedFreshAdmission::list_training(self, actor, session, force, budget).await
    }

    async fn lock_spell_cast_owners(
        &self,
        needs_objects: bool,
    ) -> (
        MutexGuard<'_, ChannelRuntimeV1>,
        MutexGuard<'_, ChannelSpellStates>,
        Option<MutexGuard<'_, LocalObjectRuntime>>,
    ) {
        ComposedFreshAdmission::lock_spell_cast_owners(self, needs_objects).await
    }

    async fn lock_training_turn(
        &self,
        character: CharacterId,
    ) -> Result<
        (
            RevisionSlot,
            tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
            tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        ),
        DurabilityError,
    > {
        ComposedFreshAdmission::lock_training_turn(self, character).await
    }

    fn movement_cells(&self) -> &NativeEntryMovementCells {
        ComposedFreshAdmission::movement_cells(self)
    }

    async fn next_round_trains(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        ComposedFreshAdmission::next_round_trains(self, actor, session).await
    }

    fn observe_committed_death(
        &self,
        fence: CurrentCharacterGameplayFence,
        account_id: String,
        death: &CommittedCharacterDeath,
        cause: Cause,
    ) {
        ComposedFreshAdmission::observe_committed_death(self, fence, account_id, death, cause);
    }

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>
    {
        ComposedFreshAdmission::optional_spell_lane_permit(self)
    }

    fn owes_training(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::owes_training(self, session)
    }

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    async fn publish_expert_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        requested: Option<ExpertFightModes>,
        permit: &SpellLanePermit,
    ) -> Result<Result<ExpertFightModes, RefusalDetail>, DurabilityError> {
        ComposedFreshAdmission::publish_expert_modes(
            self, actor, session, command_id, requested, permit,
        )
        .await
    }

    async fn read_current_equipment(
        &self,
        game_session_id: GameSessionId,
    ) -> Option<character_equipment::EquipmentSnapshot> {
        super::equipment_move::read_current_equipment(self, game_session_id).await
    }

    async fn record_spell_kills<'r>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    ) {
        ComposedFreshAdmission::record_spell_kills(self, runtime, states, receipts).await;
    }

    fn record_spell_kills_locked<'r>(
        &self,
        attack: &ChannelAttackStates,
        states: &ChannelSpellStates,
        runtime: &mut ChannelRuntimeV1,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    ) {
        ComposedFreshAdmission::record_spell_kills_locked(self, attack, states, runtime, receipts);
    }

    async fn refresh_cyclopedia_combat(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_fence: Option<CurrentCharacterItemFence>,
    ) -> Result<CombatSnapshotReceipt, ()> {
        ComposedFreshAdmission::refresh_cyclopedia_combat(self, actor, session, expected_fence)
            .await
    }

    fn rooms(&self) -> &SeamRooms<'_> {
        ComposedFreshAdmission::rooms(self)
    }

    async fn run_deferred_prey_load(&self) {
        ComposedFreshAdmission::run_deferred_prey_load(self).await;
    }

    fn runtime_floor(&self, floor: i16) -> i16 {
        ComposedFreshAdmission::runtime_floor(self, floor)
    }

    async fn save_hunting_stamina_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        ComposedFreshAdmission::save_hunting_stamina_with_budget(self, actor, session, budget).await
    }

    async fn save_resting_stamina_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        ComposedFreshAdmission::save_resting_stamina_with_budget(self, actor, session, budget).await
    }

    async fn save_weapon_proficiency_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        ComposedFreshAdmission::save_weapon_proficiency_with_budget(
            self, actor, session, force, budget,
        )
        .await
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    fn seasonal_regeneration_deadline(&self) -> Option<(std::time::Instant, u32)> {
        ComposedFreshAdmission::seasonal_regeneration_deadline(self)
    }

    fn source_boss_publishing(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::source_boss_publishing(self, session)
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }

    fn spend_weapon_charge(&self, session: GameSessionId) {
        ComposedFreshAdmission::spend_weapon_charge(self, session);
    }

    fn stands_still(&self) -> bool {
        ComposedFreshAdmission::stands_still(self)
    }

    async fn training_before_save(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: bool,
    ) -> bool {
        ComposedFreshAdmission::training_before_save(self, actor, session, stop).await
    }

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    > {
        ComposedFreshAdmission::try_spell_lane_permit(self)
    }

    fn wire_position_frame(&self, runtime: &ChannelRuntimeV1) -> Option<WirePositionFrame> {
        ComposedFreshAdmission::wire_position_frame(self, runtime)
    }

    fn worn_item_used_up(&self, session: GameSessionId) {
        ComposedFreshAdmission::worn_item_used_up(self, session);
    }
}
