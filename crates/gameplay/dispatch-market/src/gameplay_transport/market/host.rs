//! Everything that the Market uses from the rest of the transport. The other files of this
//! feature name no module outside it.
use crate::durability::command_replay::CommittedCommandKey;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::market::memory::MarketMemory;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::depot::locker;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::native_item_appearance;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionOwners, durability_error_token, operator_event,
};

/// The spell states of the Channel while the Market holds their lock.
pub trait MarketSpellStates {
    fn current_cooldown_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> bool;
    fn has_pending_spell_commit(&self, actor: ExactActorRef, session: GameSessionId) -> bool;
    fn is_dead(&self, actor: ExactActorRef) -> bool;
}

/// What the Market needs from owners that the core does not hold. The dispatch implements it.
pub trait MarketHost: Sync {
    /// The locked spell states, or `None` while somebody else holds them.
    fn try_spell_states(&self) -> Option<impl MarketSpellStates>;
    /// Whether the registry proves that no activity switch of this connection is pending.
    fn no_pending_switch(&self, admitted: AdmittedSession) -> bool;
    fn player_trade_open(&self, session: GameSessionId) -> bool;
    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]>;
    fn market_memory(&self) -> &MarketMemory;
    fn keep_after_command(&self, session: GameSessionId);
    fn market_stock(&self, session: GameSessionId, town: u16)
    -> Option<Arc<BTreeMap<String, u64>>>;
    fn keep_market_stock(
        &self,
        session: GameSessionId,
        town: u16,
        units: Arc<BTreeMap<String, u64>>,
    );
    fn retain_committed_receipt(&self, admitted: &AdmittedSession, key: CommittedCommandKey);
}
