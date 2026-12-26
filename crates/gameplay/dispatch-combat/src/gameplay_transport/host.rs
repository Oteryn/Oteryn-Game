//! What the spells and the combat use from the rest of the transport.

use crate::content::NativeEntryMovementCells;
use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::spell_item_transaction::StandingTileWrite;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementPositionSnapshot,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::{CastCaller, NativeCastDispatch};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, SpellCastOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementAvailability;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::StepDrainError;
use oteryn_gameplay_dispatch_core::gameplay_transport::seam_rooms::SeamRooms;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;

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
    fn cake_regeneration_deadline(&self) -> Option<std::time::Instant>;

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

    fn drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<MovementPositionSnapshot>, StepDrainError>>;

    fn drop_harmed_copies(&self, sessions: [GameSessionId; 2]);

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

    fn list_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = Option<TrainingSave>>;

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

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    fn owes_training(&self, session: GameSessionId) -> bool;

    fn owner_now(&self) -> SemanticTimeMicros;

    fn refuse_unstarted_native_cast(
        &self,
        exit: &'static str,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> impl Future<Output = NativeCastDispatch>;

    fn rooms(&self) -> &SeamRooms<'_>;

    fn run_deferred_prey_load(&self) -> impl Future<Output = ()>;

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

    fn seasonal_regeneration_deadline(&self) -> Option<(std::time::Instant, u32)>;

    fn settle_unreached_cast(
        &self,
        caller: CastCaller,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> impl Future<Output = NativeCastDispatch>;

    fn source_boss_publishing(&self, session: GameSessionId) -> bool;

    fn stands_still(&self) -> bool;

    fn training_before_save(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        stop: bool,
    ) -> impl Future<Output = bool>;
}
