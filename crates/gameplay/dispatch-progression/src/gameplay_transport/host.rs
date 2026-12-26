//! Everything that the progression uses from the rest of the transport. The other files of this
//! feature name no module outside it, except in tests.
use crate::domain::premium::PremiumGate;
use crate::foundation::{CommandRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_protocol_oteryn::charm_progression::catalogue::Page;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::future::Future;
use tokio::sync::Mutex;

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::{
    BundleMapPosition, bundle_map_position,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current_once;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    current_write, record_prewrite_read_error, record_read_failed, record_unresolved,
    record_use_error,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, UseCommand, UseOutcome,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{
    ItemKey, SessionItemView,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::{
    derived, unix_ms_now,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, checkout_outcome, park_command,
};
pub(crate) use oteryn_gameplay_items::item_ref_admission::generation_item_facts;

/// The owners of one admission as the progression uses them.
pub struct ProgressionOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for ProgressionOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the progression needs from owners that the core does not hold. The dispatch implements it.
pub trait ProgressionHost: Sync {
    /// Always locked after `runtime`, never before.
    fn spell_states(&self) -> &Mutex<ChannelSpellStates>;
    fn session_premium_gate(&self, session: GameSessionId) -> impl Future<Output = PremiumGate>;
    fn bind_use_receipt(&self, command: CommandRef, wire: &[u8], receipt: UseReceipt)
    -> Option<()>;
    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool;
    fn clear_unissued_imbuement(&self, command: CommandRef, binding: [u8; 32]);
    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition);
    fn complete_reconciled(
        &self,
        command: CommandRef,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()>;
    /// `page` with the completions of the Echo Warden.
    fn echo_warden_bestiary_page(
        &self,
        admitted: AdmittedSession,
        page: Page,
    ) -> impl Future<Output = GuildReply>;
}
