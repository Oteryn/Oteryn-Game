//! I10a: fill, pour or empty carried fluid containers (migration 0560).
//!
//! Crystal (201189f8) `data/scripts/actions/items/fluids.lua` keeps a container's content in the
//! item's sub-type and changes it in place: drinking sets it to 0, and using a filled container
//! on an empty one moves the fluid (`fluids.lua:39-48`). Here the sub-type is a
//! `game_item_fluid_states` row (none = empty) changed only with one
//! `game_item_fluid_transitions` record per changed container and CommandRef, under the holder's
//! current item fence and with each container's backpack path locked as an item use locks it.
use super::*;
use crate::durability::command_replay::encode_receipt_fence;
use crate::durability::field_removal::GROUND_FIELDS;

/// One container's planned change from its current sub-type `fluid_before` (0 = empty) to
/// `fluid_after`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFluidChange {
    pub item_instance_id: [u8; 16],
    pub definition: TypedDefinitionRef,
    pub fluid_before: u8,
    pub fluid_after: u8,
}

/// One fluid command: the drunk container alone, or a pour from one container into another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFluidRequest {
    pub command_id: u64,
    pub transaction_id: [u8; 16],
    pub change: ItemFluidChange,
    pub other: Option<ItemFluidChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemFluidOutcome {
    Written,
    /// The CommandRef already committed this request; nothing more is written.
    AlreadyCommitted,
}

/// Pools one Channel tick may move to their next stage or remove (migration 5225).
const SPLASH_DECAY_BATCH: i64 = 64;

/// Whether a pool of the Channel is overdue that no closed account holds.
const SPLASH_OVERDUE: &str = "SELECT EXISTS(SELECT 1 FROM game_item_fluid_splashes AS pool
    WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
      AND expires_at<=statement_timestamp()
      AND NOT EXISTS(SELECT 1 FROM (
        SELECT s.character_id FROM game_item_container_slots s
         WHERE s.item_instance_id=pool.item_instance_id
        UNION ALL SELECT e.character_id FROM game_item_container_entries e
         WHERE e.item_instance_id=pool.item_instance_id
        UNION ALL SELECT q.character_id FROM game_character_equipment_slots q
         WHERE q.item_instance_id=pool.item_instance_id
        UNION ALL SELECT d.character_id FROM game_item_character_depot_locations d
         WHERE d.item_instance_id=pool.item_instance_id
        UNION ALL SELECT i.character_id FROM game_item_character_inbox_locations i
         WHERE i.item_instance_id=pool.item_instance_id
      ) holder WHERE game_account_closure_detached(holder.character_id)))";

/// A donor splash (Crystal `fluids.lua:66-81`) placed on the selected map tile. It starts as
/// item 2886 for 45 seconds; `expire_item_fluid_splashes` owns the later stages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFluidSplash {
    pub placement: Vec<u8>,
    pub fluid_subtype: u8,
    pub splash_item_id: u32,
    pub lifetime_millis: u64,
}

/// A non-expired splash projected into the map-object view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveItemFluidSplash {
    pub placement: Vec<u8>,
    pub fluid_subtype: u8,
    pub splash_item_id: u32,
}

impl ItemFluidChange {
    fn valid(&self) -> bool {
        check_uuid_v7(&self.item_instance_id).is_ok()
            && valid_definition(&self.definition)
            && self.fluid_before != self.fluid_after
    }
}

impl ItemFluidRequest {
    pub(super) fn changes(&self) -> impl Iterator<Item = &ItemFluidChange> {
        std::iter::once(&self.change).chain(&self.other)
    }

    pub(super) fn validate(&self) -> Result<()> {
        // A pour moves the whole fluid: one side empties, the other takes its sub-type.
        let pour = match &self.other {
            None => true,
            Some(other) => {
                other.item_instance_id != self.change.item_instance_id
                    && other.fluid_before == self.change.fluid_after
                    && other.fluid_after == self.change.fluid_before
                    && (self.change.fluid_before == 0 || self.change.fluid_after == 0)
            }
        };
        if self.command_id == 0
            || check_uuid_v7(&self.transaction_id).is_err()
            || !pour
            || !self.changes().all(ItemFluidChange::valid)
        {
            return Err(ItemUseError::InvalidInput);
        }
        Ok(())
    }
}

impl DurabilityRoot {
    /// Reconcile a fluid change from its original transaction and exact container transitions.
    pub async fn read_item_fluid_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        wire: Vec<u8>,
    ) -> Result<bool> {
        request.validate()?;
        read_fenced_use(self, authority, None, fence, move |connection| {
            Box::pin(
                async move { Ok(replay(connection, &fence, &request, &wire).await?.is_some()) },
            )
        })
        .await
    }

    /// Poison drinks use the Character's current hometown to select the Dawnport schedule.
    pub async fn read_poison_drink_home_town(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<u32>> {
        read_fenced_use(self, authority, Some(node), fence, move |connection| {
            Box::pin(async move {
                let town = sqlx::query_scalar::<_, i32>(
                    "SELECT town_id FROM game_character_home_towns \
                      WHERE character_id = encode($1, 'hex')::uuid",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .fetch_optional(connection)
                .await?;
                town.map(u32::try_from)
                    .transpose()
                    .map_err(|_| DurabilityError::InvalidStoredState.into())
            })
        })
        .await
    }

    /// Map/object-view read of the active splash objects for this Channel.
    pub async fn refresh_item_fluid_splashes(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: [u8; 16],
        channel: [u8; 16],
    ) -> Result<Vec<ActiveItemFluidSplash>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let rows = sqlx::query("SELECT placement,fluid_subtype,splash_item_id FROM game_item_fluid_splashes WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND expires_at>clock_timestamp() ORDER BY placement,transaction_id LIMIT 256")
                        .bind(world.as_slice()).bind(channel.as_slice()).fetch_all(&mut **tx).await?;
                    let mut active = Vec::with_capacity(rows.len());
                    for row in rows {
                        active.push(ActiveItemFluidSplash {
                            placement: row.try_get("placement")?,
                            fluid_subtype: u8::try_from(row.try_get::<i16, _>("fluid_subtype")?).map_err(|_| DurabilityError::InvalidStoredState)?,
                            splash_item_id: u32::try_from(row.try_get::<i32, _>("splash_item_id")?).map_err(|_| DurabilityError::InvalidStoredState)?,
                        });
                    }
                    tx.commit(deadline).await?;
                    Ok(Ok(active))
                })
            })
            .await?
    }

    /// Periodic Channel tick owner for donor splash expiry. Reads never perform this mutation:
    /// an invalid or out-of-range USE_WITH therefore cannot change durable map state.
    ///
    /// The import's `items.xml:6170-6181` decays 2886 (45 s) to 2887 (45 s) to 2888 (600 s) to
    /// nothing. Each stage starts when the one before it ended, not when this tick runs, so
    /// after a pause or a restart a pool goes to the stage it would have now, or is removed.
    /// One tick takes at most `SPLASH_DECAY_BATCH` overdue pools, the oldest first. The custody
    /// guard raises for a pool whose container a closed account holds, so such a pool waits
    /// (hidden from reads) and does not stop the others. Returns how many pools changed stage or
    /// were removed.
    pub async fn expire_item_fluid_splashes(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: [u8; 16],
        channel: [u8; 16],
    ) -> Result<u64> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        // A player's own second asks this. Without an overdue pool, which is nearly always, it
        // must not wait for the write connection.
        let is_overdue: bool = self
            .run_look_in_turn(recovery.clone(), move |tx| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar(SPLASH_OVERDUE)
                        .bind(world.as_slice())
                        .bind(channel.as_slice())
                        .fetch_one(&mut **tx)
                        .await?)
                })
            })
            .await?;
        if !is_overdue {
            return Ok(0);
        }
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let changed: i64 = sqlx::query_scalar(
                        "WITH due AS (
                           SELECT transaction_id,splash_item_id,expires_at AS ended,
                                  statement_timestamp()-expires_at AS overdue
                             FROM game_item_fluid_splashes AS pool
                            WHERE world_id=encode($1,'hex')::uuid
                              AND channel_id=encode($2,'hex')::uuid
                              AND expires_at<=statement_timestamp()
                              AND NOT EXISTS(SELECT 1 FROM (
                                SELECT s.character_id FROM game_item_container_slots s
                                 WHERE s.item_instance_id=pool.item_instance_id
                                UNION ALL SELECT e.character_id FROM game_item_container_entries e
                                 WHERE e.item_instance_id=pool.item_instance_id
                                UNION ALL SELECT q.character_id FROM game_character_equipment_slots q
                                 WHERE q.item_instance_id=pool.item_instance_id
                                UNION ALL SELECT d.character_id FROM game_item_character_depot_locations d
                                 WHERE d.item_instance_id=pool.item_instance_id
                                UNION ALL SELECT i.character_id FROM game_item_character_inbox_locations i
                                 WHERE i.item_instance_id=pool.item_instance_id
                              ) holder WHERE game_account_closure_detached(holder.character_id))
                            ORDER BY expires_at,transaction_id LIMIT $3
                              FOR UPDATE OF pool SKIP LOCKED
                         ), next AS (
                           SELECT due.transaction_id,stage.item,due.ended+stage.delay AS starts,
                                  stage.lasts
                             FROM due JOIN (VALUES
                               (2886,2887,interval '0 seconds',interval '45 seconds'),
                               (2886,2888,interval '45 seconds',interval '600 seconds'),
                               (2887,2888,interval '0 seconds',interval '600 seconds')
                             ) AS stage(source,item,delay,lasts)
                               ON stage.source=due.splash_item_id AND due.overdue>=stage.delay
                              AND due.overdue<stage.delay+stage.lasts
                         ), advanced AS (
                           UPDATE game_item_fluid_splashes AS pool
                              SET splash_item_id=next.item,created_at=next.starts,
                                  expires_at=next.starts+next.lasts
                             FROM next WHERE pool.transaction_id=next.transaction_id
                           RETURNING 1
                         ), gone AS (
                           DELETE FROM game_item_fluid_splashes AS pool USING due
                            WHERE pool.transaction_id=due.transaction_id AND NOT EXISTS(
                              SELECT 1 FROM next WHERE next.transaction_id=due.transaction_id)
                           RETURNING 1
                         )
                         SELECT (SELECT count(*) FROM advanced)+(SELECT count(*) FROM gone)",
                    )
                    .bind(world.as_slice())
                    .bind(channel.as_slice())
                    .bind(SPLASH_DECAY_BATCH)
                    .fetch_one(&mut **tx)
                    .await?;
                    let changed =
                        u64::try_from(changed).map_err(|_| DurabilityError::InvalidStoredState)?;
                    tx.commit(deadline).await?;
                    Ok(Ok(changed))
                })
            })
            .await?
    }

    /// Commit one fluid command on containers in the holder's backpack tree. Each container must
    /// be live, of the planned definition, a single item, and hold its `fluid_before`; anything
    /// else is `StaleState` with nothing written.
    pub async fn commit_item_fluid(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
    ) -> Result<ItemFluidOutcome> {
        self.commit_item_fluid_at(authority, node, fence, request, None)
            .await
    }

    pub async fn commit_item_fluid_at(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        splash: Option<ItemFluidSplash>,
    ) -> Result<ItemFluidOutcome> {
        self.commit_item_fluid_with_wire(authority, node, fence, request, splash, Vec::new())
            .await
    }

    pub async fn commit_item_fluid_with_wire(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        splash: Option<ItemFluidSplash>,
        wire: Vec<u8>,
    ) -> Result<ItemFluidOutcome> {
        request.validate()?;
        if splash.as_ref().is_some_and(|s| {
            s.placement.is_empty()
                || s.fluid_subtype == 0
                || s.splash_item_id != GROUND_FIELDS.splash_id
                || s.lifetime_millis != GROUND_FIELDS.splash_ms
        }) {
            return Err(ItemUseError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    match assert_item_only_fence(&mut tx, &fence, &node).await? {
                        Ok(_) => {}
                        Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                        Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                    }
                    match write_fluid(&mut tx, &fence, &request, splash.as_ref(), &wire).await {
                        Ok(outcome) => {
                            tx.commit(deadline).await?;
                            Ok(Ok(outcome))
                        }
                        Err(ItemUseError::Unavailable(error)) => Err(error),
                        Err(error) => Ok(Err(error)),
                    }
                })
            })
            .await?
    }
}

/// The recorded transitions of this CommandRef or TransactionId as (transaction, item, before,
/// after); the request replays only when they are exactly its own.
async fn replay(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    request: &ItemFluidRequest,
    wire: &[u8],
) -> Result<Option<ItemFluidOutcome>> {
    let rows = sqlx::query(
        "SELECT transaction_id::text AS transaction_id, character_id::text AS character_id, \
                item_instance_id::text AS item_instance_id, fluid_before, fluid_after, \
                wire_intent, original_fence, \
                (game_session_id = encode($1,'hex')::uuid \
                 AND command_id = $2::text::numeric(20,0)) AS same_command \
           FROM game_item_fluid_transitions \
          WHERE (game_session_id = encode($1,'hex')::uuid \
                 AND command_id = $2::text::numeric(20,0)) \
             OR transaction_id = encode($3,'hex')::uuid \
          ORDER BY game_item_fluid_transitions.item_instance_id",
    )
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(request.command_id.to_string())
    .bind(request.transaction_id.as_slice())
    .fetch_all(&mut *connection)
    .await?;
    if rows.is_empty() {
        return Ok(None);
    }
    let original_fence = encode_receipt_fence(*fence);
    let mut recorded = Vec::with_capacity(rows.len());
    for row in &rows {
        if !row.try_get::<bool, _>("same_command")?
            || uuid_text(&row.try_get::<String, _>("transaction_id")?)? != request.transaction_id
            || uuid_text(&row.try_get::<String, _>("character_id")?)?
                != *fence.character_id.as_bytes()
            || row.try_get::<Option<&[u8]>, _>("wire_intent")? != Some(wire)
            || row.try_get::<Option<&[u8]>, _>("original_fence")? != Some(original_fence.as_slice())
        {
            return Err(ItemUseError::ConflictingCommand);
        }
        recorded.push((
            uuid_text(&row.try_get::<String, _>("item_instance_id")?)?,
            row.try_get::<i16, _>("fluid_before")?,
            row.try_get::<i16, _>("fluid_after")?,
        ));
    }
    let mut planned: Vec<_> = request
        .changes()
        .map(|change| {
            (
                change.item_instance_id,
                i16::from(change.fluid_before),
                i16::from(change.fluid_after),
            )
        })
        .collect();
    planned.sort_unstable();
    if recorded == planned {
        Ok(Some(ItemFluidOutcome::AlreadyCommitted))
    } else {
        Err(ItemUseError::ConflictingCommand)
    }
}

pub(super) async fn write_fluid(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    request: &ItemFluidRequest,
    splash: Option<&ItemFluidSplash>,
    wire: &[u8],
) -> Result<ItemFluidOutcome> {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Err(ItemUseError::AuthorityRejected);
    };
    let holder = *fence.character_id.as_bytes();
    let world = *world_id.as_bytes();
    if let Some(outcome) = replay(connection, fence, request, wire).await? {
        return Ok(outcome);
    }
    let backpack = sqlx::query_scalar::<_, String>(
        "SELECT item_instance_id::text FROM game_item_container_slots \
          WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(holder.as_slice())
    .fetch_optional(&mut *connection)
    .await?
    .map(|id| uuid_text(&id))
    .transpose()?
    .ok_or(ItemUseError::StaleState)?;
    // Both containers and their ancestry are locked in one UUID-ordered pass.
    carried_source::lock_carried_path(
        connection,
        &holder,
        &backpack,
        &world,
        &request.change.item_instance_id,
        request.other.as_ref().map(|other| other.item_instance_id),
        None,
    )
    .await?;
    for change in request.changes() {
        let current = sqlx::query(
            "SELECT i.definition_family, i.definition_production_key, \
                    i.definition_revision_ref, i.quantity, \
                    (SELECT f.fluid_subtype FROM game_item_fluid_states f \
                      WHERE f.item_instance_id = i.item_instance_id FOR UPDATE) AS fluid \
               FROM game_item_instances i \
              WHERE i.item_instance_id = encode($1,'hex')::uuid AND i.lifecycle = 1",
        )
        .bind(change.item_instance_id.as_slice())
        .fetch_optional(&mut *connection)
        .await?
        .ok_or(ItemUseError::StaleState)?;
        let definition = TypedDefinitionRef {
            family: current.try_get("definition_family")?,
            production_key: current.try_get("definition_production_key")?,
            revision_ref: current.try_get("definition_revision_ref")?,
        };
        let fluid = current.try_get::<Option<i16>, _>("fluid")?.unwrap_or(0);
        if definition != change.definition
            || current.try_get::<i64, _>("quantity")? != 1
            || fluid != i16::from(change.fluid_before)
        {
            return Err(ItemUseError::StaleState);
        }
    }
    for change in request.changes() {
        write_change(
            connection,
            fence,
            (request.command_id, request.transaction_id),
            (
                change.item_instance_id,
                change.fluid_before,
                change.fluid_after,
            ),
            Some(wire),
        )
        .await?;
    }
    if let Some(splash) = splash {
        sqlx::query(
            "WITH moment AS (SELECT clock_timestamp() AS at) \
             INSERT INTO game_item_fluid_splashes(transaction_id,item_instance_id,world_id,channel_id,placement,\
             fluid_subtype,splash_item_id,created_at,expires_at) SELECT encode($1,'hex')::uuid,\
             encode($8,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6,at,\
             at+$7 * interval '1 second' FROM moment",
        )
        .bind(request.transaction_id.as_slice())
        .bind(world.as_slice())
        .bind(channel_id.as_bytes().as_slice())
        .bind(&splash.placement)
        .bind(i16::from(splash.fluid_subtype))
        .bind(i32::try_from(splash.splash_item_id).map_err(|_| ItemUseError::InvalidInput)?)
        .bind(i32::try_from(splash.lifetime_millis / 1_000).map_err(|_| ItemUseError::InvalidInput)?)
        .bind(request.change.item_instance_id.as_slice())
        .execute(&mut *connection)
        .await?;
    }
    Ok(ItemFluidOutcome::Written)
}

/// Empty an exact vessel whose carried custody the enclosing Quest writer has locked.
pub(in crate::durability) async fn empty_for_quest(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    command_id: u64,
    transaction_id: [u8; 16],
    item: [u8; 16],
    subtype: u8,
) -> Result<bool> {
    let current: Option<i16> = sqlx::query_scalar(
        "SELECT fluid_subtype FROM game_item_fluid_states
         WHERE item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
         FOR UPDATE",
    )
    .bind(item.as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .fetch_optional(&mut *connection)
    .await?;
    if current != Some(i16::from(subtype)) {
        return Ok(false);
    }
    write_change(
        connection,
        fence,
        (command_id, transaction_id),
        (item, subtype, 0),
        None,
    )
    .await?;
    Ok(true)
}

async fn write_change(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    (command_id, transaction_id): (u64, [u8; 16]),
    (item, before, after): ([u8; 16], u8, u8),
    // A quest-owned pour has its own receipt and binds no consumable wire.
    wire: Option<&[u8]>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO game_item_fluid_transitions(transaction_id, game_session_id, command_id, \
           character_id, item_instance_id, fluid_before, fluid_after, wire_intent, original_fence) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric(20,0), \
                 encode($4,'hex')::uuid, encode($5,'hex')::uuid, $6, $7, $8, $9)",
    )
    .bind(transaction_id.as_slice())
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(command_id.to_string())
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(item.as_slice())
    .bind(i16::from(before))
    .bind(i16::from(after))
    .bind(wire)
    .bind(wire.map(|_| encode_receipt_fence(*fence)))
    .execute(&mut *connection)
    .await?;
    let write = match (before, after) {
        (_, 0) => sqlx::query(
            "DELETE FROM game_item_fluid_states WHERE item_instance_id = encode($1,'hex')::uuid",
        )
        .bind(item.as_slice()),
        (0, after) => sqlx::query(
            "INSERT INTO game_item_fluid_states(item_instance_id, world_id, fluid_subtype, \
               last_transaction_id) \
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3, encode($4,'hex')::uuid)",
        )
        .bind(item.as_slice())
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(i16::from(after))
        .bind(transaction_id.as_slice()),
        (_, after) => sqlx::query(
            "UPDATE game_item_fluid_states SET fluid_subtype = $3, \
               last_transaction_id = encode($4,'hex')::uuid \
             WHERE item_instance_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid",
        )
        .bind(item.as_slice())
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(i16::from(after))
        .bind(transaction_id.as_slice()),
    };
    if write.execute(&mut *connection).await?.rows_affected() != 1 {
        return Err(ItemUseError::StaleState);
    }
    Ok(())
}
