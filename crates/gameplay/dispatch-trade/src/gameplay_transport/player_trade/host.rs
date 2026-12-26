//! Everything that the trade uses from the rest of the transport. The other files of this
//! feature name no module outside it, except in tests.
use crate::domain::CharacterId;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use oteryn_protocol_oteryn::player_trade::ResultCode;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::ops::Deref;
use std::sync::Arc;

pub(super) use crate::durability::CheckoutOutcome;
pub(super) use crate::durability::fresh_admission::FreshAdmissionStore;
pub(super) use crate::foundation::GameSessionState;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    ChannelJournal, CommitFirst, KeptFreeze, NotReady,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::join_name;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, UseCommand,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, native_item_appearance, pinned_index,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::SAVED_BEFORE_COMMAND;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
#[cfg(any(test, feature = "test-support"))]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::player_trade::STEP_TRADE_CHECKOUT_BARRIER;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, HOLDER_RETRY_FLOOR, item_fence_of, operator_event,
    report_checkout_failure,
};
pub(super) use oteryn_gameplay_items::item_ref_admission::definition_ref;

/// The spell states of the Channel while the trade holds their lock.
pub trait TradeSpellStates {
    fn current_cooldown_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> bool;
    fn has_pending_spell_commit(&self, actor: ExactActorRef, session: GameSessionId) -> bool;
    fn is_dead(&self, actor: ExactActorRef) -> bool;
}

/// What the trade needs from owners that the core does not hold. The dispatch implements it.
pub trait TradeHost: ImbuementHost + Sync {
    fn trades(&self) -> &super::TradeBook;
    fn owner_now(&self) -> SemanticTimeMicros;
    fn lock_spell_states(&self) -> impl Future<Output = impl TradeSpellStates>;
    /// The locked spell states, or `None` while somebody else holds them.
    fn try_spell_states(&self) -> Option<impl TradeSpellStates>;
    fn runtime_with_spell_states(
        &self,
    ) -> impl Future<Output = (impl Deref<Target = ChannelRuntimeV1>, impl TradeSpellStates)>;
    fn try_spell_lane_permit(
        &self,
    ) -> impl Future<Output = crate::durability::CheckoutResult<SpellLanePermit>>;
    /// The unsaved play of the Channel; `None` before its owner starts it.
    fn journal(&self) -> Option<&Arc<ChannelJournal>>;
    fn command_pending(&self, command: CommandRef) -> bool;
    fn complete_trade(&self, command: CommandRef, code: ResultCode) -> Option<()>;
    /// Drops the copy of the worn equipment of `character` when the guard ends.
    fn worn_writing(&self, character: CharacterId) -> impl Send;
    fn source_boss_publishing(&self, session: GameSessionId) -> bool;
    fn speaker_name(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = Result<String, AdmissionRefusal>>;
    /// Whether each of two traders at most two tiles apart sees the other. `from` is the place
    /// of the first.
    fn shown_to_each_other(
        &self,
        runtime: &ChannelRuntimeV1,
        actors: [ExactActorRef; 2],
        from: MovementLocalPosition,
    ) -> bool;
}
