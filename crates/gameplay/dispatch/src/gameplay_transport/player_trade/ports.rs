use super::*;
type InspectionTradeItem = (
    [u8; 16],
    crate::durability::item_mint::TypedDefinitionRef,
    u32,
);
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn inspection_trade_item(
        &self,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
    ) -> Option<InspectionTradeItem> {
        preflight::read_retry(self.root, async || {
            self.inspection_trade_item_once(admitted, id, counter, index)
                .await
        })
        .await
        .ok()
    }

    pub(in crate::gameplay_transport) async fn inspection_trade_item_once(
        &self,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
    ) -> Result<InspectionTradeItem, CheckError> {
        let record = self
            .states
            .player_trades
            .0
            .lock()
            .map_err(|_| ResultCode::Rejected)?
            .record(admitted.game_session_id)
            .ok_or(ResultCode::Stale)?;
        if record.request.is_some() {
            return Err(ResultCode::Stale.into());
        }
        let lives = self.trade_lives(&record).ok_or(ResultCode::Stale)?;
        let side = usize::from(record.sessions[1] == admitted.game_session_id);
        if lives[side].admitted.continuity.connection_generation
            != admitted.continuity.connection_generation
            || lives[side].admitted.item_fence != admitted.item_fence
        {
            return Err(ResultCode::Stale.into());
        }
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(id).map_err(|_| ResultCode::Rejected)?,
        );
        let Some(lane) = self.spell_lane.try_observe_read_fence() else {
            return Err(self.trade_inspection_busy().await);
        };
        let room = self
            .rooms()
            .gate_attack_target()
            .ok_or(ResultCode::Rejected)?;
        let (positions, object_revision, sight) = self
            .root
            .without_holder_reservation(async {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                let objects = self.door.lock().await;
                if record.binding != runtime.binding()
                    || record.digest != runtime.content_pin().server_artifact_digest()
                {
                    return Err(ResultCode::Stale.into());
                }
                let positions = self.capture_trade_pair(&runtime, &states, &lives)?;
                let sight = crate::durability::native_world_read::TradeSightRead::prepare(
                    room,
                    &runtime,
                    &*objects,
                    positions[0].position(),
                    positions[1].position(),
                )
                .map_err(|_| ResultCode::TooFar)?;
                Ok::<_, CheckError>((positions, objects.revision(), sight))
            })
            .await?;
        let fences = self.trade_fences(&lives).await?;
        if !sight
            .read(
                self.root,
                self.character,
                self.holder,
                room,
                &fences[side],
                command,
            )
            .await
            .map_err(CheckError::from)?
        {
            return Err(ResultCode::TooFar.into());
        }
        self.trade_unchanged(&record, fences).await?;
        self.trade_fences(&lives).await?;

        let result = self
            .root
            .without_holder_reservation(async {
                let _observation = self
                    .spell_lane
                    .try_observe_unchanged(&lane)
                    .ok_or(CheckError::Unavailable)?;
                let runtime = self
                    .runtime
                    .try_lock()
                    .map_err(|_| CheckError::Unavailable)?;
                let states = self
                    .states
                    .spell_states
                    .try_lock()
                    .map_err(|_| CheckError::Unavailable)?;
                let objects = self.door.try_lock().map_err(|_| CheckError::Unavailable)?;
                if objects.revision() != object_revision
                    || record.binding != runtime.binding()
                    || record.digest != runtime.content_pin().server_artifact_digest()
                    || self.capture_trade_pair(&runtime, &states, &lives)? != positions
                {
                    return Err(ResultCode::Stale.into());
                }
                let book = self
                    .states
                    .player_trades
                    .0
                    .lock()
                    .map_err(|_| ResultCode::Rejected)?;
                let current = book
                    .record(admitted.game_session_id)
                    .ok_or(ResultCode::Stale)?;
                if current.sessions != record.sessions
                    || current.id != record.id
                    || current.commands != record.commands
                    || current.offers != record.offers
                    || current.request.is_some()
                    || !lives.iter().all(|live| {
                        book.live
                            .get(&live.admitted.game_session_id)
                            .is_some_and(|held| {
                                held.actor == live.actor
                                    && held.admitted.item_fence == live.admitted.item_fence
                                    && held.admitted.continuity.connection_generation
                                        == live.admitted.continuity.connection_generation
                            })
                    })
                {
                    return Err(ResultCode::Stale.into());
                }
                let mut lifecycle = current.lifecycle.clone();
                lifecycle.observe(self.owner_now().get() / 1000)?;
                if !matches!(lifecycle.phase(), Phase::Offered | Phase::Ready) {
                    return Err(ResultCode::Stale.into());
                }
                let selected = if counter { 1 - side } else { side };
                if counter && current.projections[side].is_none() {
                    return Err(ResultCode::Rejected.into());
                }
                current.offers[selected]
                    .as_ref()
                    .and_then(|offer| offer.indexed_item(index).ok().flatten())
                    .ok_or_else(|| ResultCode::Rejected.into())
            })
            .await;
        if matches!(result, Err(CheckError::Unavailable)) {
            return Err(self.trade_inspection_busy().await);
        }
        result
    }

    async fn trade_inspection_busy(&self) -> CheckError {
        // An idle holder can return the FIFO turn immediately. Back off with the
        // reservation suspended so the current lane owner can use the holder.
        self.root
            .without_holder_reservation(tokio::time::sleep(super::super::HOLDER_RETRY_FLOOR))
            .await;
        CheckError::Unavailable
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
        let _permit = self.optional_spell_lane_permit().await?;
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
                    Some(admitted),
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
        let record = self.states.player_trades.0.lock().ok()?.record(session);
        if let Some(mut record) = record
            && record.request.is_none()
        {
            record.lifecycle.observe(self.owner_now().get() / 1000).ok()?;
            let Some(lives) = self.trade_lives(&record) else {
                // A vanished partner closes the trade, as an expired one does.
                let reason = if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
                    ResultCode::Cancelled
                } else {
                    ResultCode::Stale
                };
                let _runtime = self.runtime.lock().await;
                self.states.player_trades.0.lock().ok()?.close(&record, reason)?;
                let book = self.states.player_trades.0.lock().ok()?;
                let live = book.live.get(&session)?;
                return Some((live.revision, live.state.clone(), live.inventory_changed));
            };
            if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
                let _runtime = self.runtime.lock().await;
                let mut book = self.states.player_trades.0.lock().ok()?;
                if book.matches_accept_snapshot(&record, &lives) {
                    book.close(&record, ResultCode::Cancelled)?;
                }
            } else {
                self.refresh_trade_observation(session, &record, &lives).await?;
            }
        }
        let book = self.states.player_trades.0.lock().ok()?;
        let live = book.live.get(&session)?;
        Some((live.revision, live.state.clone(), live.inventory_changed))
    }

    async fn refresh_trade_observation(
        &self,
        session: GameSessionId,
        record: &Record,
        lives: &[Live; 2],
    ) -> Option<()> {
        let Ok(runtime) = self.runtime.try_lock() else {
            return Some(());
        };
        let captured = if record.binding != runtime.binding()
            || record.digest != runtime.content_pin().server_artifact_digest()
        {
            Err(ResultCode::Stale.into())
        } else {
            self.capture_trade_read(&runtime, lives).await
        };
        let (runtime, check) = match captured {
            Ok(captured) => {
                drop(runtime);
                let check = self.read_trade_observation(session, record, lives, &captured).await;
                let Ok(runtime) = self.runtime.try_lock() else {
                    return Some(());
                };
                if self.validate_trade_read(&runtime, lives, &captured).await.is_err() {
                    return Some(());
                }
                let check = check.and_then(|()| {
                    for leaf in record.offers.iter().flatten() {
                        self.trade_projection(&runtime, leaf)?;
                    }
                    Ok(())
                });
                (runtime, check)
            }
            Err(error) => (runtime, Err(error)),
        };
        let reason = match check {
            // A root user such as logout may still be on its way to the runtime fence.
            Ok(()) | Err(CheckError::Unavailable) => None,
            Err(CheckError::Refused(reason)) => Some(reason),
            Err(CheckError::Caused(outcome)) => Some(outcome.code),
        };
        if let Some(reason) = reason {
            let mut book = self.states.player_trades.0.lock().ok()?;
            if book.matches_accept_snapshot(record, lives) {
                book.close(record, reason)?;
            }
        }
        drop(runtime);
        Some(())
    }

    async fn read_trade_observation(
        &self,
        session: GameSessionId,
        record: &Record,
        lives: &[Live; 2],
        captured: &super::observation::TradeRead,
    ) -> Result<(), CheckError> {
        let side = usize::from(session == record.sessions[1]);
        let fences = self.trade_fences(lives).await?;
        self.read_trade_sight(captured, &fences[side], record.commands[side]).await?;
        self.trade_unchanged(record, fences).await?;
        for (side, item) in record.items.iter().enumerate() {
            if let Some(item) = item {
                let leaf = self.root.observe_player_trade_offer(
                    self.character, self.holder, fences[side], record.commands[side],
                    *item, record.digest,
                ).await??;
                if record.offers[side].as_ref() != Some(&leaf) {
                    return Err(ResultCode::Stale.into());
                }
            }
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
