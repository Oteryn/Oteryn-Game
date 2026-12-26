//! Gives `oteryn-gameplay-dispatch-social` the owners it needs.
use super::ComposedFreshAdmission;
use super::chat_intent::ChatRuntime;
use super::connection::AdmittedSession;
use super::guild_intent::GuildReply;
use super::owner_copy::OwnerCopies;
use super::raid_notices::ServerMessageHub;
use super::session_ingress::UseReceipt;
use super::team_finder_leader::TeamFinderNotice;
use super::use_receipt_recovery::HouseGuildCommandReceipt;
use crate::durability::CheckoutResult;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_social::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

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
        ComposedFreshAdmission::guildhall_leadership(self, admitted, id, payload).await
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
}
