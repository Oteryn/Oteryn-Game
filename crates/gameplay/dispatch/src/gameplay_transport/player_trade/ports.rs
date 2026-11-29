use super::*;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn inspection_trade_item(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
    ) -> Option<(
        [u8; 16],
        crate::durability::item_mint::TypedDefinitionRef,
        u32,
    )> {
        let record = self
            .states
            .player_trades
            .0
            .lock()
            .ok()?
            .record(admitted.game_session_id)?;
        if record.request.is_some() {
            return None;
        }
        let lives = self.trade_lives(&record)?;
        let side = usize::from(record.sessions[1] == admitted.game_session_id);
        if lives[side].admitted.continuity.connection_generation
            != admitted.continuity.connection_generation
            || lives[side].admitted.item_fence != admitted.item_fence
        {
            return None;
        }
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(id).ok()?);
        preflight::read_retry(self.root, async || {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| ResultCode::Rejected)?;
            if record.binding != runtime.binding()
                || record.digest != runtime.content_pin().server_artifact_digest()
            {
                return Err(ResultCode::Stale.into());
            }
            self.trade_pair(permit, &runtime, &lives, command).await?;
            drop(runtime);
            self.trade_unchanged(&record, self.trade_fences(&lives).await?)
                .await
        })
        .await
        .ok()?;
        let selected = if counter { 1 - side } else { side };
        // A partner offer is disclosed only after this side also offered an item.
        if counter && record.projections[side].is_none() {
            return None;
        }
        record.offers[selected].as_ref()?.indexed_item(index).ok()?
    }
}
impl ComposedFreshAdmission<'_, '_, '_> {
    /// Local reservation observation only; the eventual writer still checks its own fences.
    /// Even an empty book answer follows the current carrier check.
    pub(in crate::gameplay_transport) async fn trade_item_available(
        &self,
        actor: ExactActorRef,
        command: super::super::connection::UseCommand,
        item: Option<ItemKey>,
    ) -> Option<bool> {
        let runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        let facts = if let Some(fence) = command.item_fence
            && let Ok(state) = runtime.house_actor_state(actor, command.game_session_id)
        {
            // E12: this common reservation reader also precedes native House
            // USE. Read the actual House carrier; a transferred actor has no
            // Channel control facts. This does not admit a House player trade.
            if fence.game_session_id != command.game_session_id
                || state.scope != fence.runtime_scope
                || state.generation != fence.scope_ownership_generation
                || state.lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || state.lease.generation() != fence.character_lease_generation
                || runtime
                    .house_player_writes_fenced(actor, command.game_session_id)
                    .ok()?
            {
                return Some(false);
            }
            runtime
                .house_player_control_facts(actor, command.game_session_id)
                .ok()?
        } else {
            runtime
                .player_control_facts(actor, command.game_session_id)
                .ok()?
        };
        if facts.control_loss.is_some() {
            return Some(false);
        }
        let mut book = self.states.player_trades.0.lock().ok()?;
        if book
            .live
            .get(&command.game_session_id)
            .is_some_and(|live| live.admitted.item_fence != command.item_fence)
        {
            return Some(false);
        }
        let Some(record) = book.record_ref(command.game_session_id) else {
            return Some(true);
        };
        let reserved = match item {
            Some(ItemKey::Instance(item)) => record.reserves(item),
            None => true,
            _ => false,
        };
        if reserved {
            if record.request.is_none() {
                let record = record.clone();
                book.close(&record, ResultCode::Stale)?;
            }
            return Some(false);
        }
        Some(true)
    }
    pub(in crate::gameplay_transport) async fn trade_inventory_deltas(
        &self,
        admitted: AdmittedSession,
        view: &mut super::super::item_view::SessionItemView,
        containers: Option<&mut super::super::container_view::ContainerViewState>,
    ) -> Option<Vec<super::super::item_view::ItemViewDelta>> {
        let _permit = self.spell_lane_permit().await?;
        let actor = admitted.runtime_actor?;
        let inventory =
            super::super::item_move::observe_inventory(self, actor, admitted.game_session_id, view)
                .await?;
        let mut deltas: Vec<_> = view
            .inventory_committed(inventory)
            .ok()?
            .into_iter()
            .collect();
        if let Some(containers) = containers {
            deltas.extend(
                super::super::container_view::refresh::refresh(
                    self,
                    actor,
                    admitted.item_fence,
                    containers,
                    view,
                )
                .await
                .ok()?,
            );
        }
        Some(deltas)
    }
    pub(in crate::gameplay_transport) async fn trade_observation(
        &self,
        session: GameSessionId,
    ) -> Option<(u64, State, bool)> {
        let permit = self.spell_lane_permit().await?;
        let record = self.states.player_trades.0.lock().ok()?.record(session);
        if let Some(mut record) = record {
            let now = self.owner_now().get() / 1000;
            record.lifecycle.observe(now).ok()?;
            let reason = if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
                Some(ResultCode::Cancelled)
            } else if record.request.is_some() {
                None
            } else {
                let check = self.check_trade_observation(&permit, session, &record).await;
                match check {
                    // No new authority is granted by retaining an observation. In particular,
                    // a logout can be using the root before it reaches its runtime fence;
                    // let that fence cancel the trade with the contracted logout reason.
                    Ok(()) | Err(CheckError::Unavailable) => None,
                    Err(CheckError::Refused(reason)) => Some(reason),
                    Err(CheckError::Caused(outcome)) => Some(outcome.code),
                }
            };
            if let Some(reason) = reason {
                self.states
                    .player_trades
                    .0
                    .lock()
                    .ok()?
                    .close(&record, reason)?;
            }
        }
        let book = self.states.player_trades.0.lock().ok()?;
        let live = book.live.get(&session)?;
        Some((live.revision, live.state.clone(), live.inventory_changed))
    }

    async fn check_trade_observation(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        session: GameSessionId,
        record: &Record,
    ) -> Result<(), CheckError> {
        let lives = self.trade_lives(record).ok_or(ResultCode::Stale)?;
        let room = self
            .rooms()
            .gate_attack_target()
            .ok_or(ResultCode::Rejected)?;
        let (positions, tiles) = {
            let runtime = self.runtime.lock().await;
            if record.binding != runtime.binding()
                || record.digest != runtime.content_pin().server_artifact_digest()
            {
                return Err(ResultCode::Stale.into());
            }
            let positions = self.trade_pair_local(&runtime, &lives).await?;
            let objects = self.door.lock().await;
            let tiles = self.prepare_trade_sight(room, &runtime, &objects, positions)?;
            (positions, tiles)
        };
        let check: Result<(), CheckError> = async {
            let fences = self.trade_fences(&lives).await?;
            self.check_trade_scope(record.binding, fences)?;
            let side = usize::from(session == record.sessions[1]);
            self.read_trade_sight(
                permit,
                room,
                &tiles,
                fences,
                record.commands[side],
                record.digest,
            )
            .await?;
            self.trade_unchanged(record, fences).await?;
            for (side, item) in record.items.iter().enumerate() {
                if let Some(item) = item {
                    let leaf = self
                        .root
                        .observe_player_trade_offer(
                            self.character,
                            self.holder,
                            fences[side],
                            record.commands[side],
                            *item,
                            record.digest,
                        )
                        .await
                        .map_err(CheckError::from)?
                        .map_err(CheckError::from)?;
                    if record.offers[side].as_ref() != Some(&leaf) {
                        return Err(ResultCode::Stale.into());
                    }
                }
            }
            Ok(())
        }
        .await;

        // A busy runtime leaves the last projection in place until the next poll.
        let runtime = self.runtime.try_lock().map_err(|_| CheckError::Unavailable)?;
        if record.binding != runtime.binding()
            || record.digest != runtime.content_pin().server_artifact_digest()
        {
            return Err(ResultCode::Stale.into());
        }
        let current = self.trade_pair_local(&runtime, &lives).await?;
        let objects = self.door.lock().await;
        if current != positions
            || self.prepare_trade_sight(room, &runtime, &objects, current)? != tiles
        {
            // A nearby move or local object change invalidated the detached read.
            // The next observation qualifies the new geometry.
            return Err(CheckError::Unavailable);
        }
        check?;
        for leaf in record.offers.iter().flatten() {
            self.trade_projection(&runtime, leaf)?;
        }
        Ok(())
    }
}
macro_rules! authority_methods {
    () => {
        fn player_trade_open(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession) -> impl std::future::Future<Output=Option<()>> { async { None } }
        fn player_trade_command(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _id: u64, _intent: oteryn_protocol_oteryn::player_trade::Intent, _item: Option<$crate::gameplay_transport::item_view::ItemKey>) -> impl std::future::Future<Output=Option<oteryn_protocol_oteryn::player_trade::ResultCode>> { async { Some(oteryn_protocol_oteryn::player_trade::ResultCode::Rejected) } }
        fn player_trade_observation(&self, _session: $crate::foundation::GameSessionId) -> impl std::future::Future<Output=Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)>> { async { None } }
        fn player_trade_inventory(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _view: &mut $crate::gameplay_transport::item_view::SessionItemView, _containers: Option<&mut $crate::gameplay_transport::container_view::ContainerViewState>) -> impl std::future::Future<Output=Option<Vec<$crate::gameplay_transport::item_view::ItemViewDelta>>> { async { None } }
        fn player_trade_item_available(&self, _actor: $crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _item: Option<$crate::gameplay_transport::item_view::ItemKey>) -> impl std::future::Future<Output=Option<bool>> { async { Some(true) } }
        fn player_trade_source_closed(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _source: $crate::gameplay_transport::item_view::ItemKey) -> Option<()> { Some(()) }
        fn player_trade_terminalized(&self, _session: $crate::foundation::GameSessionId, _command: u64) {}
        fn player_trade_delivered(&self, _session: $crate::foundation::GameSessionId, _revision: u64) {}
        fn player_trade_disconnected(&self, _session: $crate::foundation::GameSessionId) {}
    };
}
pub(in crate::gameplay_transport) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn player_trade_open(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> Option<()> {
            self.trade_open(admitted).await
        }
        async fn player_trade_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            id: u64,
            intent: oteryn_protocol_oteryn::player_trade::Intent,
            item: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Option<oteryn_protocol_oteryn::player_trade::ResultCode> {
            self.trade_command(admitted, id, intent, item).await
        }
        async fn player_trade_observation(
            &self,
            session: $crate::foundation::GameSessionId,
        ) -> Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)> {
            self.trade_observation(session).await
        }
        async fn player_trade_inventory(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            view: &mut $crate::gameplay_transport::item_view::SessionItemView,
            containers: Option<&mut $crate::gameplay_transport::container_view::ContainerViewState>,
        ) -> Option<Vec<$crate::gameplay_transport::item_view::ItemViewDelta>> {
            self.trade_inventory_deltas(admitted, view, containers)
                .await
        }
        async fn player_trade_item_available(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            item: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Option<bool> {
            self.trade_item_available(actor, command, item).await
        }
        fn player_trade_source_closed(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            source: $crate::gameplay_transport::item_view::ItemKey,
        ) -> Option<()> {
            self.trade_source_closed(admitted, source)
        }
        fn player_trade_terminalized(
            &self,
            session: $crate::foundation::GameSessionId,
            command: u64,
        ) {
            self.states.player_trades.terminalized(session, command);
        }
        fn player_trade_delivered(
            &self,
            session: $crate::foundation::GameSessionId,
            revision: u64,
        ) {
            self.trade_delivered(session, revision);
        }
        fn player_trade_disconnected(&self, session: $crate::foundation::GameSessionId) {
            self.states.player_trades.cancel(session);
        }
    };
}
pub(in crate::gameplay_transport) use composed_methods;
