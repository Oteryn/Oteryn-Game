use super::super::item_ref_admission::NativeItemWeights;
use super::*;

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
        let permit = loop {
            let Some(permit) = self.spell_lane_permit().await else {
                return Some(CommandOutcome::budget_exhausted());
            };
            let staged = self
                .states
                .player_trades
                .0
                .lock()
                .ok()?
                .record(admitted.game_session_id)
                .is_some_and(|record| record.staged.is_some());
            if !staged {
                break permit;
            }
            drop(permit);
            // Simultaneous accepts wait for the first Foundation terminalization;
            // they never replace its immutable accept or spuriously return BUSY.
            if self.states.player_trades.wait_staged(admitted.game_session_id, deadline)
                .await.is_none()
            {
                return Some(CommandOutcome::budget_exhausted());
            }
        };
        let now = self.owner_now().get() / 1000;
        let runtime = self.runtime.lock().await;
        let record = {
            let book = self.states.player_trades.0.lock().ok()?;
            let live = book.live.get(&admitted.game_session_id)?;
            if live.admitted.item_fence != admitted.item_fence
                || live.admitted.continuity.connection_generation
                    != admitted.continuity.connection_generation
            {
                return Some(ResultCode::Stale.into());
            }
            if runtime.player_control_facts(live.actor, admitted.game_session_id)
                .map_or(true, |facts| facts.control_loss.is_some())
            {
                return Some(ResultCode::Stale.into());
            }
            book.record(admitted.game_session_id)
        };
        if let Some(mut current) = record.clone() {
            current.lifecycle.observe(now).ok()?;
            if matches!(current.lifecycle.phase(), Phase::Closed(_)) {
                let mut book = self.states.player_trades.0.lock().ok()?;
                if book.matches_record(&current) {
                    book.close(&current, ResultCode::Cancelled)?;
                }
                return Some(ResultCode::Stale.into());
            }
        }
        match intent {
            Intent::Cancel => {
                if let Some(record) = record {
                    if record.request.is_some() {
                        return Some(ResultCode::PartnerBusy.into());
                    }
                    let mut book = self.states.player_trades.0.lock().ok()?;
                    if !book.matches_record(&record) {
                        return Some(ResultCode::Stale.into());
                    }
                    book.close(&record, ResultCode::Cancelled)?;
                }
                Some(ResultCode::Cancelled.into())
            }
            Intent::Offer { partner, .. } => {
                drop(runtime);
                drop(permit);
                let Some(ItemKey::Instance(item)) = item else {
                    return Some(ResultCode::NotTradeable.into());
                };
                let code = super::preflight::read_retry_detailed(self.root, async || {
                    self.trade_offer(
                        admitted,
                        command,
                        partner,
                        item,
                        record.clone(),
                    )
                    .await
                })
                .await
                .map(CommandOutcome::from)
                .unwrap_or_else(|r| r);
                if code.code == ResultCode::TooFar {
                    let runtime = self.runtime.lock().await;
                    let mut book = self.states.player_trades.0.lock().ok()?;
                    let same_trade = match &record {
                        Some(record) => book.matches_record(record),
                        None => book.record_ref(admitted.game_session_id).is_none(),
                    };
                    if !same_trade {
                        return Some(ResultCode::Stale.into());
                    }
                    let name = book
                        .live
                        .values()
                        .find(|live| entity(live.actor) == partner)?
                        .name
                        .clone();
                    let live = book.live.get_mut(&admitted.game_session_id)?;
                    if !live.matches_admission(admitted)
                        || runtime.player_control_facts(live.actor, admitted.game_session_id)
                            .map_or(true, |facts| facts.control_loss.is_some())
                    {
                        return Some(ResultCode::Stale.into());
                    }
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
                drop(runtime);
                drop(permit);
                self.trade_accept(admitted, command, record)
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
                drop(runtime);
                drop(permit);
                let checked = super::preflight::read_retry_detailed(self.root, async || {
                    let read = self.trade_command_read(&lives, &record).await?;
                    let checked = async {
                        let fences = self.read_trade_sight(&read, &lives).await?;
                        self.trade_unchanged(&record, fences).await
                    }.await;
                    if matches!(checked, Err(CheckError::Unavailable)) {
                        return Err(CheckError::Unavailable);
                    }
                    let guards = self.finish_trade_read(&read, &lives).await?;
                    Ok((checked, read.geometry.positions, guards))
                }).await;
                let (_permit, _runtime, positions) = match checked {
                    Ok((Ok(()), positions, (permit, runtime))) => (permit, runtime, positions),
                    Ok((Err(reason), _, _)) => {
                        let reason = CommandOutcome::from(reason);
                        let mut book = self.states.player_trades.0.lock().ok()?;
                        if book.matches_lives(&lives) && book.matches_record(&record) {
                            book.close(&record, reason.code)?;
                        }
                        return Some(reason);
                    }
                    Err(reason) => return Some(reason),
                };
                let side = usize::from(record.sessions[1] == admitted.game_session_id);
                // A held trade item is at its owner's authoritative runtime position.
                let [a, b] = positions;
                let look_distance = if counter_offer {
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
                if !book.matches_lives(&lives) || !book.matches_record(&record) {
                    return Some(ResultCode::Stale.into());
                }
                let mut current = record.clone();
                current.lifecycle.observe(self.owner_now().get() / 1000).ok()?;
                if matches!(current.lifecycle.phase(), Phase::Closed(_)) {
                    book.close(&current, ResultCode::Cancelled)?;
                    return Some(ResultCode::Stale.into());
                }
                let live = book.live.get_mut(&admitted.game_session_id)?;
                live.revision = live.revision.checked_add(1)?;
                live.state.look = text;
                Some(ResultCode::Offered.into())
            }
        }
    }

    async fn trade_command_read(
        &self,
        lives: &[Live; 2],
        record: &Record,
    ) -> Result<super::observation::TradeRead, CheckError> {
        let runtime = self.runtime.lock().await;
        let read = self.prepare_trade_read(&runtime, lives, Some(record));
        if let Err(CheckError::Refused(reason)) = &read {
            let mut book = self.states.player_trades.0.lock().map_err(|_| ResultCode::Rejected)?;
            if book.matches_lives(lives) && book.matches_record(record) {
                book.close(record, *reason).ok_or(ResultCode::Rejected)?;
            }
        }
        read
    }

    async fn trade_offer(
        &self,
        admitted: AdmittedSession,
        command: CommandRef,
        partner: EntityRef,
        item: [u8; 16],
        prior: Option<Record>,
    ) -> Result<ResultCode, CheckError> {
        let lives =
            {
                let runtime = self.runtime.lock().await;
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
                if !own.matches_admission(admitted) {
                    return Err(ResultCode::Stale.into());
                }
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
        let read = self.trade_read(&lives, prior.as_ref()).await?;
        let fences = self.read_trade_sight(&read, &lives).await?;
        // A new offer after READY retires the old pair and both accepts. Its id can
        // never authorize a later exchange (PLAYER-TRADE0 changes-cancel rule).
        if let Some(old) = &prior {
            if old.request.is_some() {
                return Err(ResultCode::PartnerBusy.into());
            }
            if old.lifecycle.phase() != Phase::Offered
                || old.sessions[0] == admitted.game_session_id
            {
                let (_permit, _runtime) = self.finish_trade_read(&read, &lives).await?;
                let mut book = self.states.player_trades.0.lock()
                    .map_err(|_| CheckError::Caused(CommandOutcome::rejected("book_poisoned")))?;
                if book.matches_lives(&lives) && book.matches_record(old) {
                    book.close(old, ResultCode::Stale).ok_or(ResultCode::Rejected)?;
                }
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
        let digest = read.geometry.digest;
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
        let (_permit, runtime) = self.finish_trade_read(&read, &lives).await?;
        let projection = self.trade_projection(&runtime, &leaf)?;
        let contents = if lives
            .iter()
            .any(|live| live.admitted.continuity.selected_capabilities.contains(501))
        {
            self.trade_contents(&runtime, &leaf)?
        } else {
            Vec::new()
        };
        let mut book = self.states.player_trades.0.lock().map_err(|_| {
            CheckError::Caused(CommandOutcome::rejected("book_poisoned"))
        })?;
        if !book.matches_lives(&lives)
            || prior.as_ref().is_some_and(|record| !book.matches_record(record))
        {
            return Err(ResultCode::Stale.into());
        }
        if prior.is_none()
            && lives.iter().any(|live| book.index.contains_key(&live.admitted.game_session_id))
        {
            return Err(ResultCode::PartnerBusy.into());
        }
        if !has_capacity(book.records.len(), prior.is_some()) {
            return Err(ResultCode::PartnerBusy.into());
        }
        let now = self.owner_now().get() / 1000;
        let updating = prior.is_some();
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
                accept_lock: Default::default(),
                staged: None,
                request: None,
                frozen_sight: None,
            }
        };
        if updating {
            if !book.update(&record).ok_or(ResultCode::Rejected)? {
                return Err(ResultCode::Stale.into());
            }
        } else {
            book.publish(&record).ok_or(ResultCode::Rejected)?;
        }
        Ok(ResultCode::Offered)
    }

    async fn trade_accept(
        &self,
        admitted: AdmittedSession,
        command: CommandRef,
        original: Record,
    ) -> Option<CommandOutcome> {
        let side = usize::from(original.sessions[1] == admitted.game_session_id);
        // Sequence Accept preflights for this trade so its two peers do not
        // compete for the storage holder. Unrelated Channel work can proceed.
        let _accept = original.accept_lock.lock().await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        if self.states.player_trades.wait_staged(admitted.game_session_id, deadline)
            .await.is_none()
        {
            return Some(CommandOutcome::budget_exhausted());
        }
        let preflight = super::preflight::read_retry_detailed(self.root, async || {
            let (record, lives) = {
                let book = self.states.player_trades.0.lock()
                    .map_err(|_| ResultCode::Rejected)?;
                let record = book.record(admitted.game_session_id).ok_or(ResultCode::Stale)?;
                if record.id != original.id || record.commands != original.commands {
                    return Err(ResultCode::Stale.into());
                }
                if record.request.is_some() {
                    return Err(ResultCode::PartnerBusy.into());
                }
                if record.staged.is_some() {
                    return Err(CheckError::Changed);
                }
                let lives = [
                    book.live.get(&record.sessions[0]).ok_or(ResultCode::Stale)?.clone(),
                    book.live.get(&record.sessions[1]).ok_or(ResultCode::Stale)?.clone(),
                ];
                if !lives[side].matches_admission(admitted) {
                    return Err(ResultCode::Stale.into());
                }
                (record, lives)
            };
            let may_transfer = record.accepts[side].is_none()
                && record.accepts[1 - side].is_some();
            let read = self.trade_command_read(&lives, &record).await?;
            let checked = async {
                let fences = self.read_trade_sight(&read, &lives).await?;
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
                    &NativeItemWeights(native).with_wheel(self.premium_coordinator),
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
                Ok((fences, leaves, pair, progression))
            }.await;
            if matches!(checked, Err(CheckError::Unavailable)) {
                return Err(CheckError::Unavailable);
            }
            let guards = self.finish_trade_read(&read, &lives).await?;
            Ok((checked, record, lives, read.geometry, guards))
        }).await;
        let (checked, mut record, lives, geometry, (permit, runtime)) = match preflight {
            Ok(value) => value,
            Err(reason) => return Some(reason),
        };
        let ready = record.clone();
        let (request, fences) = {
            let mut book = self.states.player_trades.0.lock().ok()?;
            if !book.matches_lives(&lives) || !book.matches_record(&record) {
                return Some(ResultCode::Stale.into());
            }
            let (fences, leaves, pair, progression) = match checked {
                Ok(value) => value,
                Err(reason) => {
                    let reason = CommandOutcome::from(reason);
                    book.close(&record, reason.code)?;
                    return Some(reason);
                }
            };
            if record.accepts[side].is_some() {
                return Some(ResultCode::Accepted.into());
            }
            if record.staged.is_some() {
                return Some(ResultCode::PartnerBusy.into());
            }
            let participant = TradeParticipant {
                accepted: fences[side],
                command,
                leaf: leaves[side].clone(),
            };
            let now = self.owner_now().get() / 1000;
            record.lifecycle.observe(now).ok()?;
            if matches!(record.lifecycle.phase(), Phase::Closed(_)) {
                book.close(&record, ResultCode::Cancelled)?;
                return Some(ResultCode::Stale.into());
            }
            let accepted = record.lifecycle.accept(side, &pair, command, now).ok()?;
            match accepted {
                Accept::First => {
                    // Installed only in CommandIngress::terminalize's mutation closure.
                    record.staged = Some((side, participant));
                    if !book.update(&record)? {
                        return Some(ResultCode::Stale.into());
                    }
                    return Some(ResultCode::Accepted.into());
                }
                Accept::Repeated => return Some(ResultCode::Accepted.into()),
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
                    record.frozen_sight = Some(std::sync::Arc::new(geometry));
                    if !book.update(&record)? {
                        return Some(ResultCode::Stale.into());
                    }
                    (request, [fences[1 - side], fences[side]])
                }
            }
        };
        drop(runtime);
        drop(permit);
        // The frozen request and both actor indexes survive a cancelled storage future.
        let native = self.active_generation?.native_gameplay()?;
        let verdict = self.root.exchange_player_trade_checked(
            self.character,
            self.holder,
            fences,
            &NativeItemWeights(native).with_wheel(self.premium_coordinator),
            request,
            ((self.rooms().gate_attack_target()?, &record.frozen_sight.as_ref()?.tiles),
                || self.reprove_frozen_trade(&record, fences)),
        ).await.ok()?;
        let _runtime = self.runtime.lock().await;
        if verdict == Ok(TradeReceipt::Busy) {
            let mut book = self.states.player_trades.0.lock().ok()?;
            if !book.matches_record(&record) || !book.matches_lives(&lives) {
                return Some(ResultCode::Stale.into());
            }
            book.update(&ready)?;
            return Some(CommandOutcome::budget_exhausted());
        }
        let outcome = match &verdict {
            Err(reason) => CommandOutcome::from(*reason),
            Ok(_) => ResultCode::Completed.into(),
        };
        self.trade_verdict(&record, verdict)?;
        Some(outcome)
    }
    fn reprove_frozen_trade(
        &self,
        record: &Record,
        fences: [CurrentCharacterItemFence; 2],
    ) -> Result<Result<(), Refusal>, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;
        // Another owner may be holding the runtime while waiting for this
        // transaction's storage locks. Refuse the proof retryably instead of waiting.
        let runtime = self.runtime.try_lock().map_err(|_| DurabilityError::RootUnavailable)?;
        let Some(lives) = self.trade_lives(record) else {
            return Ok(Err(Refusal::Stale));
        };
        if lives.iter().any(|live| {
            !live.admitted.item_fence.is_some_and(|fence| fences.contains(&fence))
        }) {
            return Ok(Err(Refusal::Stale));
        }
        let geometry = match self.trade_geometry(&runtime, &lives) {
            Ok(geometry) => geometry,
            Err(CheckError::Changed | CheckError::Unavailable) => {
                return Err(DurabilityError::RootUnavailable);
            }
            Err(CheckError::Refused(ResultCode::TooFar)) => return Ok(Err(Refusal::TooFar)),
            Err(_) => return Ok(Err(Refusal::Stale)),
        };
        let book = self.states.player_trades.0.lock().map_err(|_| DurabilityError::Unavailable)?;
        if !book.matches_record(record) || !book.matches_lives(&lives)
            || record.frozen_sight.as_deref() != Some(&geometry)
        {
            return Ok(Err(Refusal::Stale));
        }
        Ok(Ok(()))
    }

    fn trade_verdict(
        &self,
        record: &Record,
        verdict: Result<TradeReceipt, Refusal>,
    ) -> Option<ResultCode> {
        let result = match verdict {
            Ok(TradeReceipt::Committed | TradeReceipt::AlreadyCommitted) => ResultCode::Completed,
            Ok(TradeReceipt::Absent | TradeReceipt::Busy) => return None,
            Err(e) => result(e),
        };
        let mut book = self.states.player_trades.0.lock().ok()?;
        if !book.matches_record(record) {
            return None;
        }
        book.close(record, result)?;
        Some(result)
    }

    /// Only a participant's refresh or lifecycle needs to wait for this exchange.
    pub(in crate::gameplay_transport) async fn resolve_player_trade(
        &self,
        session: GameSessionId,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;

        let record = self
            .states
            .player_trades
            .0
            .lock()
            .map_err(|_| DurabilityError::Unavailable)?
            .record(session);
        let Some(record) = record else {
            return Ok(());
        };
        let Some(request) = record.request.clone() else {
            return Ok(());
        };
        // The original Accept and both peers' recovery polls share this lock.
        let Ok(_attempt) = record.accept_lock.try_lock() else {
            return Ok(());
        };
        let still_frozen = self
            .states
            .player_trades
            .0
            .lock()
            .map_err(|_| DurabilityError::Unavailable)?
            .matches_record(&record);
        if !still_frozen {
            return Ok(());
        }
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
                        super::super::FreshAdmissionStore::from_root(self.root.clone())
                            .current_session_at(fence.game_session_id)
                            .await
                        && let Some(current) = super::super::item_fence_of(current)
                    {
                        *fence = current;
                    }
                }
                let sight = record
                    .frozen_sight
                    .as_ref()
                    .ok_or(DurabilityError::Unavailable)?;
                let room = self.rooms().gate_attack_target().ok_or(DurabilityError::Unavailable)?;
                self.root
                    .exchange_player_trade_checked(
                        self.character,
                        self.holder,
                        fences,
                        &NativeItemWeights(native).with_wheel(self.premium_coordinator),
                        request,
                        ((room, &sight.tiles), || self.reprove_frozen_trade(&record, fences)),
                    )
                    .await
            }
            outcome => outcome,
        };
        let verdict = verdict?;
        if verdict == Ok(TradeReceipt::Busy) {
            return Ok(());
        }
        // A committed receipt is historical. Reprove the retained request at
        // publication even if a participant can no longer start a new exchange.
        let _runtime = self.runtime.lock().await;
        let code = self.trade_verdict(&record, verdict).ok_or(DurabilityError::Unavailable)?;
        let command = record.request.as_ref().map(|r| r.participants[1].command);
        command
            .and_then(|command| self.states.command_ingress.complete_trade(command, code))
            .map(|_| ())
            .ok_or(DurabilityError::Unavailable)
    }
}
