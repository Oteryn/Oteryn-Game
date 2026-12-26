//! What the spells and the combat use from the rest of the transport.

use crate::content::NativeEntryMovementCells;
use crate::domain::CharacterId;
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_death::CommittedCharacterDeath;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::cyclopedia_character::combat::CombatSnapshotReceipt;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseInventory;
use crate::durability::spell_item_transaction::StandingTileWrite;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::durability::{CheckoutResult, DurabilityError, HolderBusy, character_equipment};
use crate::foundation::runtime_actor_spell_types::CombatBatchReceipt;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::map::boot::BundleMap;
use crate::spell::SpellDefinition;
use crate::spell::chain::TilePosition;
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, SpellCastOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::analytics_spool::Cause;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::entries::SwingCaller;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::ChannelJournal;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementAvailability;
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
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::sync::Arc;
use tokio::sync::MutexGuard;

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

    fn auto_attack_turn(
        &self,
        now: Option<SemanticTimeMicros>,
        caller: SwingCaller,
        starved: &mut bool,
    ) -> impl Future<Output = ()> + Send;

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

    fn cast_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;

    fn commit_agent_jam(
        &self,
        permit: &SpellLanePermit,
        command: UseCommand,
        tool: [u8; 16],
        intent: Vec<u8>,
    ) -> impl Future<Output = Result<UseOutcome, Option<HolderBusy>>>;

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

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    fn owes_training(&self, session: GameSessionId) -> bool;

    fn owner_now(&self) -> SemanticTimeMicros;

    fn read_current_equipment(
        &self,
        game_session_id: GameSessionId,
    ) -> impl Future<Output = Option<character_equipment::EquipmentSnapshot>>;

    fn read_native_health_names(
        &self,
        permit: &SpellLanePermit,
    ) -> impl Future<Output = Result<ReadNativeHealthNames, KillDrainError>>;

    fn read_prepared_native_health_names(
        &self,
        permit: &SpellLanePermit,
        prepared: PreparedNativeHealthNames,
    ) -> impl Future<Output = ReadNativeHealthNames>;

    fn record_spell_kills<'r>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    ) -> impl Future<Output = ()>;

    fn record_spell_kills_locked<'r>(
        &self,
        attack: &ChannelAttackStates,
        states: &ChannelSpellStates,
        runtime: &mut ChannelRuntimeV1,
        receipts: impl Iterator<Item = &'r CombatBatchReceipt>,
    );

    fn refresh_cyclopedia_combat(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_fence: Option<CurrentCharacterItemFence>,
    ) -> impl Future<Output = Result<CombatSnapshotReceipt, ()>>;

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

    fn source_boss_publishing(&self, session: GameSessionId) -> bool;

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;

    fn spend_weapon_charge(&self, session: GameSessionId);

    fn stands_still(&self) -> bool;

    fn training_before_save(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: bool,
    ) -> impl Future<Output = bool>;

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    >;

    fn wire_position_frame(&self, runtime: &ChannelRuntimeV1) -> Option<WirePositionFrame>;

    fn worn_item_used_up(&self, session: GameSessionId);
}
