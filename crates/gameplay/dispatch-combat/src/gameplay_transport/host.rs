//! What the spells and the combat use from the rest of the transport.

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
use crate::gameplay_transport::attack::drain::{AttackOwners, PvpEquipment};
use crate::gameplay_transport::attack::ranged::{
    PendingShot, ShotImpact, ShotPayment, ShotPlayers, StagedShot,
};
use crate::gameplay_transport::cast::CastFactsRefusal;
use crate::gameplay_transport::cast::viewer::Viewport;
use crate::gameplay_transport::pvp_live::{PreparedPvpTarget, PvpSwingTarget, StagedPvpEquipment};
use crate::map::boot::BundleMap;
use crate::spell::SpellDefinition;
use crate::spell::chain::TilePosition;
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::world_runtime::LocalObjectRuntime;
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
use std::future::Future;
use std::sync::Arc;
use tokio::sync::MutexGuard;

/// The viewers of a cast, its scene, the consents it rests on and the entities it shows.
pub type CastProjection = (
    Vec<domain::CharacterId>,
    oteryn_gameplay_social::cast::Scene,
    Vec<(domain::CharacterId, CastConsent)>,
    Vec<EntityRef>,
);

/// The owners of one admission as the combat uses them.
pub struct CombatOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for CombatOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the combat needs from the composed admission. The dispatch implements it.
pub trait CombatHost: Sync {
    fn apply_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
        death: &CommittedCharacterDeath,
    ) -> impl Future<Output = Result<(), CharacterProgressionError>>;

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool;

    fn bounty_talisman_for_session(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Result<BountyTalismanSnapshot, CharacterProgressionError>>;

    fn bundle_map(&self) -> Option<&BundleMap>;

    fn cake_regeneration_deadline(&self) -> Option<std::time::Instant>;

    fn capture_native_health_names(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<PreparedNativeHealthNames, ()>;

    fn carried_copy(
        &self,
        journal: &ChannelJournal,
        session: SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Option<Arc<ItemUseInventory>>>;

    fn cast_actor_spell(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        intent: SpellCastIntent,
    ) -> impl Future<Output = SpellCastOutcome>;

    fn commit_agent_jam(
        &self,
        permit: &SpellLanePermit,
        command: UseCommand,
        tool: [u8; 16],
        intent: Vec<u8>,
    ) -> impl Future<Output = Result<UseOutcome, Option<HolderBusy>>>;

    fn commit_ranged_shot(
        &self,
        window: &mut SpellCommitWindow<'_, PendingShot>,
    ) -> impl std::future::Future<Output = ShotPayment>;

    fn drain_cloak_blood_with_permit(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<bool, KillDrainError>>;

    fn drain_native_quest_hits(&self) -> impl Future<Output = bool>;

    fn drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<MovementPositionSnapshot>, StepDrainError>>;

    fn drome_item_changes_allowed(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        cells: impl Iterator<Item = TilePosition>,
    ) -> bool;

    fn effective_rooms(&self) -> &SeamRooms<'_>;

    fn ensure_source_map_initialized(&self) -> impl Future<Output = bool>;

    fn equipped_field_damage(
        &self,
        tx: &mut Type2Transaction<'_>,
        write: &StandingTileWrite<'_>,
        element: DotElement,
        damage: u32,
        initial: bool,
        cycle: [u8; 32],
    ) -> impl Future<Output = Result<u32, DurabilityError>> + Send;

    fn gourmet_checkpoint(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = bool>;

    fn imbuement_availability(&self, session: Option<GameSessionId>) -> ImbuementAvailability;

    fn install_cast_proficiency(&self, spell: &SpellDefinition, owned: &mut OwnedCastFacts);

    fn journal_of(
        &self,
        fence: &CurrentCharacterItemFence,
    ) -> Option<(&ChannelJournal, SaveSession)>;

    fn list_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = Option<TrainingSave>>;

    fn lock_attack_owners(&self) -> impl Future<Output = AttackOwners<'_>>;

    fn lock_spell_cast_owners(
        &self,
        needs_objects: bool,
    ) -> impl Future<
        Output = (
            MutexGuard<'_, ChannelRuntimeV1>,
            MutexGuard<'_, ChannelSpellStates>,
            Option<MutexGuard<'_, LocalObjectRuntime>>,
        ),
    > + Send;

    fn lock_training_turn(
        &self,
        character: CharacterId,
    ) -> impl Future<
        Output = Result<
            (
                RevisionSlot,
                tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
                tokio::sync::MutexGuard<'_, ChannelSpellStates>,
            ),
            DurabilityError,
        >,
    >;

    fn movement_cells(&self) -> &NativeEntryMovementCells;

    fn next_round_trains(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn observe_committed_death(
        &self,
        fence: CurrentCharacterGameplayFence,
        account_id: String,
        death: &CommittedCharacterDeath,
        cause: Cause,
    );

    fn owes_training(&self, session: GameSessionId) -> bool;

    fn owner_now(&self) -> SemanticTimeMicros;

    #[allow(clippy::too_many_arguments)]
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
    ) -> Option<ShotImpact>;

    #[allow(clippy::too_many_arguments)]
    fn prepare_ranged_shot(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        actor: ExactActorRef,
        session: GameSessionId,
        selected: &SelectedSwing,
        staged: &StagedShot,
    ) -> impl Future<Output = Option<PendingShot>>;

    fn read_current_equipment(
        &self,
        game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<character_equipment::EquipmentSnapshot>>;

    fn read_impact_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
    ) -> impl Future<Output = Result<Option<PvpSwingTarget<'a>>, DurabilityError>>;

    fn read_native_health_names(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<ReadNativeHealthNames, KillDrainError>>;

    fn read_prepared_native_health_names(
        &self,
        permit: &SpellLanePermit,
        prepared: PreparedNativeHealthNames,
    ) -> impl Future<Output = ReadNativeHealthNames> + Send;

    #[allow(clippy::too_many_arguments)]
    fn read_shot_players(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        attempt: &PendingShot,
        players: &mut ShotPlayers,
        equipment: &PvpEquipment,
    ) -> impl std::future::Future<Output = bool>;

    fn read_swing_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
    ) -> impl Future<Output = Result<Option<PvpSwingTarget<'a>>, DurabilityError>>;

    fn record_creature_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        sink: KillSink<'_>,
        target: ExactActorRef,
        lethal: CapturedRewardPrincipal,
        now_ms: u64,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    );

    fn record_spell_kills(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        receipts: &[&CombatBatchReceipt],
    ) -> impl Future<Output = ()> + Send;

    fn record_spell_kills_locked<'r>(
        &self,
        attack: &ChannelAttackStates,
        states: &ChannelSpellStates,
        runtime: &mut ChannelRuntimeV1,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    );

    fn resolve_condition_potion_attempt(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingConditionPotion,
    ) -> impl Future<Output = Result<(), DurabilityError>> + Send;

    fn resolve_elemental_arrival(
        &self,
        permit: &mut SpellLanePermit,
        pending: PendingElementalArrival,
    ) -> impl Future<Output = ()> + Send;

    fn resolve_enchanting(
        &self,
        permit: &mut SpellLanePermit,
        pending: PendingEnchanting,
    ) -> impl Future<Output = ()> + Send;

    fn resolve_ranged_shot(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingShot,
    ) -> impl Future<Output = ()> + Send;

    fn reward_table(&self) -> &CreatureRewardTable;

    fn rooms(&self) -> &SeamRooms<'_>;

    fn run_deferred_prey_load(&self) -> impl Future<Output = ()>;

    fn runtime_floor(&self, floor: i16) -> i16;

    fn save_hunting_stamina_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = TrainingSave>;

    fn save_resting_stamina_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = TrainingSave>;

    fn save_weapon_proficiency_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = TrainingSave>;

    fn schedule_quest_refresh(&self, session: GameSessionId);

    fn seal_native_health_names(
        &self,
        runtime: &ChannelRuntimeV1,
        outcome: ReadNativeHealthNames,
    ) -> Result<NativeHealthNamesData, ()>;

    fn seal_native_health_observations(
        &self,
        runtime: &ChannelRuntimeV1,
        read: ReadNativeHealthNames,
    ) -> Result<Vec<oteryn_gameplay_entities::NativeHealthChangeObservation>, ()>;

    fn seasonal_regeneration_deadline(&self) -> Option<(std::time::Instant, u32)>;

    fn shooter_items_free(&self, session: GameSessionId, selected: &SelectedSwing) -> bool;

    fn shot_may_hit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        shooter: ExactActorRef,
        target: ExactActorRef,
    ) -> bool;

    fn source_boss_publishing(&self, session: GameSessionId) -> bool;

    #[allow(clippy::too_many_arguments)]
    fn stage_shot(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        entry: &ActorAttack,
        selected: &SelectedSwing,
    ) -> Option<StagedShot>;

    fn stands_still(&self) -> bool;

    fn training_before_save(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: bool,
    ) -> impl Future<Output = bool>;

    fn wire_position_frame(&self, runtime: &ChannelRuntimeV1) -> Option<WirePositionFrame>;

    fn worn_item_used_up(&self, session: GameSessionId);

    fn activity_account(&self, admitted: AdmittedSession) -> Option<[u8; 16]>;

    fn cast_facts(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Result<oteryn_gameplay_social::spectate::TargetFacts, CastFactsRefusal>>;

    fn cast_map(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Option<(Viewport, Vec<PublicMedia>)>>;

    fn cast_projection_value(
        &self,
        admitted: AdmittedSession,
        viewport: Viewport,
    ) -> impl Future<Output = Option<CastProjection>>;

    fn checkpoint_at_actor_end(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn checkpoint_timed_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = bool>;

    fn current_quest_fence_within(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<CurrentCharacterGameplayFence>, ()>>;

    fn end_door_calls(&self, session: GameSessionId) -> impl Future<Output = bool>;

    fn has_pending_paid_quest_callback(&self, session: GameSessionId) -> bool;

    fn lift_kept_logout(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> impl Future<Output = ()>;

    fn newhaven_travel_settled(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<AdmissionEffects>, ()>>;

    fn reconcile_pending_item_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn reconcile_reserved_uses_before_control_loss(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn recover_pending_soul_war_source_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn refresh_herald_rune_fields(&self) -> impl Future<Output = Option<()>> + Send;

    fn resolve_cloak_blood_steps(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<bool, HolderBusy>> + Send;

    fn resolve_player_trades(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<(), DurabilityError>> + Send;

    fn resolve_primal_pod_steps(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<(), DurabilityError>> + Send;

    fn resolve_spite_steps(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<bool, LaneStepError>> + Send;

    fn rune_charge(
        &self,
        command: UseCommand,
        fence: &CurrentCharacterItemFence,
        carried: &ItemUseInventory,
        item: &InventoryItem,
    ) -> Result<(QueuedItem, ItemUseInventory), UseDisposition>;

    fn settle_paid_quest_callbacks(&self, session: GameSessionId) -> impl Future<Output = bool>;
}
