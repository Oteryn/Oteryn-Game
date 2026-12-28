use super::*;
type InspectionTradeItem = (
    [u8; 16],
    crate::durability::item_mint::TypedDefinitionRef,
    u32,
);
impl<H: TradeHost> TradeOwner<'_, '_, '_, '_, H> {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn inspection_trade_item(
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

    pub async fn inspection_trade_item_once(
        &self,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
    ) -> Result<InspectionTradeItem, CheckError> {
        let record = self
            .host
            .trades()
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
            .rooms
            .gate_attack_target()
            .ok_or(ResultCode::Rejected)?;
        let (positions, object_revision, sight) = self
            .root
            .without_holder_reservation(async {
                let runtime = self.runtime.lock().await;
                let states = self.host.lock_spell_states().await;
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
        self.read_trade_sight(&sight, &fences, command).await?;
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
                    .host
                    .try_spell_states()
                    .ok_or(CheckError::Unavailable)?;
                let objects = self.door.try_lock().map_err(|_| CheckError::Unavailable)?;
                if objects.revision() != object_revision
                    || record.binding != runtime.binding()
                    || record.digest != runtime.content_pin().server_artifact_digest()
                    || self.capture_trade_pair(&runtime, &states, &lives)? != positions
                {
                    return Err(ResultCode::Stale.into());
                }
                let book = self
                    .host
                    .trades()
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
                lifecycle.observe(self.host.owner_now().get() / 1000)?;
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
            .without_holder_reservation(tokio::time::sleep(super::host::HOLDER_RETRY_FLOOR))
            .await;
        CheckError::Unavailable
    }
}
impl<H: TradeHost> TradeOwner<'_, '_, '_, '_, H> {
    /// Local reservation observation only; the eventual writer still checks its own fences.
    /// Even an empty book answer follows the current carrier check.
    pub async fn trade_item_available(
        &self,
        actor: ExactActorRef,
        command: super::host::UseCommand,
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
        let mut book = self.host.trades().0.lock().ok()?;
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
    pub async fn trade_observation(&self, session: GameSessionId) -> Option<(u64, State, bool)> {
        let record = self.host.trades().0.lock().ok()?.record(session);
        if let Some(mut record) = record
            && record.request.is_none()
        {
            record
                .lifecycle
                .observe(self.host.owner_now().get() / 1000)
                .ok()?;
            let Some(lives) = self.trade_lives(&record) else {
                // A vanished partner closes the trade, as an expired one does.
                let reason = if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
                    ResultCode::Cancelled
                } else {
                    ResultCode::Stale
                };
                let _runtime = self.runtime.lock().await;
                self.host.trades().0.lock().ok()?.close(&record, reason)?;
                let book = self.host.trades().0.lock().ok()?;
                let live = book.live.get(&session)?;
                return Some((live.revision, live.state.clone(), live.inventory_changed));
            };
            if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
                let _runtime = self.runtime.lock().await;
                let mut book = self.host.trades().0.lock().ok()?;
                if book.matches_accept_snapshot(&record, &lives) {
                    book.close(&record, ResultCode::Cancelled)?;
                }
            } else {
                self.refresh_trade_observation(session, &record, &lives)
                    .await?;
            }
        }
        let book = self.host.trades().0.lock().ok()?;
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
                let check = self
                    .read_trade_observation(session, record, lives, &captured)
                    .await;
                let Ok(runtime) = self.runtime.try_lock() else {
                    return Some(());
                };
                if self
                    .validate_trade_read(&runtime, lives, &captured)
                    .await
                    .is_err()
                {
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
            let mut book = self.host.trades().0.lock().ok()?;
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
        self.read_trade_sight(&captured.sight, &fences, record.commands[side])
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
                    .await??;
                if record.offers[side].as_ref() != Some(&leaf) {
                    return Err(ResultCode::Stale.into());
                }
            }
        }
        Ok(())
    }
}
