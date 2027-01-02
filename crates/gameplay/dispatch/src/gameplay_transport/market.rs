//! Registers the Market of `oteryn-gameplay-dispatch-market` and gives it the owners it needs.
use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::connection::AdmittedSession;
use crate::durability::command_replay::CommittedCommandKey;
use crate::foundation::{ExactActorRef, GameSessionId};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::market::memory;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::market::reply::encode_mutation_reply;
use oteryn_gameplay_dispatch_market::gameplay_transport::market::{
    self as feature, MarketHost, MarketSpellStates, worker,
};
use std::collections::BTreeMap;
use std::sync::Arc;

macro_rules! authority_methods {
    () => {
        fn market_command(
            &self,
            _admitted: AdmittedSession,
            _id: u64,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn market_command(
            &self,
            admitted: AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            crate::gameplay_transport::market::execute(self, admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;

/// The held lock of the spell states.
struct LockedSpellStates<'a>(tokio::sync::MutexGuard<'a, ChannelSpellStates>);

impl MarketSpellStates for LockedSpellStates<'_> {
    fn current_cooldown_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> bool {
        self.0.current_cooldown_transport(actor, session, generation)
    }

    fn has_pending_spell_commit(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0.has_pending_spell_commit(actor, session)
    }

    fn is_dead(&self, actor: ExactActorRef) -> bool {
        self.0.is_dead(actor)
    }
}

impl MarketHost for ComposedFreshAdmission<'_, '_, '_> {
    fn try_spell_states(&self) -> Option<impl MarketSpellStates> {
        self.states.spell_states.try_lock().ok().map(LockedSpellStates)
    }

    fn no_pending_switch(&self, admitted: AdmittedSession) -> bool {
        matches!(self.activity_runtimes.pending_switch(admitted), Ok(None))
    }

    fn player_trade_open(&self, session: GameSessionId) -> bool {
        self.states.player_trades.open(session)
    }

    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        // The inherent method of the same name.
        ComposedFreshAdmission::session_account(self, session)
    }

    fn market_memory(&self) -> &memory::MarketMemory {
        &self.states.market
    }

    fn keep_after_command(&self, session: GameSessionId) {
        self.states.owner_copies.keep_after_command(session);
    }

    fn market_stock(
        &self,
        session: GameSessionId,
        town: u16,
    ) -> Option<Arc<BTreeMap<String, u64>>> {
        self.states.owner_copies.market_stock(session, town)
    }

    fn keep_market_stock(
        &self,
        session: GameSessionId,
        town: u16,
        units: Arc<BTreeMap<String, u64>>,
    ) {
        self.states.owner_copies.keep_market_stock(session, town, units);
    }

    fn retain_committed_receipt(&self, admitted: &AdmittedSession, key: CommittedCommandKey) {
        self.states.command_ingress.retain_committed_receipt(admitted, key);
    }
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    payload: &[u8],
) -> Option<Vec<u8>> {
    feature::execute(owner, owner, admitted, id, payload).await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Fills the memory, then makes one round per second. Never ends.
    pub(in crate::gameplay_transport) async fn keep_market_read(&self) {
        worker::keep_market_read(self, &self.states.market).await;
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn read_market_changes(
        &self,
        settled_before: &mut Option<i64>,
    ) -> Result<(), worker::Unread> {
        worker::read_market_changes(self, &self.states.market, settled_before).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn run_market_jobs(&self) {
        worker::run_market_jobs(self, &self.states.market).await;
    }
}
