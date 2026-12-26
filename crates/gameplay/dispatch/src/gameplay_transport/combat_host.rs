//! Gives `oteryn-gameplay-dispatch-combat` what it needs from the composed admission.
use super::ComposedFreshAdmission;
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
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::{
    CastCaller, NativeCastDispatch,
};
use oteryn_gameplay_dispatch_combat::gameplay_transport::host::{CombatHost, CombatOwner};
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
    fn cake_regeneration_deadline(&self) -> Option<std::time::Instant> {
        ComposedFreshAdmission::cake_regeneration_deadline(self)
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

    fn cast_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::cast_spell_lane_permit(self)
    }

    async fn drain_step_publication(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<MovementPositionSnapshot>, StepDrainError> {
        ComposedFreshAdmission::drain_step_publication(self, actor, session).await
    }

    fn drop_harmed_copies(&self, sessions: [GameSessionId; 2]) {
        ComposedFreshAdmission::drop_harmed_copies(self, sessions);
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

    async fn list_training(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Option<TrainingSave> {
        ComposedFreshAdmission::list_training(self, actor, session, force, budget).await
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

    async fn refuse_unstarted_native_cast(
        &self,
        exit: &'static str,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        ComposedFreshAdmission::refuse_unstarted_native_cast(self, exit, actor, command, native)
            .await
    }

    fn rooms(&self) -> &SeamRooms<'_> {
        ComposedFreshAdmission::rooms(self)
    }

    async fn run_deferred_prey_load(&self) {
        ComposedFreshAdmission::run_deferred_prey_load(self).await;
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

    fn seasonal_regeneration_deadline(&self) -> Option<(std::time::Instant, u32)> {
        ComposedFreshAdmission::seasonal_regeneration_deadline(self)
    }

    async fn settle_unreached_cast(
        &self,
        caller: CastCaller,
        exit: &'static str,
        error: &CharacterAuthorityError,
        actor: ExactActorRef,
        command: CommandRef,
        native: &NativeGameplayState,
    ) -> NativeCastDispatch {
        ComposedFreshAdmission::settle_unreached_cast(
            self, caller, exit, error, actor, command, native,
        )
        .await
    }

    fn source_boss_publishing(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::source_boss_publishing(self, session)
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
}
