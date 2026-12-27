//! Gives `oteryn-gameplay-dispatch-social` the owners it needs.
use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::appearance_change::observation::observe;
use super::chat_intent::ChatRuntime;
use super::connection::AdmittedSession;
use super::guild_intent::GuildReply;
use super::owner_copy::OwnerCopies;
use super::raid_notices::ServerMessageHub;
use super::session_ingress::UseReceipt;
use super::team_finder_leader::TeamFinderNotice;
use super::use_receipt_recovery::HouseGuildCommandReceipt;
use crate::domain::premium::PremiumGate;
use crate::durability::CheckoutResult;
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::analyser::AnalyserStreams;
use oteryn_gameplay_dispatch_core::gameplay_transport::appearance_change::Observation;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::CombatLockFact;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::party_skull::PartyIconUpdates;
use oteryn_gameplay_dispatch_social::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;
use tokio::sync::{Mutex, MutexGuard};

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn social(&self) -> SocialOwner<'_, 'a, 'f, 's, Self> {
        SocialOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl SocialHost for ComposedFreshAdmission<'_, '_, '_> {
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

    fn chat(&self) -> &ChatRuntime {
        &self.states.chat
    }

    fn current_house_actor(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
    ) -> bool {
        super::house_transfer::current_house_actor(runtime, actor, session, fence)
    }

    async fn guildhall_leadership(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Result<GuildReply, RefusalDetail> {
        self.house()
            .guildhall_leadership(admitted, id, payload)
            .await
    }

    fn owner_copies(&self) -> &OwnerCopies {
        &self.states.owner_copies
    }

    fn remember_team_finder_notice(
        &self,
        admitted: AdmittedSession,
        command: u64,
        notice: Option<TeamFinderNotice>,
    ) {
        self.states
            .command_ingress
            .remember_team_finder_notice(admitted, command, notice);
    }

    async fn resident_origin(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        ComposedFreshAdmission::resident_origin(self, admitted).await
    }

    fn retain_house_guild_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        request: HouseGuildCommandReceipt,
    ) {
        ComposedFreshAdmission::retain_house_guild_command(self, command, fence, request);
    }

    fn server_messages(&self) -> &ServerMessageHub {
        &self.states.server_messages
    }

    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        ComposedFreshAdmission::session_account(self, session)
    }

    fn take_team_finder_notice(
        &self,
        admitted: AdmittedSession,
        command: u64,
    ) -> Option<TeamFinderNotice> {
        self.states
            .command_ingress
            .take_team_finder_notice(admitted, command)
    }

    fn team_finder_premium_accounts(&self) -> Vec<Vec<u8>> {
        ComposedFreshAdmission::team_finder_premium_accounts(self)
    }

    async fn try_spell_lane_permit(&self) -> CheckoutResult<SpellLanePermit> {
        ComposedFreshAdmission::try_spell_lane_permit(self).await
    }

    async fn await_current_join_transport(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<MutexGuard<'_, ChannelSpellStates>> {
        ComposedFreshAdmission::await_current_join_transport(self, actor, admitted).await
    }

    fn command_pending(&self, command: CommandRef) -> bool {
        self.states.command_ingress.pending(command)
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

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    async fn persist_chat_mute(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::persist_chat_mute(self, session).await
    }

    async fn private_channel_mute_wait(&self, session: GameSessionId) -> Option<u32> {
        ComposedFreshAdmission::private_channel_mute_wait(self, session).await
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn spell_states(&self) -> &Mutex<ChannelSpellStates> {
        &self.states.spell_states
    }

    async fn staff_mute_wait(&self, session: GameSessionId) -> Option<u32> {
        ComposedFreshAdmission::staff_mute_wait(self, session).await
    }

    fn analyser(&self) -> &AnalyserStreams {
        &self.states.analyser
    }

    fn attack(&self) -> &Mutex<ChannelAttackStates> {
        &self.states.attack
    }

    async fn combat_lock_fact(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> CombatLockFact {
        ComposedFreshAdmission::combat_lock_fact(self, actor, session).await
    }

    fn forget_kill_copies(&self) {
        self.states.kill_copies.forget_all();
    }

    async fn observe_appearance(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        empty_outfit: bool,
        entities: Vec<EntityRef>,
    ) -> Option<Observation> {
        observe(self, actor, session, empty_outfit, entities).await
    }

    async fn optional_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        ComposedFreshAdmission::optional_spell_lane_permit(self).await
    }

    fn party_icon_updates(&self) -> &PartyIconUpdates {
        &self.states.party_icon_updates
    }

    async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::queued_spell_lane(self).await
    }

    async fn spell_lane_permit(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::spell_lane_permit(self).await
    }
}
