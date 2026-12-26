//! Everything that mail uses from the rest of the transport. The other files of this feature
//! name no module outside it.
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use std::future::Future;

pub(super) use crate::durability::item_loop_move::LoopMoveRefusal;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position;
#[cfg(any(test, feature = "test-support"))]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    self, record_read_failed, record_use_error,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::LoopMoveResult;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::{
    ItemMutationReceipt, UseReceipt,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::house_command::HouseCommandReceipt;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, checkout_outcome, flag_checkout, park_command,
};

/// The spell states of the Channel while mail holds their lock.
pub trait MailSpellStates {
    fn has_pending_spell_commit(&self, actor: ExactActorRef, session: GameSessionId) -> bool;
    fn is_dead(&self, actor: ExactActorRef) -> bool;
    fn spell_idle(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool;
}

/// What mail needs from owners that the core does not hold. The dispatch implements it.
pub trait MailHost: Sync {
    /// Waits for the lock of the spell states, which is always taken after the runtime.
    fn lock_spell_states(&self) -> impl Future<Output = impl MailSpellStates>;
    fn spell_lane_permit(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn resident_origin(&self, admitted: AdmittedSession) -> impl Future<Output = Option<[u8; 16]>>;
    fn physical_service(&self, session: GameSessionId) -> bool;
    fn set_use_receipt(&self, command: CommandRef, receipt: UseReceipt);
    fn complete_reconciled(&self, command: CommandRef, refused: bool, reply: &[u8]) -> Option<()>;
    fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt);
    fn mark_house_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: HouseCommandReceipt,
    );
}
