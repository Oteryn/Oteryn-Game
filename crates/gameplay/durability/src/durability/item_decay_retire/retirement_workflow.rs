//! The shared frozen one-item retirement workflow for both admitted causes.
use super::*;
use crate::durability::db::{FinalSemanticPass, commit_semantic_read};
#[cfg(any(test, feature = "test-support"))]
use crate::durability::world_reset::test_support::{RetirementPhase, RetirementProbe};

impl DurabilityRoot {
    /// Validate the step and reserve its logical `DECAY_RETIRE` under the
    /// current owner fence, or resume this generation's reservation with the
    /// same identities and budget. An item that already retired resumes its
    /// committed reservation regardless of the fence, so the original result
    /// stays reachable. A refusal writes nothing; this retires nothing.
    pub async fn freeze_decay_retire(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CorpseDecayFence,
        step: DecayRetireStep,
    ) -> Result<DecayRetireCandidate> {
        check_uuid_v7(&step.corpse_item_instance_id)?;
        check_uuid_v7(&step.item_instance_id)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DecayRetireError::AuthorityRejected)?;
        let root = self.clone();
        let node = node.clone();
        let activity_node =
            matches!(step.cause, RetireCause::ActivityRetirement(_)).then(|| node.clone());
        let reservation = self
            .issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = open_retirement(holder, deadline, &recovery).await?;
                    lock_cause(&mut tx, step.item_instance_id).await?;
                    if !activity_retirement::replay_current(
                        &mut tx,
                        Some(&node),
                        step.cause,
                        fence.scope_ownership_generation.get(),
                    )
                    .await?
                    {
                        return Ok(Err(DecayRetireError::AuthorityRejected));
                    }
                    if let Some(receipt) = load_receipt(&mut tx, step.item_instance_id).await? {
                        let committed = decode_receipt(&receipt)?;
                        if committed.corpse_item_instance_id != step.corpse_item_instance_id
                            || !world_reset_cause::receipt_matches(&receipt, step.cause)?
                        {
                            return Ok(Err(DecayRetireError::ConflictingCause));
                        }
                        let generation: String =
                            receipt.try_get("fence_scope_ownership_generation")?;
                        let Some(row) =
                            load_reservation(&mut tx, step.item_instance_id, &generation).await?
                        else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        let reservation = decode_reservation(&row)?;
                        tx.commit(deadline).await?;
                        return Ok(Ok(reservation));
                    }
                    let generation = fence.scope_ownership_generation.get().to_string();
                    if let Some(row) =
                        load_reservation(&mut tx, step.item_instance_id, &generation).await?
                    {
                        let reservation = decode_reservation(&row)?;
                        if reservation.corpse_item_instance_id != step.corpse_item_instance_id
                            || reservation.cause != step.cause
                        {
                            return Ok(Err(DecayRetireError::ConflictingCause));
                        }
                        if !fence_matches(&reservation, &node)
                            || !activity_retirement::cause_fence_is_live(
                                &mut tx, &node, &fence, step.cause,
                            )
                            .await?
                        {
                            return Ok(Err(DecayRetireError::AuthorityRejected));
                        }
                        if let Err(error) = admit(&root, &node, &mut tx, &fence, step).await? {
                            return Ok(Err(error));
                        }
                        tx.commit(deadline).await?;
                        return Ok(Ok(reservation));
                    }

                    if !activity_retirement::cause_fence_is_live(&mut tx, &node, &fence, step.cause)
                        .await?
                    {
                        return Ok(Err(DecayRetireError::AuthorityRejected));
                    }
                    let admitted = match admit(&root, &node, &mut tx, &fence, step).await? {
                        Ok(admitted) => admitted,
                        Err(error) => return Ok(Err(error)),
                    };
                    let reservation = match reserve(&mut tx, &node, &fence, step, &admitted).await?
                    {
                        Ok((reservation, _)) => reservation,
                        Err(error) => return Ok(Err(error)),
                    };
                    tx.commit(deadline).await?;
                    Ok(Ok(reservation))
                })
            })
            .await??;
        Ok(DecayRetireCandidate {
            step,
            fence_generation: reservation.fence_generation,
            transaction_id: reservation.transaction_id,
            event_id: reservation.event_id,
            occurred_at_unix_ms: reservation.occurred_at_unix_ms,
            deadline_unix_ms: reservation.deadline_unix_ms,
            envelope: reservation.envelope,
            work_units_used: reservation.work_units_used,
            activity_node,
        })
    }

    /// Durably charge one DUR03-RL-08 work unit to the reservation in its own
    /// committed transaction before the pass does any work.
    /// The holder stays checked out for the one pass the unit pays for, so a queued
    /// waiter cannot take it in between and leave the unit spent on nothing.
    async fn charge_decay_retire_work_unit(
        &self,
        recovery: CharacterRecoveryFenceV1,
        candidate: &mut DecayRetireCandidate,
    ) -> Result<FinalSemanticPass> {
        if candidate.work_units_used >= RL08_RETRY_WORK_UNITS_MAX {
            return Err(DecayRetireError::CapacityExceeded);
        }
        let item = candidate.step.item_instance_id;
        let generation = candidate.fence_generation.to_string();
        let transaction_id = candidate.transaction_id;
        let activity_node = candidate.activity_node.clone();
        let cause = candidate.step.cause;
        let charged = self
            .issue_semantic_pass_in_turn()
            .await?
            .run_then_keep(&mut (), move |holder, deadline, _| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if matches!(cause, RetireCause::ActivityRetirement(_)) {
                        lock_admission_relations(&mut tx).await?;
                        if !activity_retirement::replay_current(
                            &mut tx,
                            activity_node.as_ref(),
                            cause,
                            generation
                                .parse()
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                        )
                        .await?
                        {
                            return Ok(Err(DecayRetireError::AuthorityRejected));
                        }
                    }
                    let used = sqlx::query(
                        "UPDATE game_item_decay_retire_reservations \
                            SET work_units_used = work_units_used + 1 \
                          WHERE item_instance_id = encode($1,'hex')::uuid \
                            AND fence_scope_ownership_generation = $2::text::numeric(20,0) \
                            AND transaction_id = encode($3,'hex')::uuid \
                            AND work_units_used < $4 RETURNING work_units_used",
                    )
                    .bind(item.as_slice())
                    .bind(&generation)
                    .bind(transaction_id.as_slice())
                    .bind(i16::from(RL08_RETRY_WORK_UNITS_MAX))
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(used) = used else {
                        let reserved = sqlx::query(
                            "SELECT 1 FROM game_item_decay_retire_reservations \
                              WHERE item_instance_id = encode($1,'hex')::uuid \
                                AND fence_scope_ownership_generation = $2::text::numeric(20,0) \
                                AND transaction_id = encode($3,'hex')::uuid",
                        )
                        .bind(item.as_slice())
                        .bind(&generation)
                        .bind(transaction_id.as_slice())
                        .fetch_optional(&mut *tx)
                        .await?;
                        return Ok(Err(if reserved.is_some() {
                            DecayRetireError::CapacityExceeded
                        } else {
                            DecayRetireError::ConflictingCandidate
                        }));
                    };
                    let used = u8::try_from(used.try_get::<i16, _>("work_units_used")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(used))
                })
            })
            .await?;
        match charged {
            Ok((used, pass)) => {
                candidate.work_units_used = used;
                Ok(pass)
            }
            Err(DecayRetireError::CapacityExceeded) => {
                candidate.work_units_used = RL08_RETRY_WORK_UNITS_MAX;
                Err(DecayRetireError::CapacityExceeded)
            }
            Err(error) => Err(error),
        }
    }

    /// Commit one frozen step. An item that already retired returns its
    /// original terminal result without reacquiring owner authority. A new
    /// retirement commits only under the reservation's live fence and with
    /// the authoritative before-state still admitting it now.
    pub async fn commit_decay_retire(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CorpseDecayFence,
        candidate: &mut DecayRetireCandidate,
    ) -> Result<DecayRetireOutcome> {
        // SPELL-LOCK-2 §1.2: the DELETE fires the key-33 owner lock of the corpse's Channel, so
        // the lane is that Channel's and is held to the end of the transaction.
        permit.check_scope(fence.runtime_scope)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DecayRetireError::AuthorityRejected)?;
        let pass = self
            .charge_decay_retire_work_unit(recovery.clone(), candidate)
            .await?;
        let step = candidate.step;
        let generation = candidate.fence_generation;
        let transaction_id = candidate.transaction_id;
        let event_id = candidate.event_id;
        let occurred_at_unix_ms = candidate.occurred_at_unix_ms;
        let envelope = candidate.envelope.clone();
        let root = self.clone();
        let node = node.clone();
        let mut context = permit;

        pass.run_with_context(&mut context, move |holder, deadline, permit| {
            Box::pin(async move {
                let permit: &SpellLanePermit = permit;
                #[cfg(any(test, feature = "test-support"))]
                let mut profile = RetirementProbe::start(step.item_instance_id);
                let mut tx = open_retirement(holder, deadline, &recovery).await?;
                lock_cause(&mut tx, step.item_instance_id).await?;
                if !activity_retirement::replay_current(
                    &mut tx,
                    Some(&node),
                    step.cause,
                    fence.scope_ownership_generation.get(),
                )
                .await?
                {
                    return Ok(Err(DecayRetireError::AuthorityRejected));
                }

                if let Some(row) = load_receipt(&mut tx, step.item_instance_id).await? {
                    let committed = decode_receipt(&row)?;
                    if committed.corpse_item_instance_id != step.corpse_item_instance_id
                        || !world_reset_cause::receipt_matches(&row, step.cause)?
                    {
                        return Ok(Err(DecayRetireError::ConflictingCause));
                    }
                    #[cfg(any(test, feature = "test-support"))]
                    if let Some(profile) = profile.as_mut() {
                        profile.begin_commit(deadline);
                    }
                    tx.commit(deadline).await?;
                    #[cfg(any(test, feature = "test-support"))]
                    if let Some(profile) = profile.as_mut() {
                        profile.committed();
                    }
                    return Ok(Ok(DecayRetireOutcome::AlreadyCommitted(committed)));
                }

                if generation != fence.scope_ownership_generation.get() {
                    return Ok(Err(DecayRetireError::AuthorityRejected));
                }
                let Some(row) =
                    load_reservation(&mut tx, step.item_instance_id, &generation.to_string())
                        .await?
                else {
                    return Ok(Err(DecayRetireError::ConflictingCandidate));
                };
                let reservation = decode_reservation(&row)?;
                if reservation.transaction_id != transaction_id
                    || reservation.event_id != event_id
                    || reservation.occurred_at_unix_ms != occurred_at_unix_ms
                    || reservation.corpse_item_instance_id != step.corpse_item_instance_id
                    || reservation.cause != step.cause
                    || reservation.envelope != envelope
                {
                    return Ok(Err(DecayRetireError::ConflictingCandidate));
                }
                if identity_reused(&mut tx, transaction_id, event_id).await? {
                    return Ok(Err(DecayRetireError::ConflictingCandidate));
                }
                if !fence_matches(&reservation, &node)
                    || !activity_retirement::cause_fence_is_live(&mut tx, &node, &fence, step.cause)
                        .await?
                {
                    return Ok(Err(DecayRetireError::AuthorityRejected));
                }
                let admitted = match admit(&root, &node, &mut tx, &fence, step).await? {
                    Ok(admitted) => admitted,
                    Err(error) => return Ok(Err(error)),
                };
                let tuple = match frozen_step(&tx, &fence, step, &admitted, &reservation)? {
                    Ok(tuple) => tuple,
                    Err(error) => return Ok(Err(error)),
                };
                world_reset_cause::retire_death_contents(
                    &mut tx,
                    permit,
                    &fence,
                    &node,
                    step,
                    &admitted,
                    None,
                    #[cfg(any(test, feature = "test-support"))]
                    profile.as_mut(),
                )
                .await?;
                #[cfg(any(test, feature = "test-support"))]
                if let Some(profile) = profile.as_mut() {
                    profile.enter(RetirementPhase::Root);
                }
                let committed =
                    apply_retire(&mut tx, permit, step, &admitted, &reservation, tuple).await?;
                #[cfg(any(test, feature = "test-support"))]
                if let Some(profile) = profile.as_mut() {
                    profile.begin_commit(deadline);
                }
                tx.commit(deadline).await?;
                #[cfg(any(test, feature = "test-support"))]
                if let Some(profile) = profile.as_mut() {
                    profile.committed();
                }
                Ok(Ok(DecayRetireOutcome::Committed(committed)))
            })
        })
        .await?
    }

    /// Resolve an unknown outcome. The cause lock waits for any in-flight
    /// attempt, so `None` proves nothing retired this item yet. Never
    /// reacquires owner authority.
    pub async fn reconcile_decay_retire(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        candidate: &mut DecayRetireCandidate,
    ) -> Result<Option<CommittedDecayRetire>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DecayRetireError::AuthorityRejected)?;
        let pass = self
            .charge_decay_retire_work_unit(recovery.clone(), candidate)
            .await?;
        let step = candidate.step;
        let generation = candidate.fence_generation;
        let activity_node = candidate.activity_node.clone();
        pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                if matches!(step.cause, RetireCause::ActivityRetirement(_)) {
                    lock_admission_relations(&mut tx).await?;
                }
                lock_cause(&mut tx, step.item_instance_id).await?;
                if !activity_retirement::replay_current(
                    &mut tx,
                    activity_node.as_ref(),
                    step.cause,
                    generation,
                )
                .await?
                {
                    return Ok(Err(DecayRetireError::AuthorityRejected));
                }
                let Some(row) = load_receipt(&mut tx, step.item_instance_id).await? else {
                    commit_semantic_read(tx, deadline).await?;
                    return Ok(Ok(None));
                };
                let committed = decode_receipt(&row)?;
                if committed.corpse_item_instance_id != step.corpse_item_instance_id
                    || !world_reset_cause::receipt_matches(&row, step.cause)?
                {
                    return Ok(Err(DecayRetireError::ConflictingCause));
                }
                commit_semantic_read(tx, deadline).await?;
                Ok(Ok(Some(committed)))
            })
        })
        .await?
    }

    /// D135 recovery query, run at scope (re)admission and after a corpse
    /// MINT commits: every corpse still live on Ground in this scope (live
    /// `game_item_ground_locations` joined to a `CORPSE_MATERIALIZATION`
    /// receipt, `lifecycle = 1`; never a `Container` row and never a retired
    /// corpse) with its durable deadline, oldest first. A partly drained
    /// corpse appears exactly like a fresh one. Reads only; grants nothing.
    pub async fn read_corpse_decay_schedule(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world_id: WorldId,
        channel_id: ChannelId,
    ) -> Result<CorpseDecaySchedule> {
        self.read_scoped_corpse_decay_schedule(
            authority,
            RuntimeScopeRefV1::channel(world_id, channel_id),
        )
        .await
    }

    /// The same owner recovery query for the exact tagged runtime scope.
    pub async fn read_scoped_corpse_decay_schedule(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        scope: RuntimeScopeRefV1,
    ) -> Result<CorpseDecaySchedule> {
        self.read_corpse_schedule_page(authority, scope, None).await
    }

    /// A receipt replay needs the exact item's custody even in a legacy over-cap scope.
    async fn read_corpse_schedule_page(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        scope: RuntimeScopeRefV1,
        item: Option<[u8; 16]>,
    ) -> Result<CorpseDecaySchedule> {
        use crate::durability::CheckoutOutcome;
        match self
            .checkout_corpse_schedule_page(authority, scope, item)
            .await
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(schedule) => Ok(schedule),
            CheckoutOutcome::Busy(busy) => Err(DurabilityError::HolderBusy(busy).into()),
            CheckoutOutcome::Failed(error) => Err(error),
        }
    }

    pub async fn checkout_corpse_schedule_page(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        scope: RuntimeScopeRefV1,
        item: Option<[u8; 16]>,
    ) -> crate::durability::CheckoutResult<CorpseDecaySchedule, DecayRetireError> {
        use crate::durability::{CheckoutOutcome, CheckoutResult};
        let Ok(recovery) = authority.record_for(self) else {
            return CheckoutResult::from_outcome(CheckoutOutcome::Failed(
                DecayRetireError::AuthorityRejected,
            ));
        };
        // One attempt: the caller keeps its schedule and asks again when it is refused.
        let result = self
            .run_look_once(recovery, move |tx| {
                Box::pin(async move {
                    let database_now_unix_ms: i64 = sqlx::query_scalar(
                        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
                    )
                    .fetch_one(&mut **tx)
                    .await?;
                    // Every kind of corpse has room on the page, so it is complete.
                    let bound = super::super::item_mint::COMBAT01_CORPSES_PER_SCOPE_MAX
                        + super::super::item_mint::PERMANENT_REMAINS_MAX
                        + super::super::item_mint::KOSHEI_REMAINS_HEADROOM
                        + PLAYER_CORPSES_ON_PAGE;
                    // Corpses of one kind last equally long, so the deadline is asked once for
                    // each kind and not for thousands of bodies: the kind is everything that
                    // `game_corpse_retirement_deadline` looks at but the time of the MINT. Only
                    // the body of a player has a deadline by its own content.
                    let rows = sqlx::query(
                        "WITH live AS MATERIALIZED ( \
                           SELECT g.item_instance_id AS item, g.corpse_ref, g.spatial_position, \
                                  r.materialized_at, r.loot_table_family AS family, \
                                  r.loot_table_production_key AS source, r.ordinary_corpse_policy AS policy, \
                                  r.loot_table_family IS NOT DISTINCT FROM 'PlayerDeath' AS player, \
                                  i.definition_family, i.definition_production_key, i.definition_revision_ref, \
                                  EXISTS (SELECT 1 FROM game_spell_field_temporal_schedules s \
                                           WHERE s.item_instance_id=r.item_instance_id \
                                             AND s.source_transaction_id=r.transaction_id \
                                             AND s.source_ordinal=0 AND s.source_stage=1) AS staged \
                             FROM game_item_ground_locations g \
                             JOIN game_item_mint_receipts r ON r.item_instance_id = g.item_instance_id \
                             JOIN game_item_instances i ON i.item_instance_id = g.item_instance_id \
                            WHERE g.world_id = encode($1,'hex')::uuid \
                              AND g.channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid \
                              AND g.scope_kind = $5 AND g.instance_id IS NOT DISTINCT FROM encode($6,'hex')::uuid \
                              AND r.loot_purpose_key = $3 AND r.draw_ordinal = 0 \
                              AND i.lifecycle = 1 AND r.transaction_id=i.minted_transaction_id \
                              AND ($7::bytea IS NULL OR g.item_instance_id=encode($7,'hex')::uuid) \
                         ), kinds AS MATERIALIZED ( \
                           SELECT live.*, dense_rank() OVER (ORDER BY family, source, policy, staged) AS kind, \
                                  row_number() OVER (PARTITION BY family, source, policy, staged) AS nth \
                             FROM live \
                         ), lifetimes AS MATERIALIZED ( \
                           SELECT kind, game_corpse_retirement_deadline(item)-materialized_at AS lasts \
                             FROM kinds WHERE nth = 1 AND NOT player \
                         ) \
                         SELECT item::text AS item_instance_id, materialized_at, \
                                CASE WHEN player THEN game_corpse_retirement_deadline(item) \
                                     ELSE materialized_at+lasts END AS deadline, \
                                definition_family, definition_production_key, definition_revision_ref, \
                                CASE WHEN source=$8 THEN \
                                  (definition_production_key<>$8 OR EXISTS ( \
                                    SELECT 1 FROM game_spell_field_temporal_schedules s \
                                    WHERE s.item_instance_id=item AND s.source_stage=1 AND s.source_ordinal=0 \
                                      AND s.expires_at_unix_ms<=floor(extract(epoch FROM statement_timestamp())*1000)::bigint)) \
                                  AND NOT EXISTS (SELECT 1 FROM game_quest_corpse_samples sample WHERE sample.corpse_item=item) \
                                ELSE false END AS unsealed_visit, \
                                NOT player AND definition_production_key<>'oteryn:item.tibia.i4378' \
                                  AND NOT (source='oteryn:item.tibia.i7535' \
                                           AND definition_production_key='oteryn:item.tibia.i7540') AS counted, \
                                CASE WHEN game_item_loop_drop_ref(corpse_ref) \
                                     THEN game_item_loop_native_corpse_source(item) ELSE false END AS native_corpse_custody, \
                                CASE WHEN game_item_loop_drop_ref(corpse_ref) THEN spatial_position END AS loop_ground_spatial_position \
                           FROM kinds LEFT JOIN lifetimes USING (kind) \
                          ORDER BY deadline NULLS LAST, materialized_at, item \
                          LIMIT $4",
                    )
                    .bind(scope.world_id().as_bytes().as_slice())
                    .bind(scope.channel_id().map(|id| id.as_bytes().to_vec()))
                    .bind(CORPSE_MATERIALIZATION_PURPOSE_KEY)
                    .bind(bound + 1)
                    .bind(scope_kind(scope))
                    .bind(scope.instance_id().map(|id| id.to_vec()))
                    .bind(item.map(|id| id.to_vec()))
                    .bind(oteryn_gameplay_content::content::visit_spawn::REMAINS)
                    // Decoded before they are collected: a raw row keeps its share of the root's
                    // wire budget.
                    .map(|row| -> std::result::Result<_, DurabilityError> {
                        let corpse = CorpseDecayDeadline {
                            unsealed_visit: row.try_get("unsealed_visit")?,
                            corpse_item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
                            definition: super::super::item_mint::TypedDefinitionRef {
                                family: row.try_get("definition_family")?,
                                production_key: row.try_get("definition_production_key")?,
                                revision_ref: row.try_get("definition_revision_ref")?,
                            },
                            materialized_at_unix_ms: row.try_get("materialized_at")?,
                            decay_at_unix_ms: row.try_get("deadline")?,
                            loop_ground_spatial_position: row.try_get("loop_ground_spatial_position")?,
                            native_corpse_custody: row.try_get("native_corpse_custody")?,
                        };
                        Ok((corpse, row.try_get::<bool, _>("counted")?))
                    })
                    .fetch_all(&mut **tx)
                    .await?;
                    let bound =
                        usize::try_from(bound).map_err(|_| DurabilityError::InvalidStoredState)?;
                    let complete = rows.len() <= bound;
                    let (mut corpses, mut counted) = (Vec::with_capacity(rows.len()), 0);
                    for row in rows.into_iter().take(bound) {
                        let (corpse, has_a_place) = row?;
                        counted += usize::from(has_a_place);
                        corpses.push(corpse);
                    }
                    corpses.sort_by_key(|row| (row.materialized_at_unix_ms, row.corpse_item_instance_id));
                    Ok(Ok(CorpseDecaySchedule {
                        database_now_unix_ms,
                        complete,
                        counted,
                        corpses,
                    }))
                })
            })
            .await;
        CheckoutResult::from_outcome(match CheckoutResult::classify(result).checkout_outcome() {
            CheckoutOutcome::Acquired(Ok(schedule)) => CheckoutOutcome::Acquired(schedule),
            CheckoutOutcome::Acquired(Err(error)) => CheckoutOutcome::Failed(error),
            CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => CheckoutOutcome::Failed(error.into()),
        })
    }

    /// Drain one decayed corpse from durable state alone: one step per entry
    /// still live below it (contents before their containers, each with its
    /// own freeze and commit), then the corpse's own step. An entry that is no longer in the
    /// corpse by the time its step runs (picked up) is skipped, never retired.
    /// Resuming after a partial drain simply finds fewer live entries.
    pub async fn retire_decayed_corpse(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CorpseDecayFence,
        corpse_item_instance_id: [u8; 16],
    ) -> Result<CorpseDecayReport> {
        check_uuid_v7(&corpse_item_instance_id)?;
        permit.check_scope(fence.runtime_scope)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DecayRetireError::AuthorityRejected)?;
        let live_entries = self
            .issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let bound = oteryn_gameplay_items::loot_plan::COMBAT01_LOOT_PLAN_ITEMS_MAX;
                    let rows = sqlx::query(
                        "SELECT item::text AS item_instance_id
                         FROM game_corpse_loot_postorder(encode($1,'hex')::uuid,$2)
                         ORDER BY visit_ordinal",
                    )
                    .bind(corpse_item_instance_id.as_slice())
                    .bind(
                        i32::try_from(bound + 1)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                    )
                    .fetch_all(&mut *tx)
                    .await?;
                    if rows.len() > bound {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let entries = rows
                        .iter()
                        .map(|row| uuid_text(row.try_get("item_instance_id")?))
                        .collect::<std::result::Result<Vec<_>, DurabilityError>>()?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok::<_, DecayRetireError>(entries))
                })
            })
            .await??;
        let mut entries = Vec::with_capacity(live_entries.len());
        for item in live_entries {
            let step = DecayRetireStep::entry(corpse_item_instance_id, item);
            match self.retire_step(permit, authority, node, fence, step).await {
                Ok(committed) => entries.push(committed),
                Err(DecayRetireError::Refused(DecayRetireRefusal::NotInCorpse)) => {}
                Err(error) => return Err(error),
            }
        }
        let corpse = self
            .retire_step(
                permit,
                authority,
                node,
                fence,
                DecayRetireStep::corpse(corpse_item_instance_id),
            )
            .await?;
        Ok(CorpseDecayReport { entries, corpse })
    }

    pub(super) async fn retire_step(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CorpseDecayFence,
        step: DecayRetireStep,
    ) -> Result<CommittedDecayRetire> {
        let mut candidate = self
            .freeze_decay_retire(authority, node, fence, step)
            .await?;
        Ok(self
            .commit_decay_retire(permit, authority, node, fence, &mut candidate)
            .await?
            .into_committed())
    }
}

/// Open the transaction of a retirement: the audit fence, the recovery fence, then the admission
/// relations.
pub(super) async fn open_retirement<'a>(
    holder: &'a mut sqlx::pool::PoolConnection<sqlx::Postgres>,
    deadline: tokio::time::Instant,
    recovery: &CharacterRecoveryFenceV1,
) -> std::result::Result<mint_audit::Type2Transaction<'a>, DurabilityError> {
    let mut tx = begin_type2_transaction(holder, deadline).await?;
    assert_recovery_fence(&mut tx, recovery).await?;
    lock_admission_relations(&mut tx).await?;
    Ok(tx)
}

/// Reserve the logical transaction of an admitted step with new identities.
pub(super) async fn reserve(
    tx: &mut mint_audit::Type2Transaction<'_>,
    node: &NodeIncarnationProof,
    fence: &CorpseDecayFence,
    step: DecayRetireStep,
    admitted: &Admitted,
) -> Pass<(Reservation, SelectedType2Tuple)> {
    let row = sqlx::query(
        "SELECT game_character_uuid_v7()::text AS transaction_id, \
                game_character_uuid_v7()::text AS event_id",
    )
    .fetch_one(&mut ***tx)
    .await?;
    let transaction_id = uuid_text(row.try_get("transaction_id")?)?;
    let event_id = uuid_text(row.try_get("event_id")?)?;
    // The trusted timestamp is the admission's own database
    // clock reading, already at or after the deadline.
    let occurred_at_unix_ms = admitted.database_now_unix_ms;
    let tuple = tx.tuple();
    let envelope = match audit::encode_decay_retire_event(
        DecayRetireEventIdentity {
            event_id,
            transaction_id,
            occurred_at_unix_ms,
            server_build_id: SERVER_BUILD_ID,
        },
        decay_message(step, fence, admitted),
        tuple.tuple(),
    ) {
        Ok(envelope) => envelope,
        Err(error) => return Ok(Err(error.into())),
    };
    let fact = node.fact();
    let reservation = Reservation {
        cause: step.cause,
        corpse_item_instance_id: step.corpse_item_instance_id,
        fence_generation: fence.scope_ownership_generation.get(),
        transaction_id,
        event_id,
        occurred_at_unix_ms,
        deadline_unix_ms: admitted.deadline_unix_ms,
        quantity_before: admitted.quantity_before,
        placement_ordinal: admitted.placement_ordinal,
        envelope,
        fence_node_id: *fact.node_id().as_bytes(),
        fence_registration_revision: fact.registration_revision(),
        work_units_used: 0,
    };
    insert_reservation(tx, step, admitted, &reservation, tuple).await?;
    Ok(Ok((reservation, tuple)))
}

/// Whether the frozen event bytes of `reservation` describe exactly the state that admits `step`
/// now. Answers the tuple that its event is written with.
pub(super) fn frozen_step(
    tx: &mint_audit::Type2Transaction<'_>,
    fence: &CorpseDecayFence,
    step: DecayRetireStep,
    admitted: &Admitted,
    reservation: &Reservation,
) -> Pass<SelectedType2Tuple> {
    if admitted.quantity_before != reservation.quantity_before
        || admitted.placement_ordinal != reservation.placement_ordinal
        || admitted.deadline_unix_ms != reservation.deadline_unix_ms
    {
        return Ok(Err(DecayRetireError::ConflictingCandidate));
    }
    let tuple = match tx.frozen_tuple(&reservation.envelope) {
        Ok(tuple) => tuple,
        Err(error) => return Ok(Err(error.into())),
    };
    // Before-state equality must not reinterpret the frozen event
    // using the current process's build identity after a restart.
    let (frozen_event, frozen_retirement) =
        audit::decode_decay_retire_envelope(&reservation.envelope)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
    if frozen_retirement != decay_message(step, fence, admitted)
        || frozen_event.event_id != reservation.event_id
        || frozen_event.occurred_at_unix_ms != reservation.occurred_at_unix_ms
        || frozen_event
            .transaction_event
            .as_ref()
            .is_none_or(|reference| reference.transaction_id != reservation.transaction_id)
    {
        return Ok(Err(DecayRetireError::ConflictingCandidate));
    }
    Ok(Ok(tuple))
}

pub(super) async fn insert_reservation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    step: DecayRetireStep,
    admitted: &Admitted,
    reservation: &Reservation,
    tuple: SelectedType2Tuple,
) -> std::result::Result<(), DurabilityError> {
    sqlx::query(
        "INSERT INTO game_item_decay_retire_reservations(item_instance_id, \
           fence_scope_ownership_generation, corpse_item_instance_id, world_id, channel_id, \
           transaction_id, event_id, quantity_before, placement_ordinal, deadline, occurred_at, \
           envelope, fence_holder_node_id, fence_holder_registration_revision, \
           work_units_used, reserved_at, type2_schema_revision, cause_kind, reset_epoch, retirement_binding, target_digest, ground_root_item_instance_id, scope_kind, instance_id, activity_handoff_id, activity_ownership_generation) \
         VALUES (encode($1,'hex')::uuid, $2::text::numeric(20,0), CASE WHEN $16='CORPSE_DECAY' THEN encode($3,'hex')::uuid END, \
           encode($4,'hex')::uuid, encode($5,'hex')::uuid, encode($6,'hex')::uuid, \
           encode($7,'hex')::uuid, $8, $9::text::numeric(20,0), CASE WHEN $16='CORPSE_DECAY' THEN $10 ELSE NULL END, $11, $12, \
           encode($13,'hex')::uuid, $14::text::numeric(20,0), 0, \
           floor(extract(epoch FROM statement_timestamp())*1000)::bigint, $15, $16, $17::text::numeric, $18, $19, CASE WHEN $16<>'CORPSE_DECAY' THEN encode($3,'hex')::uuid END, $20, encode($21,'hex')::uuid, encode($22,'hex')::uuid, $23::text::numeric)",
    )
    .bind(step.item_instance_id.as_slice())
    .bind(reservation.fence_generation.to_string())
    .bind(step.corpse_item_instance_id.as_slice())
    .bind(admitted.world_id.as_slice())
    .bind(admitted.runtime_scope.channel_id().map(|id| id.as_bytes().to_vec()))
    .bind(reservation.transaction_id.as_slice())
    .bind(reservation.event_id.as_slice())
    .bind(i64::from(reservation.quantity_before))
    .bind(
        reservation
            .placement_ordinal
            .map(|ordinal| ordinal.to_string()),
    )
    .bind(reservation.deadline_unix_ms)
    .bind(reservation.occurred_at_unix_ms)
    .bind(reservation.envelope.as_slice())
    .bind(reservation.fence_node_id.as_slice())
    .bind(reservation.fence_registration_revision.to_string())
    .bind(i16::try_from(tuple.schema_revision()).map_err(|_| DurabilityError::InvalidStoredState)?)
    .bind(reservation.cause.tag())
    .bind(reservation.cause.epoch())
    .bind(reservation.cause.binding())
    .bind(reservation.cause.target())
    .bind(scope_kind(admitted.runtime_scope))
    .bind(admitted.runtime_scope.instance_id().map(|id| id.to_vec()))
    .bind(reservation.cause.handoff_id().map(|id| id.to_vec()))
    .bind(reservation.cause.activity_generation().map(|generation| generation.to_string()))
    .execute(&mut **tx)
    .await?;
    Ok(())
}
