use super::*;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn inspection_trade_item(
        &self,
        admitted: AdmittedSession,
        counter: bool,
        index: u8,
    ) -> Option<(
        [u8; 16],
        crate::durability::item_mint::TypedDefinitionRef,
        u32,
    )> {
        let mut record = self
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
        let (_permit, _runtime) = preflight::read_retry(self.root, async || {
            let read = self.trade_read(&lives, Some(&record)).await?;
            let checked = async {
                let fences = self.read_trade_sight(&read, &lives).await?;
                self.trade_unchanged(&record, fences).await
            }.await;
            let guards = self.finish_trade_read(&read, &lives).await?;
            checked?;
            Ok(guards)
        })
        .await
        .ok()?;
        let book = self.states.player_trades.0.lock().ok()?;
        if !book.matches_record(&record) || !book.matches_lives(&lives) {
            return None;
        }
        record.lifecycle.observe(self.owner_now().get() / 1000).ok()?;
        if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
            return None;
        }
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
        use super::super::container_view::refresh;
        let actor = admitted.runtime_actor?;
        let revision = {
            let book = self.states.player_trades.0.lock().ok()?;
            let live = book.live.get(&admitted.game_session_id)?;
            if !live.inventory_changed || !live.matches_admission(admitted) || live.actor != actor {
                return None;
            }
            live.revision
        };
        let fence = admitted.item_fence?;
        let position = {
            let runtime = self.runtime.lock().await;
            runtime.read_actor_position(actor).ok()?.position()
        };
        let sequence = self.spell_lane.idle_sequence()?;
        let inventory =
            super::super::item_move::observe_inventory(self, actor, admitted.game_session_id, view)
                .await?;
        let observed = if let Some(views) = containers.as_deref() {
            let before = views.containers();
            let observed = refresh::observe(self, actor, admitted, views, &before).await?;
            Some((before, observed))
        } else {
            None
        };

        let current = super::super::FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(admitted.game_session_id).await.ok()?.0;
        if current.session_state() != super::super::GameSessionState::Active
            || super::super::item_fence_of(current) != Some(fence)
        {
            return None;
        }
        let runtime = self.runtime.lock().await;
        let _snapshot = self.spell_lane.try_observe(sequence)?;
        if !super::super::loop_move::container_actor_current(self, &runtime, actor, fence)?
            || runtime.read_actor_position(actor).ok()?.position() != position
        {
            return None;
        }
        {
            let book = self.states.player_trades.0.lock().ok()?;
            let live = book.live.get(&admitted.game_session_id)?;
            if live.actor != actor || !live.matches_admission(admitted)
                || live.revision != revision || !live.inventory_changed
            {
                return None;
            }
        }
        let mut next_view = view.clone();
        let mut deltas: Vec<_> = next_view.inventory_committed(inventory).ok()?.into_iter().collect();
        if let (Some(views), Some((before, observed))) = (containers, observed) {
            let mut next_views = views.clone();
            if let Some(delta) = next_views.refresh(&mut next_view, &observed).ok()? {
                refresh::notify_removed_sources(self, admitted, before, &next_views)?;
                deltas.push(delta);
            }
            *views = next_views;
        }
        *view = next_view;
        Some(deltas)
    }
    pub(in crate::gameplay_transport) async fn trade_observation(
        &self,
        session: GameSessionId,
    ) -> Option<(u64, State, bool)> {
        let record = self.states.player_trades.0.lock().ok()?.record(session);
        if let Some(mut record) = record {
            if record.request.is_some() {
                // Recovery can yield to the holder or another participant's poll.
                // Serve the retained projection until a verdict can be installed.
                let _ = self.resolve_player_trade(session).await;
            } else {
                let now = self.owner_now().get() / 1000;
                record.lifecycle.observe(now).ok()?;
                if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
                    let _runtime = self.runtime.lock().await;
                    let mut book = self.states.player_trades.0.lock().ok()?;
                    if book.matches_record(&record) {
                        book.close(&record, ResultCode::Cancelled)?;
                    }
                } else {
                    self.check_trade_observation(&record).await?;
                }
            }
        }
        let book = self.states.player_trades.0.lock().ok()?;
        let live = book.live.get(&session)?;
        Some((live.revision, live.state.clone(), live.inventory_changed))
    }

    async fn check_trade_observation(&self, record: &Record) -> Option<()> {
        let lives = self.trade_lives(record)?;
        let (check, runtime, _permit) = {
            let Ok(runtime) = self.runtime.try_lock() else {
                return Some(());
            };
            match self.prepare_trade_read(&runtime, &lives, Some(record)) {
                Ok(read) => {
                    drop(runtime);
                    let check = self.read_trade_observation(record, &read, &lives).await;
                    let Ok(runtime) = self.runtime.try_lock() else {
                        return Some(());
                    };
                    let Ok(permit) = self.prove_trade_read(&runtime, &read, &lives) else {
                        return Some(());
                    };
                    let check = check.and_then(|()| {
                        for leaf in record.offers.iter().flatten() {
                            self.trade_projection(&runtime, leaf)?;
                        }
                        Ok(())
                    });
                    (check, runtime, Some(permit))
                }
                Err(reason) => (Err(reason), runtime, None),
            }
        };
        let mut book = self.states.player_trades.0.lock().ok()?;
        if book.matches_record(record) && book.matches_lives(&lives) {
            let reason = match check {
                Ok(()) | Err(CheckError::Unavailable | CheckError::Changed) => None,
                Err(CheckError::Refused(reason)) => Some(reason),
                Err(CheckError::Caused(outcome)) => Some(outcome.code),
            };
            if let Some(reason) = reason {
                book.close(record, reason)?;
            }
        }
        drop(runtime);
        Some(())
    }

    async fn read_trade_observation(
        &self,
        record: &Record,
        read: &super::observation::TradeRead,
        lives: &[Live; 2],
    ) -> Result<(), CheckError> {
        let fences = self.read_trade_sight(read, lives).await?;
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
                    .await??;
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
