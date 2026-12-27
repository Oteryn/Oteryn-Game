//! Gives `oteryn-gameplay-dispatch-progression` the owners it needs.
use super::CheckoutOutcome;
use super::ComposedFreshAdmission;
use super::SessionProgressionBinding;
use super::actor_spell::ChannelSpellStates;
use super::attack::ChannelAttackStates;
use super::connection::FreshAdmissionAuthority;
use super::connection::{AdmittedSession, UseCommand};
use super::daily_reward::DailyRewardSessions;
use super::guild_intent::GuildReply;
use super::kill_reward::DrainOutcome;
use super::owner_copy::OwnerCopies;
use super::quest_admission::QuestSession;
use super::session_ingress::UseReceipt;
use super::task_board::CachedCatalogue;
use super::weapon_proficiency::WeaponProficiencyDispatch;
use crate::content::creature_reward::CreatureRewardTable;
use crate::domain::CharacterId;
use crate::domain::CharacterRevision;
use crate::domain::premium::PremiumGate;
use crate::durability::DurabilityError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_tutorial::StoredTutorialProgress;
use crate::durability::character_wheel::WheelChangeRequest;
use crate::durability::cyclopedia_character::combat::CombatSnapshotReceipt;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::starter_grant::NewhavenStarterOutcome;
use crate::foundation::ExactActorRef;
use crate::foundation::{CommandRef, GameSessionId};
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::character_info::CharacterInfoReply;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
use oteryn_gameplay_dispatch_progression::gameplay_transport::host::{
    ProgressionHost, ProgressionOwner,
};
use oteryn_gameplay_dispatch_progression::gameplay_transport::wheel_allocation::FencedWheelChange;
use oteryn_protocol_oteryn::charm_progression::catalogue::Page;
use oteryn_protocol_oteryn::cyclopedia_character;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn progression(&self) -> ProgressionOwner<'_, 'a, 'f, 's, Self> {
        ProgressionOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl ProgressionHost for ComposedFreshAdmission<'_, '_, '_> {
    fn spell_states(&self) -> &Mutex<ChannelSpellStates> {
        &self.states.spell_states
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn bind_use_receipt(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: UseReceipt,
    ) -> Option<()> {
        self.states
            .command_ingress
            .bind_use_receipt(command, wire, receipt)
    }

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        ComposedFreshAdmission::bind_use_receipt_owner(self, command, receipt)
    }

    fn clear_unissued_imbuement(&self, command: CommandRef, binding: [u8; 32]) {
        self.states
            .command_ingress
            .clear_unissued_imbuement(command, binding);
    }

    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        ComposedFreshAdmission::complete_consumable(self, command, disposition);
    }

    fn complete_reconciled(
        &self,
        command: CommandRef,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        self.states
            .command_ingress
            .complete_reconciled(command, rejected, payload)
    }

    async fn echo_warden_bestiary_page(&self, admitted: AdmittedSession, page: Page) -> GuildReply {
        ComposedFreshAdmission::echo_warden_bestiary_page(self, admitted, page).await
    }

    fn proficiencies(
        &self,
    ) -> &std::sync::Mutex<HashMap<GameSessionId, WeaponProficiencyDispatch>> {
        &self.states.proficiencies
    }

    fn attack(&self) -> &Mutex<ChannelAttackStates> {
        &self.states.attack
    }

    async fn command_controller_current(&self, admitted: AdmittedSession) -> bool {
        FreshAdmissionAuthority::command_controller_current(self, admitted).await
    }

    fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>) {
        ComposedFreshAdmission::mark_use_receipt(self, command, receipt);
    }

    async fn optional_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        ComposedFreshAdmission::optional_spell_lane_permit(self).await
    }

    fn player_trade_physical(&self, session: GameSessionId, item: Option<[u8; 16]>) -> bool {
        self.states.player_trades.physical(session, item)
    }

    fn progression_binding(
        &self,
        session: GameSessionId,
    ) -> Option<Arc<SessionProgressionBinding>> {
        ComposedFreshAdmission::progression_binding(self, session)
    }

    async fn use_inventory(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<Arc<ItemUseInventory>, ItemUseError> {
        ComposedFreshAdmission::use_inventory(self, fence).await
    }

    async fn wheel_removal_permitted(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        super::wheel_allocation::removal_permitted(self, actor, session).await
    }

    async fn drain_kill_rewards(&self, session: GameSessionId) -> DrainOutcome {
        ComposedFreshAdmission::drain_kill_rewards(self, session).await
    }

    async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::queued_spell_lane(self).await
    }

    fn daily_rewards(&self) -> &DailyRewardSessions {
        &self.states.daily_rewards
    }

    fn install_resting_area(&self, session: GameSessionId, actor: ExactActorRef, streak: u32) {
        self.states.resting_areas.install(session, actor, streak);
    }

    fn player_trade_transitioning(&self, session: GameSessionId) -> bool {
        self.states.player_trades.transitioning(session)
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    async fn commit_quest_keys(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        keys: Vec<String>,
        park_on_busy: bool,
    ) -> bool {
        super::quest_stage_events::commit_keys(self, actor, command, keys, park_on_busy).await
    }

    fn forget_kill_copy(&self, session: GameSessionId) {
        self.states.kill_copies.forget(session);
    }

    fn mark_title_refresh(&self, character: CharacterId) {
        self.states.title_refresh.mark([character]);
    }

    fn owner_copies(&self) -> &OwnerCopies {
        &self.states.owner_copies
    }

    fn quest_sessions(&self) -> &std::sync::Mutex<HashMap<GameSessionId, QuestSession>> {
        &self.states.quest_sessions
    }

    async fn reload_quest_copy(&self, session: GameSessionId) {
        ComposedFreshAdmission::reload_quest_copy(self, session).await;
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    fn task_board_catalogue_cache(&self) -> &std::sync::Mutex<Option<CachedCatalogue>> {
        &self.states.task_board_catalogue
    }

    async fn task_board_lane_after_kills(&self) -> CheckoutOutcome<Option<SpellLanePermit>> {
        ComposedFreshAdmission::task_board_lane_after_kills(self).await
    }

    async fn cyclopedia_movement_speed(
        &self,
        admitted: AdmittedSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<cyclopedia_character::MovementSpeed> {
        ComposedFreshAdmission::cyclopedia_movement_speed(self, admitted, fence).await
    }

    async fn query(&self, admitted: AdmittedSession) -> CharacterInfoReply {
        oteryn_gameplay_dispatch_core::gameplay_transport::premium_overview::query(self, admitted)
            .await
    }

    async fn read_displayed_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<AdmissionEffects>, ()> {
        ComposedFreshAdmission::read_displayed_effects(self, actor, session).await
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

    async fn refresh_wheel_vitals(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        ComposedFreshAdmission::refresh_wheel_vitals(self, actor, session).await
    }

    fn reward_table(&self) -> &CreatureRewardTable {
        ComposedFreshAdmission::reward_table(self)
    }

    async fn wheel_fenced_change(
        &self,
        admitted: AdmittedSession,
        item_fence: CurrentCharacterItemFence,
        request: WheelChangeRequest,
        permit: SpellLanePermit,
    ) -> FencedWheelChange {
        ComposedFreshAdmission::wheel_fenced_change(self, admitted, item_fence, request, permit)
            .await
    }

    async fn enter_soulseal_fight(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        species: String,
    ) -> Result<Option<UseOutcome>, ()> {
        ComposedFreshAdmission::enter_soulseal_fight(self, actor, command, payload, species).await
    }

    async fn grant_newhaven_starter(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> std::result::Result<NewhavenStarterOutcome, DurabilityError> {
        ComposedFreshAdmission::grant_newhaven_starter(self, fence).await
    }

    async fn loaded_cast_facts(
        &self,
        character: CharacterId,
    ) -> Option<(CharacterCastFacts, CharacterRevision, bool)> {
        ComposedFreshAdmission::loaded_cast_facts(self, character).await
    }

    async fn newhaven_kit_has_room(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        choice: Option<u8>,
    ) -> Option<()> {
        ComposedFreshAdmission::newhaven_kit_has_room(self, actor, fence, choice).await
    }

    async fn reconcile_automatic_spells(
        &self,
        character: CharacterId,
        session: GameSessionId,
        revision: CharacterRevision,
        level: u32,
        vocation: Vocation,
    ) -> bool {
        ComposedFreshAdmission::reconcile_automatic_spells(
            self, character, session, revision, level, vocation,
        )
        .await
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

    async fn replay_soulseal_entry(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Result<(), ()> {
        ComposedFreshAdmission::replay_soulseal_entry(self, admitted, id, payload).await
    }

    async fn save_spell_training_checked(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> Result<TrainingSave, DurabilityError> {
        ComposedFreshAdmission::save_spell_training_checked(self, actor, session, force).await
    }

    async fn save_spell_training_checked_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<TrainingSave, DurabilityError> {
        ComposedFreshAdmission::save_spell_training_checked_with_budget(
            self, actor, session, force, budget,
        )
        .await
    }

    async fn tutorial_enabled(&self) -> bool {
        ComposedFreshAdmission::tutorial_enabled(self).await
    }

    async fn tutorial_progress(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Option<StoredTutorialProgress>, ()> {
        self.owners.tutorial_progress(fence).await
    }
}
