//! Everything that the social features use from the rest of the transport. The other files of this
//! feature name no module outside it, except in tests.
use crate::durability::CheckoutResult;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::guild_intent::GuildReply;
use crate::gameplay_transport::team_finder_leader::TeamFinderNotice;
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::OwnerCopies;
use oteryn_gameplay_dispatch_core::gameplay_transport::raid_notices::ServerMessageHub;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use std::future::Future;

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionRetryBudget, flag_lane_checkout};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmissionRefusal, AdmittedSession};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::house_guild_command::HouseGuildCommandReceipt;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;

/// The owners of one admission as the social features use them.
pub struct SocialOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for SocialOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the social features need from owners that the core does not hold. The dispatch implements
/// it.
pub trait SocialHost: Sync {
    fn bind_use_receipt(&self, command: CommandRef, wire: &[u8], receipt: UseReceipt)
    -> Option<()>;
    fn chat(&self) -> &ChatRuntime;
    fn current_house_actor(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
    ) -> bool;
    /// Called while the runtime is locked.
    fn guildhall_leadership(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> impl Future<Output = Result<GuildReply, RefusalDetail>>;
    fn owner_copies(&self) -> &OwnerCopies;
    fn remember_team_finder_notice(
        &self,
        admitted: AdmittedSession,
        command: u64,
        notice: Option<TeamFinderNotice>,
    );
    fn resident_origin(&self, admitted: AdmittedSession) -> impl Future<Output = Option<[u8; 16]>>;
    fn retain_house_guild_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        request: HouseGuildCommandReceipt,
    );
    fn server_messages(&self) -> &ServerMessageHub;
    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]>;
    fn take_team_finder_notice(
        &self,
        admitted: AdmittedSession,
        command: u64,
    ) -> Option<TeamFinderNotice>;
    fn team_finder_premium_accounts(&self) -> Vec<Vec<u8>>;
    fn try_spell_lane_permit(&self) -> impl Future<Output = CheckoutResult<SpellLanePermit>>;
}
