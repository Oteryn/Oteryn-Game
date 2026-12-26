//! Everything that the Store uses from the rest of the transport. The other files of this
//! feature name no module outside it.
use super::{StorePlatform, StorePurchaseMode};
use crate::domain::CharacterId;
use crate::durability::CheckoutResult;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::prey::PreyStoreDelivery;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::store::{DeliveryReceipt, ExperienceRedemption};
use crate::durability::task_board::TaskBoardCatalogue;
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::spell::Vocation;
use oteryn_protocol_oteryn::CommandStatus;
use std::future::Future;
use std::sync::Arc;

pub(super) use crate::durability::fresh_admission::FreshAdmissionStore;
pub(super) use crate::foundation::GameSessionState;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    ReceiptOutcome, ReceiptReadFailure, WriteState, record_committed, record_house_commit_issue,
    record_unresolved, unresolved_write,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::retain_join_name;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::house_wrap::wrappable_furniture;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeInboxItemWeights, NativeItemWeights, pinned_index,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::usable_by_vocation;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::store::Completion;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::store::purchase_recovery::Recovery as PurchaseRecovery;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, flag_checkout_ref, flag_lane_checkout, item_fence_of, observe_parking,
    operator_event, park_command, pending_holder_busy,
};
pub(super) use oteryn_gameplay_items::item_ref_admission::{
    generation_inbox_item_facts, generation_item_facts,
};

/// What the Store needs from owners that the core does not hold. The dispatch implements it.
pub trait StoreHost: ImbuementHost + Sync {
    /// The node's Platform Store client; `None` refuses every purchase as disabled.
    fn store(&self) -> Option<&StorePlatform>;
    fn store_purchases(&self) -> StorePurchaseMode;
    fn remember_use_wire(&self, command: CommandRef, wire: &[u8]) -> Option<()>;
    fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>);
    fn bind_store_purchase(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        wire: &[u8],
        create: impl FnOnce() -> PurchaseRecovery,
    ) -> Option<PurchaseRecovery>;
    fn complete_reconciled(&self, command: CommandRef, refused: bool, reply: &[u8]) -> Option<()>;
    fn settle_completion(
        &self,
        completion: &Completion,
        outcome: ReceiptOutcome<(CommandStatus, Vec<u8>)>,
    ) -> ReceiptOutcome<(CommandStatus, Vec<u8>)>;
    fn mark_level_refresh(&self, character: CharacterId);
    /// Waits for the save of the remembered actions; true while it is late.
    fn stored_items_behind(&self, fence: &CurrentCharacterItemFence) -> impl Future<Output = bool>;
    /// The vocation of the actor, `None` while it has no live spell state.
    fn vocation(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Option<Vocation>>;
    fn try_spell_lane_permit(&self) -> impl Future<Output = CheckoutResult<SpellLanePermit>>;
    /// Who answers a Death Redemption; `None` for an unbound session.
    fn experience_redemption(
        &self,
        session: GameSessionId,
    ) -> Option<Arc<dyn ExperienceRedemption>>;
    fn task_board_catalogue(&self) -> Option<TaskBoardCatalogue>;
    fn prey_available(&self) -> bool;
    fn admit_prey_with_budget(
        &self,
        admitted: AdmittedSession,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> impl Future<Output = Result<(), AdmissionRefusal>>;
    fn deliver_prey_store(
        &self,
        admitted: AdmittedSession,
        delivery: PreyStoreDelivery,
        slot_purchase: Option<[u8; 16]>,
    ) -> impl Future<Output = Option<DeliveryReceipt>>;
}
