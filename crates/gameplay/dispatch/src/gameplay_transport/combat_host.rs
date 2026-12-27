//! Gives `oteryn-gameplay-dispatch-combat` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::combat::CapturedRewardPrincipal;
use crate::content::creature_reward::CreatureRewardTable;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{NativeEntryMovementCells, QualifiedNativeEntryRoom};
use crate::domain;
use crate::domain::CharacterId;
use crate::durability::cast_consent::CastConsent;
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_death::CommittedCharacterDeath;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_queue::QueuedItem;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_transfer::InventoryItem;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::spell_item_transaction::StandingTileWrite;
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::durability::{DurabilityError, HolderBusy, character_equipment};
use crate::foundation::runtime_actor_spell_types::CombatBatchReceipt;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementPositionSnapshot,
};
use crate::map::boot::BundleMap;
use crate::spell::SpellDefinition;
use crate::spell::chain::TilePosition;
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::drain::{
    AttackOwners, PvpEquipment,
};
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    PendingShot, ShotImpact, ShotPayment, ShotPlayers, StagedShot,
};
use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::CastFactsRefusal;
use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::viewer::Viewport;
use oteryn_gameplay_dispatch_combat::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::{
    PreparedPvpTarget, PvpSwingTarget, StagedPvpEquipment,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::LaneStepError;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, SpellCastOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::analytics_spool::Cause;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::drain::SelectedSwing;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{ActorAttack, ChannelAttackStates};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementAvailability;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::enchanting::PendingEnchanting;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::condition_potions::PendingConditionPotion;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSink;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::elemental_arrival::PendingElementalArrival;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::StepDrainError;
use oteryn_gameplay_dispatch_core::gameplay_transport::seam_rooms::SeamRooms;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_names::{
    NativeHealthNamesData, PreparedNativeHealthNames, ReadNativeHealthNames,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::wire_position::WirePositionFrame;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_protocol_oteryn::cast::PublicMedia;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::Arc;
use tokio::sync::MutexGuard;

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

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        ComposedFreshAdmission::bind_use_receipt_owner(self, command, receipt)
    }

    async fn bounty_talisman_for_session(
        &self,
        session: GameSessionId,
    ) -> Result<BountyTalismanSnapshot, CharacterProgressionError> {
        self.owners.bounty_talisman_for_session(session).await
    }

    fn bundle_map(&self) -> Option<&BundleMap> {
        ComposedFreshAdmission::bundle_map(self)
    }

    fn cake_regeneration_deadline(&self) -> Option<std::time::Instant> {
        ComposedFreshAdmission::cake_regeneration_deadline(self)
    }

    fn capture_native_health_names(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<PreparedNativeHealthNames, ()> {
        self.owners.capture_native_health_names(runtime)
    }

    async fn carried_copy(
        &self,
        journal: &ChannelJournal,
        session: SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<Arc<ItemUseInventory>> {
        self.owners.carried_copy(journal, session, fence).await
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

    async fn commit_agent_jam(
        &self,
        permit: &SpellLanePermit,
        command: UseCommand,
        tool: [u8; 16],
        intent: Vec<u8>,
    ) -> Result<UseOutcome, Option<HolderBusy>> {
        ComposedFreshAdmission::commit_agent_jam(self, permit, command, tool, intent).await
    }

    fn commit_ranged_shot(
        &self,
        window: &mut SpellCommitWindow<'_, PendingShot>,
    ) -> impl std::future::Future<Output = ShotPayment> {
        ComposedFreshAdmission::commit_ranged_shot(self, window)
    }

    async fn drain_cloak_blood_with_permit(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, KillDrainError> {
        ComposedFreshAdmission::drain_cloak_blood_with_permit(self, permit).await
    }

    async fn drain_native_quest_hits(&self) -> bool {
        ComposedFreshAdmission::drain_native_quest_hits(self).await
    }

    async fn drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<MovementPositionSnapshot>, StepDrainError> {
        ComposedFreshAdmission::drain_step_publication(self, actor, session).await
    }

    fn drome_item_changes_allowed(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        cells: impl Iterator<Item = TilePosition>,
    ) -> bool {
        ComposedFreshAdmission::drome_item_changes_allowed(self, runtime, actor, cells)
    }

    fn effective_rooms(&self) -> &SeamRooms<'_> {
        self.owners.effective_rooms()
    }

    async fn ensure_source_map_initialized(&self) -> bool {
        ComposedFreshAdmission::ensure_source_map_initialized(self).await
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

    fn install_cast_proficiency(&self, spell: &SpellDefinition, owned: &mut OwnedCastFacts) {
        ComposedFreshAdmission::install_cast_proficiency(self, spell, owned);
    }

    fn journal_of(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> Option<(&ChannelJournal, SaveSession)> {
        self.owners.journal_of(fence)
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

    async fn lock_attack_owners(&self) -> AttackOwners<'_> {
        ComposedFreshAdmission::lock_attack_owners(self).await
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
        self.owners.next_round_trains(actor, session).await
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

    fn owes_training(&self, session: GameSessionId) -> bool {
        self.owners.owes_training(session)
    }

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    fn paid_shot_impact(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        entry: &ActorAttack,
        selected: &SelectedSwing,
        staged: &StagedShot,
        attempt: &PendingShot,
        now: SemanticTimeMicros,
    ) -> Option<ShotImpact> {
        ComposedFreshAdmission::paid_shot_impact(
            self, runtime, states, room, entry, selected, staged, attempt, now,
        )
    }

    async fn prepare_ranged_shot(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        actor: ExactActorRef,
        session: GameSessionId,
        selected: &SelectedSwing,
        staged: &StagedShot,
    ) -> Option<PendingShot> {
        ComposedFreshAdmission::prepare_ranged_shot(
            self, permit, room, content, actor, session, selected, staged,
        )
        .await
    }

    async fn read_current_equipment(
        &self,
        game_session_id: GameSessionId,
    ) -> Option<character_equipment::EquipmentSnapshot> {
        super::equipment_move::read_current_equipment(self, game_session_id).await
    }

    async fn read_impact_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
    ) -> Result<Option<PvpSwingTarget<'a>>, DurabilityError> {
        ComposedFreshAdmission::read_impact_pvp_target(
            self, permit, room, command, modes, prepared, equipment,
        )
        .await
    }

    async fn read_native_health_names(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<ReadNativeHealthNames, KillDrainError> {
        self.owners.read_native_health_names(permit).await
    }

    async fn read_prepared_native_health_names(
        &self,
        permit: &SpellLanePermit,
        prepared: PreparedNativeHealthNames,
    ) -> ReadNativeHealthNames {
        self.owners
            .read_prepared_native_health_names(permit, prepared)
            .await
    }

    fn read_shot_players(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        attempt: &PendingShot,
        players: &mut ShotPlayers,
        equipment: &PvpEquipment,
    ) -> impl std::future::Future<Output = bool> {
        ComposedFreshAdmission::read_shot_players(
            self, permit, room, command, modes, attempt, players, equipment,
        )
    }

    async fn read_swing_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
    ) -> Result<Option<PvpSwingTarget<'a>>, DurabilityError> {
        ComposedFreshAdmission::read_swing_pvp_target(
            self, permit, room, command, modes, prepared, equipment,
        )
        .await
    }

    fn record_creature_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        sink: KillSink<'_>,
        target: ExactActorRef,
        lethal: CapturedRewardPrincipal,
        now_ms: u64,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    ) {
        ComposedFreshAdmission::record_creature_kill(
            self,
            runtime,
            sink,
            target,
            lethal,
            now_ms,
            observed_at,
        );
    }

    async fn record_spell_kills(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        receipts: &[&CombatBatchReceipt],
    ) {
        ComposedFreshAdmission::record_spell_kills(self, runtime, states, receipts.iter().copied())
            .await;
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

    async fn resolve_condition_potion_attempt(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingConditionPotion,
    ) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::resolve_condition_potion_attempt(self, permit, attempt).await
    }

    async fn resolve_elemental_arrival(
        &self,
        permit: &mut SpellLanePermit,
        pending: PendingElementalArrival,
    ) {
        ComposedFreshAdmission::resolve_elemental_arrival(self, permit, pending).await;
    }

    async fn resolve_enchanting(&self, permit: &mut SpellLanePermit, pending: PendingEnchanting) {
        ComposedFreshAdmission::resolve_enchanting(self, permit, pending).await;
    }

    async fn resolve_ranged_shot(&self, permit: &mut SpellLanePermit, attempt: PendingShot) {
        ComposedFreshAdmission::resolve_ranged_shot(self, permit, attempt).await;
    }

    fn reward_table(&self) -> &CreatureRewardTable {
        ComposedFreshAdmission::reward_table(self)
    }

    fn rooms(&self) -> &SeamRooms<'_> {
        self.owners.rooms()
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

    fn seal_native_health_names(
        &self,
        runtime: &ChannelRuntimeV1,
        outcome: ReadNativeHealthNames,
    ) -> Result<NativeHealthNamesData, ()> {
        self.owners.seal_native_health_names(runtime, outcome)
    }

    fn seal_native_health_observations(
        &self,
        runtime: &ChannelRuntimeV1,
        read: ReadNativeHealthNames,
    ) -> Result<Vec<oteryn_gameplay_entities::NativeHealthChangeObservation>, ()> {
        self.owners.seal_native_health_observations(runtime, read)
    }

    fn seasonal_regeneration_deadline(&self) -> Option<(std::time::Instant, u32)> {
        ComposedFreshAdmission::seasonal_regeneration_deadline(self)
    }

    fn shooter_items_free(&self, session: GameSessionId, selected: &SelectedSwing) -> bool {
        ComposedFreshAdmission::shooter_items_free(self, session, selected)
    }

    fn shot_may_hit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        shooter: ExactActorRef,
        target: ExactActorRef,
    ) -> bool {
        ComposedFreshAdmission::shot_may_hit(self, runtime, states, shooter, target)
    }

    fn source_boss_publishing(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::source_boss_publishing(self, session)
    }

    fn stage_shot(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        entry: &ActorAttack,
        selected: &SelectedSwing,
    ) -> Option<StagedShot> {
        ComposedFreshAdmission::stage_shot(
            self, runtime, states, objects, room, content, entry, selected,
        )
    }

    fn stands_still(&self) -> bool {
        self.owners.stands_still()
    }

    async fn training_before_save(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: bool,
    ) -> bool {
        ComposedFreshAdmission::training_before_save(self, actor, session, stop).await
    }

    fn wire_position_frame(&self, runtime: &ChannelRuntimeV1) -> Option<WirePositionFrame> {
        self.owners.wire_position_frame(runtime)
    }

    fn worn_item_used_up(&self, session: GameSessionId) {
        self.owners.worn_item_used_up(session);
    }

    fn activity_account(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        ComposedFreshAdmission::activity_account(self, admitted)
    }

    async fn cast_facts(
        &self,
        admitted: AdmittedSession,
    ) -> Result<oteryn_gameplay_social::spectate::TargetFacts, CastFactsRefusal> {
        ComposedFreshAdmission::cast_facts(self, admitted).await
    }

    async fn cast_map(&self, admitted: AdmittedSession) -> Option<(Viewport, Vec<PublicMedia>)> {
        ComposedFreshAdmission::cast_map(self, admitted).await
    }

    async fn cast_projection_value(
        &self,
        admitted: AdmittedSession,
        viewport: Viewport,
    ) -> Option<(
        Vec<domain::CharacterId>,
        oteryn_gameplay_social::cast::Scene,
        Vec<(domain::CharacterId, CastConsent)>,
        Vec<EntityRef>,
    )> {
        ComposedFreshAdmission::cast_projection_value(self, admitted, viewport).await
    }

    async fn checkpoint_at_actor_end(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        crate::gameplay_transport::item_use::gourmet::checkpoint_at_actor_end(self, actor, session)
            .await
    }

    async fn checkpoint_timed_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> bool {
        ComposedFreshAdmission::checkpoint_timed_equipment(self, actor, session, force).await
    }

    async fn current_quest_fence_within(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        session: GameSessionId,
    ) -> Result<Option<CurrentCharacterGameplayFence>, ()> {
        ComposedFreshAdmission::current_quest_fence_within(self, budget, session).await
    }

    async fn end_door_calls(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::end_door_calls(self, session).await
    }

    fn has_pending_paid_quest_callback(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::has_pending_paid_quest_callback(self, session)
    }

    async fn lift_kept_logout(&self, session: GameSessionId, actor: ExactActorRef) {
        ComposedFreshAdmission::lift_kept_logout(self, session, actor).await;
    }

    async fn newhaven_travel_settled(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        ComposedFreshAdmission::newhaven_travel_settled(self, actor, session).await
    }

    async fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        ComposedFreshAdmission::read_admission_effects(self, session).await
    }

    async fn reconcile_pending_item_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::reconcile_pending_item_effects(self, actor, session).await
    }

    async fn reconcile_reserved_uses_before_control_loss(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::reconcile_reserved_uses_before_control_loss(self, session).await
    }

    async fn recover_pending_soul_war_source_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        ComposedFreshAdmission::recover_pending_soul_war_source_use(self, actor, session).await
    }

    async fn refresh_herald_rune_fields(&self) -> Option<()> {
        crate::gameplay_transport::loop_move::refresh_herald_rune_fields(self).await
    }

    async fn resolve_cloak_blood_steps(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, HolderBusy> {
        ComposedFreshAdmission::resolve_cloak_blood_steps(self, permit).await
    }

    async fn resolve_player_trades(&self, permit: &SpellLanePermit) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::resolve_player_trades(self, permit).await
    }

    async fn resolve_primal_pod_steps(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), DurabilityError> {
        ComposedFreshAdmission::resolve_primal_pod_steps(self, permit).await
    }

    async fn resolve_spite_steps(&self, permit: &SpellLanePermit) -> Result<bool, LaneStepError> {
        ComposedFreshAdmission::resolve_spite_steps(self, permit).await
    }

    fn rune_charge(
        &self,
        command: UseCommand,
        fence: &CurrentCharacterItemFence,
        carried: &ItemUseInventory,
        item: &InventoryItem,
    ) -> Result<(QueuedItem, ItemUseInventory), UseDisposition> {
        oteryn_gameplay_dispatch_items::gameplay_transport::item_use::from_memory::rune_charge(
            command, fence, carried, item,
        )
    }

    async fn settle_paid_quest_callbacks(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::settle_paid_quest_callbacks(self, session).await
    }
}
