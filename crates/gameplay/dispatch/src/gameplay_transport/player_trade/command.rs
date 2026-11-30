use super::super::item_ref_admission::NativeItemWeights;
use super::{preflight::TradeStorageRetry, *};
use crate::durability::spell_owner_commit::SpellLanePermit;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn trade_command(
        &self,
        admitted: AdmittedSession,
        id: u64,
        intent: Intent,
        item: Option<ItemKey>,
    ) -> Option<ResultCode> {
        let label = match intent {
            Intent::Offer { .. } => Some("offer"),
            Intent::Accept { .. } => Some("accept"),
            Intent::Look { .. } => Some("look"),
            Intent::Cancel => None,
        };
        let outcome = self
            .trade_command_outcome(admitted, id, intent, item)
            .await?;
        if outcome.code == ResultCode::Rejected
            && let Some(intent) = label
        {
            super::super::operator_event(&format!(
                "event=player_trade_refused intent={intent} code=rejected cause={}",
                outcome.cause
            ));
        }
        Some(outcome.code)
    }

    async fn trade_command_outcome(
        &self,
        admitted: AdmittedSession,
        id: u64,
        intent: Intent,
        item: Option<ItemKey>,
    ) -> Option<CommandOutcome> {
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(id).ok()?);
        if !self.states.command_ingress.pending(command) {
            return Some(ResultCode::Rejected.into());
        }
        let arrival_ms = self.owner_now().get() / 1000;
        {
            let mut book = self.states.player_trades.0.lock().ok()?;
            let live = book.live.get_mut(&admitted.game_session_id)?;
            if live.admitted.item_fence != admitted.item_fence
                || live.admitted.continuity.connection_generation
                    != admitted.continuity.connection_generation
            {
                return Some(ResultCode::Stale.into());
            }
            if !live.rate.admit(arrival_ms) {
                return Some(ResultCode::Rejected.into());
            }
            // Refuse conflicts against the retained frozen request before waiting for its
            // lane. In particular a cancel never reconciles and then claims cancellation.
            if book
                .record(admitted.game_session_id)
                .is_some_and(|record| record.request.is_some())
            {
                return Some(ResultCode::PartnerBusy.into());
            }
        }
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        let (permit, runtime) = loop {
            let Some(permit) = self.spell_lane_permit().await else {
                return Some(ResultCode::PartnerBusy.into());
            };
            let runtime = self.runtime.lock().await;
            let staged = self
                .states
                .player_trades
                .0
                .lock()
                .ok()?
                .record(admitted.game_session_id)
                .is_some_and(|record| record.staged.is_some());
            if !staged {
                break (permit, runtime);
            }
            drop(runtime);
            drop(permit);
            // Simultaneous accepts wait for the first Foundation terminalization;
            // they never replace its immutable accept or spuriously return BUSY.
            self.states
                .player_trades
                .wait_staged(admitted.game_session_id, deadline)
                .await?;
        };
        let now = self.owner_now().get() / 1000;
        let record = self
            .states
            .player_trades
            .0
            .lock()
            .ok()?
            .record(admitted.game_session_id);
        if let Some(mut current) = record.clone() {
            current.lifecycle.observe(now).ok()?;
            if matches!(current.lifecycle.phase(), Phase::Closed(_)) {
                self.states
                    .player_trades
                    .0
                    .lock()
                    .ok()?
                    .close(&current, ResultCode::Cancelled)?;
                return Some(ResultCode::Stale.into());
            }
        }
        match intent {
            Intent::Cancel => {
                if let Some(record) = record {
                    if record.request.is_some() {
                        return Some(ResultCode::PartnerBusy.into());
                    }
                    self.states
                        .player_trades
                        .0
                        .lock()
                        .ok()?
                        .close(&record, ResultCode::Cancelled)?;
                }
                Some(ResultCode::Cancelled.into())
            }
            Intent::Offer { partner, .. } => {
                let Some(ItemKey::Instance(item)) = item else {
                    return Some(ResultCode::NotTradeable.into());
                };
                let code = super::preflight::read_retry_detailed(self.root, async || {
                    self.trade_offer(
                        &permit,
                        &runtime,
                        admitted,
                        command,
                        partner,
                        item,
                        record.clone(),
                        now,
                    )
                    .await
                })
                .await
                .map(CommandOutcome::from)
                .unwrap_or_else(|r| r);
                if code.code == ResultCode::TooFar {
                    let mut book = self.states.player_trades.0.lock().ok()?;
                    let name = book
                        .live
                        .values()
                        .find(|live| entity(live.actor) == partner)?
                        .name
                        .clone();
                    let live = book.live.get_mut(&admitted.game_session_id)?;
                    live.revision = live.revision.checked_add(1)?;
                    live.state.message = format!("{name} tells you to move closer.");
                }
                Some(code)
            }
            Intent::Accept { trade_id } => {
                let Some(record) = record else {
                    return Some(ResultCode::Stale.into());
                };
                if record.id != Some(trade_id) {
                    return Some(ResultCode::Stale.into());
                }
                self.trade_accept(&permit, runtime, admitted, command, record)
                    .await
            }
            Intent::Look {
                trade_id,
                counter_offer,
            } => {
                let Some(record) = record else {
                    return Some(ResultCode::Stale.into());
                };
                if record.id != Some(trade_id) || record.request.is_some() {
                    return Some(ResultCode::Stale.into());
                }
                let lives = self.trade_lives(&record)?;
                let check = super::preflight::read_retry_detailed(self.root, async || {
                    match self.trade_pair(&permit, &runtime, &lives, command).await {
                        Ok(()) => {}
                        Err(CheckError::Unavailable) => return Err(CheckError::Unavailable),
                        Err(CheckError::Refused(reason)) => {
                            return Ok(Some(Err(CommandOutcome::from(reason))));
                        }
                        Err(CheckError::Caused(outcome)) => return Ok(Some(Err(outcome))),
                    }
                    let fences = match self.trade_fences(&lives).await {
                        Ok(fences) => fences,
                        Err(CheckError::Unavailable) => return Err(CheckError::Unavailable),
                        // Preserve the existing terminal failure of an unreadable fence.
                        Err(CheckError::Refused(_) | CheckError::Caused(_)) => return Ok(None),
                    };
                    match self.trade_unchanged(&record, fences).await {
                        Ok(()) => Ok(Some(Ok(()))),
                        Err(CheckError::Unavailable) => Err(CheckError::Unavailable),
                        Err(CheckError::Refused(_) | CheckError::Caused(_)) => {
                            Ok(Some(Err(ResultCode::Stale.into())))
                        }
                    }
                })
                .await;
                let refusal = match check {
                    Ok(Some(Ok(()))) => None,
                    Ok(Some(Err(reason))) | Err(reason) => Some(reason),
                    Ok(None) => return None,
                };
                if let Some(reason) = refusal {
                    self.states
                        .player_trades
                        .0
                        .lock()
                        .ok()?
                        .close(&record, reason.code)?;
                    return Some(reason);
                }
                let side = usize::from(record.sessions[1] == admitted.game_session_id);
                // A held trade item is at its owner's authoritative runtime position.
                let look_distance = if counter_offer {
                    let positions = lives.each_ref().map(|live| {
                        runtime
                            .read_actor_position(live.actor)
                            .map(|p| p.position())
                    });
                    let [Ok(a), Ok(b)] = positions else {
                        return Some(ResultCode::Stale.into());
                    };
                    i32::try_from(a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))).unwrap_or(i32::MAX)
                } else {
                    0
                };
                let leaf = record.offers[if counter_offer { 1 - side } else { side }].as_ref()?;
                let (definition, count) = leaf.definition_and_quantity().ok()?;
                let native = self.active_generation?.native_gameplay()?;
                let policy =
                    native.item_policy(&definition.production_key, &definition.revision_ref)?;
                let Some(text) = std::num::NonZeroU32::new(count).and_then(|count| {
                    oteryn_gameplay_items::look::item_text(
                        &policy.record().semantics,
                        count,
                        look_distance,
                    )
                }) else {
                    return Some(ResultCode::Rejected.into());
                };
                let mut book = self.states.player_trades.0.lock().ok()?;
                let live = book.live.get_mut(&admitted.game_session_id)?;
                live.revision = live.revision.checked_add(1)?;
                live.state.look = text;
                Some(ResultCode::Offered.into())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn trade_offer(
        &self,
        permit: &SpellLanePermit,
        runtime: &ChannelRuntimeV1,
        admitted: AdmittedSession,
        command: CommandRef,
        partner: EntityRef,
        item: [u8; 16],
        prior: Option<Record>,
        now: u64,
    ) -> Result<ResultCode, CheckError> {
        let lives =
            {
                let book =
                    self.states.player_trades.0.lock().map_err(|_| {
                        CheckError::Caused(CommandOutcome::rejected("book_poisoned"))
                    })?;
                let own = book
                    .live
                    .get(&admitted.game_session_id)
                    .ok_or(ResultCode::Rejected)?
                    .clone();
                let other = book
                    .live
                    .values()
                    .find(|l| entity(l.actor) == partner)
                    .ok_or_else(|| {
                        if runtime
                            .visible_entities()
                            .players
                            .iter()
                            .any(|p| entity(p.actor) == partner)
                        {
                            ResultCode::NotSupported
                        } else {
                            ResultCode::Rejected
                        }
                    })?
                    .clone();
                if own.actor == other.actor {
                    return Err(ResultCode::Rejected.into());
                }
                if book.index.contains_key(&other.admitted.game_session_id)
                    && prior
                        .as_ref()
                        .is_none_or(|r| !r.sessions.contains(&other.admitted.game_session_id))
                {
                    return Err(ResultCode::PartnerBusy.into());
                }
                if !has_capacity(book.records.len(), prior.is_some()) {
                    return Err(ResultCode::PartnerBusy.into());
                }
                [own, other]
            };
        self.trade_pair(permit, runtime, &lives, command).await?;
        let fences = self.trade_fences(&lives).await?;
        // A new offer after READY retires the old pair and both accepts. Its id can
        // never authorize a later exchange (PLAYER-TRADE0 changes-cancel rule).
        if let Some(old) = &prior {
            if old.request.is_some() {
                return Err(ResultCode::PartnerBusy.into());
            }
            if old.lifecycle.phase() != Phase::Offered
                || old.sessions[0] == admitted.game_session_id
            {
                self.states
                    .player_trades
                    .0
                    .lock()
                    .map_err(|_| CheckError::Caused(CommandOutcome::rejected("book_poisoned")))?
                    .close(old, ResultCode::Stale)
                    .ok_or(ResultCode::Rejected)?;
                return Err(ResultCode::Stale.into());
            }
            if old.sessions
                != [
                    lives[1].admitted.game_session_id,
                    lives[0].admitted.game_session_id,
                ]
            {
                return Err(ResultCode::PartnerBusy.into());
            }
        }
        let digest = runtime.content_pin().server_artifact_digest();
        let leaf = self
            .root
            .observe_player_trade_offer(
                self.character,
                self.holder,
                fences[0],
                command,
                item,
                digest,
            )
            .await
            .map_err(CheckError::from)?
            .map_err(CheckError::from)?;
        if !leaf.contents().is_empty()
            && lives.iter().any(|live| {
                !live
                    .admitted
                    .continuity
                    .selected_capabilities
                    .contains(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1)
            })
        {
            return Err(ResultCode::NotSupported.into());
        }
        let projection = self.trade_projection(runtime, &leaf)?;
        let contents = if lives
            .iter()
            .any(|live| live.admitted.continuity.selected_capabilities.contains(501))
        {
            self.trade_contents(runtime, &leaf)?
        } else {
            Vec::new()
        };
        let mut backpacks = Vec::new();
        for fence in fences {
            let backpack = self
                .root
                .read_character_backpack(self.character, fence.character_id)
                .await
                .map_err(|error| match error {
                    crate::durability::item_transfer::ItemTransferError::Unavailable(error) => {
                        CheckError::from(error)
                    }
                    _ => ResultCode::Rejected.into(),
                })?
                .ok_or(ResultCode::NoBackpack)?;
            backpacks.push(Some(backpack));
        }
        let record = if let Some(mut old) = prior {
            self.trade_unchanged(&old, [fences[1], fences[0]]).await?;
            old.lifecycle
                .counter_offer(command, command, now)
                .map_err(CheckError::from)?;
            old.offers[1] = Some(leaf);
            old.items[1] = Some(item);
            old.projections[1] = Some(projection);
            old.contents[1] = contents;
            old.commands[1] = command;
            old.pair = Some(command);
            old.id = Some(identity(command, b"pair"));
            old
        } else {
            Record {
                sessions: [
                    lives[0].admitted.game_session_id,
                    lives[1].admitted.game_session_id,
                ],
                binding: runtime.binding(),
                digest,
                lifecycle: Trade::offered(command, now),
                offers: [Some(leaf), None],
                items: [Some(item), None],
                backpacks: backpacks.try_into().map_err(|_| ResultCode::Rejected)?,
                projections: [Some(projection), None],
                contents: [contents, Vec::new()],
                commands: [
                    command,
                    CommandRef::new(
                        lives[1].admitted.game_session_id,
                        CommandId::new(1).map_err(|_| ResultCode::Rejected)?,
                    ),
                ],
                pair: None,
                id: None,
                accepts: [None, None],
                staged: None,
                request: None,
            }
        };
        let mut book = self
            .states
            .player_trades
            .0
            .lock()
            .map_err(|_| CheckError::Caused(CommandOutcome::rejected("book_poisoned")))?;
        book.publish(&record).ok_or(ResultCode::Rejected)?;
        Ok(ResultCode::Offered)
    }

    async fn trade_accept(
        &self,
        permit: &SpellLanePermit,
        runtime: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        admitted: AdmittedSession,
        command: CommandRef,
        mut record: Record,
    ) -> Option<CommandOutcome> {
        if record.request.is_some() {
            return Some(ResultCode::PartnerBusy.into());
        }
        let lives = self.trade_lives(&record)?;
        let side = usize::from(record.sessions[1] == admitted.game_session_id);
        if !lives[side].matches_admitted(&admitted) {
            return Some(ResultCode::Stale.into());
        }
        let may_transfer = record.accepts[side].is_none()
            && record.accepts[1 - side].is_some()
            && record.staged.is_none();
        drop(runtime);
        let preflight = super::preflight::read_retry_detailed(self.root, async || {
            let (sight, fences, clear) = self
                .trade_accept_sight(permit, &record, &lives, command)
                .await?;
            let prepared = if clear {
                self.trade_unchanged(&record, fences).await?;
                let pair = record.pair.ok_or(ResultCode::Stale)?;
                let native = self
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .ok_or_else(|| {
                        CheckError::Caused(CommandOutcome::rejected("native_gameplay_missing"))
                    })?;
                let weights = NativeItemWeights(native)
                    .for_player_trade(self, &record.sessions)
                    .await;
                let leaves = self
                    .root
                    .preflight_player_trade(
                        self.character,
                        self.holder,
                        fences,
                        record.commands,
                        [
                            record.items[0].ok_or(ResultCode::Stale)?,
                            record.items[1].ok_or(ResultCode::Stale)?,
                        ],
                        record.digest,
                        &weights,
                    )
                    .await
                    .map_err(CheckError::from)?
                    .map_err(CheckError::from)?;
                if record.offers != leaves.clone().map(Some) {
                    return Err(ResultCode::Stale.into());
                }
                // This is still read-only preparation. Retain the same command budget
                // through the transfer's final read, before accepting or freezing anything.
                // Transient read contention retries; other errors/missing progression retain
                // their existing fail-closed outcome after this preflight returns.
                let progression = if may_transfer {
                    use crate::durability::character_progression::CharacterProgressionError;
                    Some(
                        match self
                            .root
                            .read_character_progression(self.character, fences[side].character_id)
                            .await
                        {
                            Err(CharacterProgressionError::Unavailable(error))
                                if matches!(
                                    error,
                                    crate::durability::DurabilityError::RootUnavailable
                                        | crate::durability::DurabilityError::Database(
                                            crate::durability::SqlxFailureClass::RetryableStatement
                                        )
                                ) =>
                            {
                                return Err(CheckError::from(error));
                            }
                            result => result,
                        },
                    )
                } else {
                    None
                };
                Some((leaves, pair, progression, weights))
            } else {
                None
            };
            let runtime = self.runtime.lock().await;
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| CheckError::Unavailable)?;
            let objects = self.door.try_lock().map_err(|_| CheckError::Unavailable)?;
            let current = self
                .states
                .player_trades
                .0
                .lock()
                .map_err(|_| CheckError::Caused(CommandOutcome::rejected("book_poisoned")))?
                .matches_accept_snapshot(&record, &lives);
            if !current {
                return Err(ResultCode::Stale.into());
            }
            if self.trade_accept_proof(&runtime, &states, &objects, &record, &lives)? != sight {
                // Any movement or local door change invalidates the ray read.
                return Err(CheckError::Unavailable);
            }
            let (leaves, pair, progression, weights) = prepared.ok_or(ResultCode::TooFar)?;
            Ok((
                fences,
                leaves,
                pair,
                progression,
                weights,
                runtime,
                states,
                objects,
            ))
        })
        .await;
        let (fences, leaves, pair, progression, weights, runtime, states, objects) = match preflight
        {
            Ok(v) => v,
            Err(reason) if reason.cause == "retry_budget_exhausted" => {
                return Some(ResultCode::PartnerBusy.into());
            }
            Err(reason) => {
                self.states
                    .player_trades
                    .0
                    .lock()
                    .ok()?
                    .close(&record, reason.code)?;
                return Some(reason);
            }
        };
        if record.accepts[side].is_some() {
            return Some(ResultCode::Accepted.into());
        }
        if record.staged.is_some() {
            return Some(ResultCode::PartnerBusy.into());
        }
        let prior = record.clone();
        let participant = TradeParticipant {
            accepted: fences[side],
            command,
            leaf: leaves[side].clone(),
        };
        let accepted =
            match record
                .lifecycle
                .accept(side, &pair, command, self.owner_now().get() / 1000)
            {
                Ok(accepted) => accepted,
                Err(reason) => return Some(reason.into()),
            };
        match accepted {
            Accept::First => {
                // Installed only in CommandIngress::terminalize's mutation closure.
                record.staged = Some((side, participant));
                if !self.publish_trade_accept(&prior, &record, &lives)? {
                    return Some(ResultCode::Stale.into());
                }
                Some(ResultCode::Accepted.into())
            }
            Accept::Repeated => Some(ResultCode::Accepted.into()),
            Accept::Transfer => {
                let first = record.accepts[1 - side].clone()?;
                let occurred_at_unix_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()?
                    .as_millis()
                    .try_into()
                    .ok()?;
                let progression = progression?.ok()??;
                let request = PlayerTradeRequest {
                    pair,
                    occurrence_id: identity(command, b"occurrence"),
                    transaction_id: identity(command, b"transaction"),
                    event_id: identity(command, b"event"),
                    occurred_at_unix_ms,
                    participants: [first, participant],
                    content_digest: record.digest,
                    weight_digest: record.digest,
                    node_id: *self.holder.fact().node_id().as_bytes(),
                    node_registration_revision: self.holder.fact().registration_revision(),
                    content_revision: self
                        .active_generation?
                        .identity()
                        .content_revision()
                        .to_owned(),
                    ruleset_revision: progression.context.ruleset,
                    sim_revision: progression.context.simulation,
                };
                record.accepts[side] = Some(request.participants[1].clone());
                record.request = Some(request.clone());
                if !self.publish_trade_accept(&prior, &record, &lives)? {
                    return Some(ResultCode::Stale.into());
                }
                // Freeze in the owner before the first storage await. Cancellation leaves
                // both actor indexes and the identical request available to the lane resolver.
                drop(objects);
                drop(states);
                drop(runtime);
                let verdict = TradeStorageRetry::new(self.root)
                    .ok()?
                    .run(|| {
                        self.root.exchange_player_trade(
                            permit,
                            self.character,
                            self.holder,
                            [fences[1 - side], fences[side]],
                            &weights,
                            request.clone(),
                        )
                    })
                    .await;
                let verdict = verdict.ok()?;
                let outcome = match &verdict {
                    Err(reason) => CommandOutcome::from(*reason),
                    Ok(_) => ResultCode::Completed.into(),
                };
                self.trade_verdict(&record, verdict)?;
                Some(outcome)
            }
        }
    }
    fn publish_trade_accept(
        &self,
        prior: &Record,
        accepted: &Record,
        lives: &[Live; 2],
    ) -> Option<bool> {
        let mut book = self.states.player_trades.0.lock().ok()?;
        if !book.matches_accept_snapshot(prior, lives) {
            return Some(false);
        }
        Some(book.publish(accepted).is_some())
    }

    fn trade_verdict(
        &self,
        record: &Record,
        verdict: Result<TradeReceipt, Refusal>,
    ) -> Option<ResultCode> {
        let result = match verdict {
            Ok(TradeReceipt::Committed | TradeReceipt::AlreadyCommitted) => ResultCode::Completed,
            Ok(TradeReceipt::Absent) => return None,
            Err(e) => result(e),
        };
        self.states
            .player_trades
            .0
            .lock()
            .ok()?
            .close(record, result)?;
        Some(result)
    }

    /// Every physical lane acquisition reconciles a parked trade before new work.
    pub(in crate::gameplay_transport) async fn resolve_player_trades(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;

        let record = {
            let Ok(book) = self.states.player_trades.0.lock() else {
                return Err(DurabilityError::Unavailable);
            };
            book.records.values().find(|r| r.request.is_some()).cloned()
        };
        let Some(record) = record else {
            return Ok(());
        };
        let Some(request) = record.request.clone() else {
            return Err(DurabilityError::Unavailable);
        };
        let budget = TradeStorageRetry::new(self.root)?;
        let verdict = match budget
            .run(|| {
                self.root
                    .reconcile_player_trade(self.character, request.clone())
            })
            .await
        {
            Ok(Ok(TradeReceipt::Absent)) => {
                let Some(native) = self.active_generation.and_then(|g| g.native_gameplay()) else {
                    return Err(DurabilityError::Unavailable);
                };
                let mut fences = request.participants.each_ref().map(|p| p.accepted);
                let store = super::super::FreshAdmissionStore::from_root(self.root.clone());
                for fence in &mut fences {
                    let session = fence.game_session_id;
                    match budget.run(|| store.current_session_at(session)).await {
                        Ok((current, _)) => {
                            if let Some(current) = super::super::item_fence_of(current) {
                                *fence = current;
                            }
                        }
                        Err(error) if TradeStorageRetry::retryable(&error) => return Err(error),
                        // The fenced writer settles absence or invalid session state.
                        Err(_) => {}
                    }
                }
                let weights = NativeItemWeights(native)
                    .for_player_trade(self, &record.sessions)
                    .await;
                // Acceptance already checked the live pair. Once frozen, only a
                // durable receipt or the fenced writer may settle this exchange.
                budget
                    .run(|| {
                        self.root.exchange_player_trade(
                            permit,
                            self.character,
                            self.holder,
                            fences,
                            &weights,
                            request.clone(),
                        )
                    })
                    .await
            }
            outcome => outcome,
        };
        let code = self
            .trade_verdict(&record, verdict?)
            .ok_or(DurabilityError::Unavailable)?;
        let command = record.request.as_ref().map(|r| r.participants[1].command);
        command
            .and_then(|command| self.states.command_ingress.complete_trade(command, code))
            .map(|_| ())
            .ok_or(DurabilityError::Unavailable)
    }
}
