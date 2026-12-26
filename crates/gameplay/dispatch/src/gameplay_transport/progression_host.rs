//! Gives `oteryn-gameplay-dispatch-progression` the owners it needs.
use super::AdmissionRetryBudget;
use super::CheckoutOutcome;
use super::ComposedFreshAdmission;
use super::SessionProgressionBinding;
use super::actor_spell::ChannelSpellStates;
use super::actor_spell::TrainingSave;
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
use crate::domain::CharacterId;
use crate::domain::premium::PremiumGate;
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ExactActorRef;
use crate::foundation::{CommandRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_progression::gameplay_transport::host::{
    ProgressionHost, ProgressionOwner,
};
use oteryn_protocol_oteryn::charm_progression::catalogue::Page;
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

    async fn save_weapon_proficiency(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> TrainingSave {
        ComposedFreshAdmission::save_weapon_proficiency(self, actor, session, force).await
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
}
