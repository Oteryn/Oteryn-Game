use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn trade_source_closed(
        &self,
        admitted: AdmittedSession,
        source: ItemKey,
    ) -> Option<()> {
        let ItemKey::Instance(source) = source else {
            return Some(());
        };
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_PLAYER_TRADE_V1)
        {
            return Some(());
        }
        let session = admitted.game_session_id;
        let trades = &self.states.player_trades;
        // This only withdraws a live offer. The book serializes cancellation
        // with publication of a frozen request, independently of runtime reads.
        let mut book = trades.0.lock().ok()?;
        let Some(record) = book.record_ref(session) else {
            return Some(());
        };
        let side = usize::from(record.sessions[1] == session);
        // Trade roots are direct entries in the offerer's captured main backpack.
        if record.request.is_some()
            || record.offers[side].is_none()
            || !record.backpacks[side]
                .as_ref()
                .is_some_and(|backpack| backpack.backpack.item_instance_id == source)
        {
            return Some(());
        }
        let live = book.live.get(&session)?;
        if Some(live.actor) != admitted.runtime_actor
            || live.admitted.item_fence != admitted.item_fence
            || live.admitted.continuity.connection_generation
                != admitted.continuity.connection_generation
            || !admitted.item_fence.is_some_and(|fence| {
                fence.runtime_scope == record.binding.runtime_scope()
                    && fence.scope_ownership_generation == record.binding.scope_generation()
            })
        {
            return Some(());
        }
        let record = record.clone();
        book.close(&record, ResultCode::Cancelled)?;
        trades.1.notify_waiters();
        Some(())
    }
}
