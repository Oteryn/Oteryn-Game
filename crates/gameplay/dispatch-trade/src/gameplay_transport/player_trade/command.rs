use super::host::NativeItemWeights;
use super::host::NotReady;
use super::host::SAVED_BEFORE_COMMAND;
use super::*;
use crate::durability::channel_batch::SaveSession;
use crate::durability::spell_owner_commit::SpellLanePermit;

impl<H: TradeHost> TradeOwner<'_, '_, '_, '_, H> {
    pub async fn trade_command(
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
            super::host::operator_event(&format!(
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
        if !self.host.command_pending(command) {
            return Some(ResultCode::Rejected.into());
        }
        let arrival_ms = self.host.owner_now().get() / 1000;
        {
            let mut book = self.host.trades().0.lock().ok()?;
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
        if matches!(intent, Intent::Cancel) {
            return self
                .trade_command_attempt(admitted, command, intent, item, deadline)
                .await;
        }
        // An attempt ends on a busy holder only before it changes the book or issues SQL, and it
        // gives the lane and the runtime back first. So the wait blocks this trader alone, and it
        // may last as long as a STEP waits: a batch of other owners holds the one holder longer
        // than the one second command window.
        let Ok(budget) = super::host::AdmissionRetryBudget::for_foreground_root(
            &admitted.game_session_id,
            self.root,
        ) else {
            return Some(CommandOutcome::budget_exhausted());
        };
        loop {
            let outcome = {
                // Kept until the outcome is known, by the record when this command ends before:
                // neither trader plays from a copy of before it.
                let settled = match intent {
                    Intent::Accept { .. } => self.settle_traders(admitted.game_session_id).await,
                    _ => Ok(None),
                };
                match settled {
                    Ok(_settled) => {
                        self.trade_command_attempt(admitted, command, intent, item, deadline)
                            .await?
                    }
                    // The holder is free here, and it is the freeze of the other trader (a logout, for
                    // one) that has to end. A turn at the holder would come at once, again and
                    // again, and keep that end from running.
                    Err(_) => {
                        if budget.retries_observation().await {
                            continue;
                        }
                        return Some(CommandOutcome::rejected("trader_not_saved"));
                    }
                }
            };
            if !outcome.holder_unavailable
                || !budget
                    .retries_unavailable(super::host::AdmissionRefusal::Unavailable)
                    .await
            {
                return Some(outcome);
            }
        }
    }

    /// The exchange reads and changes the stored items of both traders. What either was shown is
    /// saved first, and nothing new is recorded for them until the answer is dropped. The caller
    /// holds no lane, because a save may need it.
    async fn settle_traders(
        &self,
        session: GameSessionId,
    ) -> Result<Option<SettledTraders<'_>>, NotReady> {
        let Some(journal) = self.host.journal().filter(|journal| journal.is_on()) else {
            return Ok(None);
        };
        let traders: Vec<_> = {
            let Ok(book) = self.host.trades().0.lock() else {
                return Ok(None);
            };
            let sessions = book.record(session).map(|record| record.sessions);
            let fence_of = |trader| book.live.get(&trader)?.admitted.item_fence.as_ref();
            sessions
                .into_iter()
                .flatten()
                .map(|trader| (trader, fence_of(trader).map(SaveSession::of)))
                .collect()
        };
        // The list knows a trader only from the first read of its items on. That read may begin
        // while the exchange runs, so the admitted session counts.
        let parties: Vec<_> = traders
            .into_iter()
            .filter_map(|(trader, admitted)| journal.session_of(trader).or(admitted))
            .collect();
        if parties.is_empty() {
            return Ok(None);
        }
        let deadline = tokio::time::Instant::now() + SAVED_BEFORE_COMMAND;
        let ready = journal.commit_first(&parties, deadline).await?;
        // The frozen copy is the one of before the exchange, and a view would still show it.
        for party in &parties {
            journal.forget_carried(party.character);
        }
        Ok(Some(SettledTraders {
            trades: self.host.trades(),
            journal,
            session,
            ready: Some(ready),
        }))
    }

    async fn trade_command_attempt(
        &self,
        admitted: AdmittedSession,
        command: CommandRef,
        intent: Intent,
        item: Option<ItemKey>,
        deadline: tokio::time::Instant,
    ) -> Option<CommandOutcome> {
        let (permit, runtime) = loop {
            let permit = match self.host.try_spell_lane_permit().await.checkout_outcome() {
                super::host::CheckoutOutcome::Acquired(permit) => permit,
                super::host::CheckoutOutcome::Busy(_) => {
                    return Some(CommandOutcome::budget_exhausted());
                }
                super::host::CheckoutOutcome::Failed(error) => {
                    super::host::report_checkout_failure(&error);
                    return None;
                }
            };
            let runtime = self.runtime.lock().await;
            let staged = self
                .host
                .trades()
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
            self.root
                .without_holder_reservation(
                    self.host
                        .trades()
                        .wait_staged(admitted.game_session_id, deadline),
                )
                .await?;
        };
        let now = self.host.owner_now().get() / 1000;
        let record = {
            let book = self.host.trades().0.lock().ok()?;
            let live = book.live.get(&admitted.game_session_id)?;
            if Some(live.actor) != admitted.runtime_actor
                || live.admitted.item_fence != admitted.item_fence
                || live.admitted.continuity.connection_generation
                    != admitted.continuity.connection_generation
            {
                return Some(ResultCode::Stale.into());
            }
            book.record(admitted.game_session_id)
        };
        if let Some(mut current) = record.clone() {
            current.lifecycle.observe(now).ok()?;
            if matches!(current.lifecycle.phase(), Phase::Closed(_)) {
                self.host
                    .trades()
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
                    self.host
                        .trades()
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
                let code = self
                    .trade_offer(
                        runtime,
                        admitted,
                        command,
                        partner,
                        item,
                        record.clone(),
                        now,
                    )
                    .await
                    .map(CommandOutcome::from)
                    .unwrap_or_else(CommandOutcome::from);
                if offer_refusal_text(&code, "").is_some() {
                    let mut book = self.host.trades().0.lock().ok()?;
                    let name = book
                        .live
                        .values()
                        .find(|live| entity(live.actor) == partner)?
                        .name
                        .clone();
                    let text = offer_refusal_text(&code, &name)?;
                    let live = book.live.get_mut(&admitted.game_session_id)?;
                    live.revision = live.revision.checked_add(1)?;
                    live.state.message = text;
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
                let check: Result<_, CheckError> = async {
                    let captured = self.capture_trade_read(&runtime, &lives).await?;
                    drop(runtime);
                    let fences = self.trade_fences(&lives).await?;
                    self.read_trade_sight(&captured.sight, &fences, command)
                        .await?;
                    if let Err(error) = self.trade_unchanged(&record, fences).await {
                        if matches!(error, CheckError::Refused(ResultCode::Stale))
                            && let Ok(mut book) = self.host.trades().0.lock()
                            && book.matches_accept_snapshot(&record, &lives)
                        {
                            let _ = book.close(&record, ResultCode::Stale);
                        }
                        return Err(error);
                    }
                    let runtime = self.runtime.lock().await;
                    self.validate_trade_read(&runtime, &lives, &captured)
                        .await?;
                    Ok(runtime)
                }
                .await;
                let runtime = match check {
                    Ok(runtime) => runtime,
                    Err(CheckError::Unavailable) => return Some(CommandOutcome::budget_exhausted()),
                    Err(reason) => return Some(reason.into()),
                };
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
                let Some(text) = std::num::NonZeroU32::new(count)
                    .and_then(|count| {
                        oteryn_gameplay_items::look::item_text(
                            &policy.record().semantics,
                            count,
                            look_distance,
                        )
                    })
                    .map(|text| {
                        oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::with_sourced_plural(
                            text,
                            &definition.production_key,
                            count,
                        )
                    })
                else {
                    return Some(ResultCode::Rejected.into());
                };
                let mut book = self.host.trades().0.lock().ok()?;
                if !book.matches_accept_snapshot(&record, &lives) {
                    return Some(ResultCode::Stale.into());
                }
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
        runtime: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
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
                    self.host.trades().0.lock().map_err(|_| {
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
                            .visible_players_and_npcs()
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
        let captured = self.capture_trade_read(&runtime, &lives).await?;
        drop(runtime);
        let fences = self.trade_fences(&lives).await?;
        self.read_trade_sight(&captured.sight, &fences, command)
            .await?;
        // A new offer after READY retires the old pair and both accepts. Its id can
        // never authorize a later exchange (PLAYER-TRADE0 changes-cancel rule).
        if let Some(old) = &prior {
            if old.request.is_some() {
                return Err(ResultCode::PartnerBusy.into());
            }
            if old.lifecycle.phase() != Phase::Offered
                || old.sessions[0] == admitted.game_session_id
            {
                self.host
                    .trades()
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
        let digest = captured.digest;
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
        if let Some(old) = &prior {
            self.trade_unchanged(old, [fences[1], fences[0]]).await?;
        }
        let runtime = self.runtime.lock().await;
        self.validate_trade_read(&runtime, &lives, &captured)
            .await?;
        let projection = self.trade_projection(&runtime, &leaf)?;
        let contents = if lives
            .iter()
            .any(|live| live.admitted.continuity.selected_capabilities.contains(501))
        {
            self.trade_contents(&runtime, &leaf)?
        } else {
            Vec::new()
        };
        let mut book = self
            .host
            .trades()
            .0
            .lock()
            .map_err(|_| CheckError::Caused(CommandOutcome::rejected("book_poisoned")))?;
        if !lives.iter().all(|live| {
            book.live
                .get(&live.admitted.game_session_id)
                .is_some_and(|current| current.matches_admitted(&live.admitted))
        }) || prior
            .as_ref()
            .is_some_and(|old| !book.matches_accept_snapshot(old, &lives))
            || (prior.is_none()
                && (lives
                    .iter()
                    .any(|live| book.index.contains_key(&live.admitted.game_session_id))
                    || !has_capacity(book.records.len(), false)))
        {
            return Err(ResultCode::Stale.into());
        }
        let record = if let Some(mut old) = prior {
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
        let may_transfer = record.accepts[side].is_none()
            && record.accepts[1 - side].is_some()
            && record.staged.is_none();
        let Some(room) = self.rooms.gate_attack_target() else {
            return Some(ResultCode::Rejected.into());
        };
        let proof = async {
            super::host::pinned_index(&runtime, self.active_generation)
                .ok_or(ResultCode::Rejected)?;
            if record.binding != runtime.binding()
                || record.digest != runtime.content_pin().server_artifact_digest()
            {
                return Err(ResultCode::Stale.into());
            }
            let states = self.host.lock_spell_states().await;
            let objects = self.door.lock().await;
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
        }
        .await;
        drop(runtime);
        let preflight = async {
            let (positions, revision, sight) = proof?;
            let fences = self.trade_fences(&lives).await?;
            for fence in fences {
                if fence.runtime_scope != record.binding.runtime_scope()
                    || fence.scope_ownership_generation != record.binding.scope_generation()
                {
                    return Err(ResultCode::Stale.into());
                }
            }
            self.read_trade_sight(&sight, &fences, command).await?;
            self.trade_unchanged(&record, fences).await?;
            let pair = record.pair.ok_or(ResultCode::Stale)?;
            let native = self
                .active_generation
                .and_then(|g| g.native_gameplay())
                .ok_or_else(|| {
                    CheckError::Caused(CommandOutcome::rejected("native_gameplay_missing"))
                })?;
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
                    &NativeItemWeights(native).for_admission(&self.0),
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
                            if error.is_holder_unavailable()
                                || matches!(
                                    error,
                                    crate::durability::DurabilityError::Database(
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
            self.trade_fences(&lives).await?;
            Ok((fences, leaves, pair, progression, positions, revision))
        }
        .await;
        let runtime = self.runtime.lock().await;
        let states = self.host.lock_spell_states().await;
        let objects = self.door.lock().await;
        let preflight =
            preflight.and_then(|(fences, leaves, pair, progression, positions, revision)| {
                if record.binding != runtime.binding()
                    || record.digest != runtime.content_pin().server_artifact_digest()
                {
                    return Err(ResultCode::Stale.into());
                }
                if self.capture_trade_pair(&runtime, &states, &lives)? != positions
                    || revision != objects.revision()
                {
                    return Err(CheckError::Unavailable);
                }
                Ok((fences, leaves, pair, progression))
            });
        let now = self.host.owner_now().get() / 1000;
        if !self
            .host
            .trades()
            .0
            .lock()
            .ok()?
            .matches_accept_snapshot(&record, &lives)
        {
            return Some(ResultCode::Stale.into());
        }
        let (fences, leaves, pair, progression) = match preflight {
            Ok(v) => v,
            Err(CheckError::Unavailable) => return Some(CommandOutcome::budget_exhausted()),
            Err(reason) => {
                let reason = CommandOutcome::from(reason);
                self.host
                    .trades()
                    .0
                    .lock()
                    .ok()?
                    .close(&record, reason.code)?;
                return Some(reason);
            }
        };
        record.lifecycle.observe(now).ok()?;
        if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
            self.host
                .trades()
                .0
                .lock()
                .ok()?
                .close(&record, ResultCode::Cancelled)?;
            return Some(ResultCode::Stale.into());
        }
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
        let accepted = record.lifecycle.accept(side, &pair, command, now).ok()?;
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
                drop(objects);
                drop(states);
                drop(runtime);
                // Freeze in the owner before the first storage await. Cancellation leaves
                // both actor indexes and the identical request available to the lane resolver.
                let native = self.active_generation?.native_gameplay()?;
                let _writing = self.trade_writing(
                    request
                        .participants
                        .each_ref()
                        .map(|participant| participant.accepted.character_id),
                );
                let verdict = self
                    .root
                    .exchange_player_trade(
                        permit,
                        self.character,
                        self.holder,
                        [fences[1 - side], fences[side]],
                        &NativeItemWeights(native).for_admission(&self.0),
                        request,
                    )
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
    /// Drops the worn equipment copies of both traders when the exchange ends.
    fn trade_writing(&self, traders: [crate::domain::CharacterId; 2]) -> [impl Send; 2] {
        traders.map(|trader| self.host.worn_writing(trader))
    }

    fn publish_trade_accept(
        &self,
        prior: &Record,
        accepted: &Record,
        lives: &[Live; 2],
    ) -> Option<bool> {
        let mut book = self.host.trades().0.lock().ok()?;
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
        self.host.trades().0.lock().ok()?.close(record, result)?;
        Some(result)
    }

    /// Every physical lane acquisition reconciles a parked trade before new work.
    pub async fn resolve_player_trades(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;

        let record = {
            let Ok(book) = self.host.trades().0.lock() else {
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
        #[cfg(any(test, feature = "test-support"))]
        if self.root.has_holder_waiter()
            && let Ok(barrier) =
                super::host::STEP_TRADE_CHECKOUT_BARRIER.try_with(std::sync::Arc::clone)
        {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let _writing = self.trade_writing(
            request
                .participants
                .each_ref()
                .map(|participant| participant.accepted.character_id),
        );
        let request_parties = request
            .participants
            .each_ref()
            .map(|participant| participant.accepted.character_id);
        let verdict = match self
            .root
            .reconcile_player_trade(self.character, request.clone())
            .await
        {
            Ok(Ok(TradeReceipt::Absent)) => {
                let Some(native) = self.active_generation.and_then(|g| g.native_gameplay()) else {
                    return Err(DurabilityError::Unavailable);
                };
                let mut fences = request.participants.each_ref().map(|p| p.accepted);
                for fence in &mut fences {
                    if let Ok((current, _)) =
                        super::host::FreshAdmissionStore::from_root(self.root.clone())
                            .current_session_at(fence.game_session_id)
                            .await
                        && let Some(current) = super::host::item_fence_of(current)
                    {
                        *fence = current;
                    }
                }
                self.root
                    .exchange_player_trade(
                        permit,
                        self.character,
                        self.holder,
                        fences,
                        &NativeItemWeights(native).for_admission(&self.0),
                        request,
                    )
                    .await
            }
            outcome => outcome,
        };
        if let Some(journal) = self.host.journal() {
            for participant in &request_parties {
                journal.forget_carried(*participant);
            }
        }
        let code = self
            .trade_verdict(&record, verdict?)
            .ok_or(DurabilityError::Unavailable)?;
        let command = record.request.as_ref().map(|r| r.participants[1].command);
        command
            .and_then(|command| self.host.complete_trade(command, code))
            .map(|_| ())
            .ok_or(DurabilityError::Unavailable)
    }
}
