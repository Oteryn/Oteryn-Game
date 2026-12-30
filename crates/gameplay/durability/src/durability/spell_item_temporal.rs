//! Absolute ItemType decay on the existing durable Item owner. Schedules are
//! minted in the original cast transaction, not inferred from current names.
pub(crate) mod event_items;

use super::spell_item_transaction::{
    SpellItemAuthority, SpellItemError, SpellItemScopeAuthority, check_scope_transaction,
    check_transaction,
};
use super::spell_items_abi::{QualifiedItemDefinition, SpellItemTransactionRequest};
use crate::durability::field_removal::GROUND_FIELDS;
use sqlx::{Postgres, Row, Transaction};
use std::time::Duration;

/// No further due item is begun after this. A pass has two seconds for everything, and one that
/// runs out of them keeps nothing: on a slow database a long queue would begin again for ever.
const DUE_TIME: Duration = Duration::from_millis(500);

pub async fn schedule_minted_item_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    definition: &QualifiedItemDefinition,
    item: [u8; 16],
    ordinal: u32,
    occurred_at: i64,
) -> Result<(), SpellItemError> {
    if !definition.decay_chain.is_empty() {
        return schedule_field_chain_in_transaction(
            tx,
            authority,
            request,
            definition,
            item,
            ordinal,
            occurred_at,
        )
        .await;
    }
    let Some(decay) = &definition.decay else {
        return Ok(());
    };
    check_transaction(tx, authority).await?;
    if decay.duration_millis == 0
        || definition.stack_maximum != 1
        || definition.container_capacity.is_some()
        || definition.content_generation_digest != authority.compatible_content_digest()
    {
        return Err(SpellItemError::Rejected(
            "unsupported ItemType decay source",
        ));
    }
    let expires = occurred_at
        .checked_add(i64::from(decay.duration_millis))
        .ok_or(SpellItemError::Rejected("ItemType deadline overflow"))?;
    sqlx::query("INSERT INTO game_spell_item_temporal_schedules(item_instance_id,source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms,definition_family,definition_production_key,definition_revision,target_family,target_production_key,target_revision,content_digest) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(item.as_slice()).bind(request.transaction_id.as_slice()).bind(i32::try_from(ordinal).map_err(|_|SpellItemError::Rejected("ItemType source ordinal"))?)
        .bind(i64::from(decay.duration_millis)).bind(expires).bind(&definition.definition.family)
        .bind(&definition.definition.production_key).bind(&definition.definition.revision_ref)
        .bind(decay.target.as_ref().map(|t|t.family.as_str())).bind(decay.target.as_ref().map(|t|t.production_key.as_str()))
        .bind(decay.target.as_ref().map(|t|t.revision_ref.as_str())).bind(definition.content_generation_digest.as_slice())
        .execute(&mut **tx).await?;
    Ok(())
}

/// The same absolute-deadline owner also accepts a source-authored action mint.
/// Its schedule is bound by the existing deferred temporal proof to the exact
/// same-XID consume/transform receipt and output, never to a fabricated cast.
pub(super) async fn schedule_action_item_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    transaction: &str,
    ordinal: u32,
    output: &serde_json::Value,
    content_digest: [u8; 32],
    occurred_at: i64,
) -> Result<(), super::DurabilityError> {
    use super::DurabilityError;
    let Some(decay) = output.get("decay").filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let duration = decay
        .get("duration_millis")
        .and_then(serde_json::Value::as_u64)
        .filter(|value| (1..=u64::from(u32::MAX)).contains(value))
        .ok_or(DurabilityError::InvalidStoredState)?;
    let duration = i64::try_from(duration).map_err(|_| DurabilityError::InvalidStoredState)?;
    let expires = occurred_at
        .checked_add(duration)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let target = decay
        .get("target")
        .ok_or(DurabilityError::InvalidStoredState)?;
    if output.get("count").and_then(serde_json::Value::as_u64) != Some(1)
        || ordinal == 0
        || content_digest == [0; 32]
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    sqlx::query("INSERT INTO game_spell_item_temporal_schedules(item_instance_id,source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms,definition_family,definition_production_key,definition_revision,target_family,target_production_key,target_revision,content_digest) VALUES(($1->>'item')::uuid,$2::uuid,$3,$4,$5,'Item',$1->>'key',$1->>'revision',$6->>'family',$6->>'key',$6->>'revision',$7)")
        .bind(output).bind(transaction).bind(i32::try_from(ordinal).map_err(|_| DurabilityError::InvalidStoredState)?)
        .bind(duration).bind(expires).bind(target).bind(content_digest.as_slice()).execute(&mut **tx).await?;
    Ok(())
}

/// Whether the deadline of one of `items` has come. It asks nothing about who has the item.
pub(super) async fn is_one_due(
    tx: &mut Transaction<'_, Postgres>,
    items: &[[u8; 16]],
) -> Result<bool, super::DurabilityError> {
    if items.is_empty() {
        return Ok(false);
    }
    let items: Vec<Vec<u8>> = items.iter().map(|item| item.to_vec()).collect();
    Ok(sqlx::query_scalar(
        "WITH held AS ( \
           SELECT i.item_instance_id FROM unnest($1::bytea[]) AS named(item) \
             JOIN game_item_instances i ON i.item_instance_id = encode(named.item,'hex')::uuid \
            WHERE i.lifecycle = 1 \
         ), clock(now_ms) AS (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint) \
         SELECT EXISTS(SELECT 1 FROM held JOIN game_torch_clocks t USING(item_instance_id), clock \
                        WHERE t.deadline_ms <= clock.now_ms) \
             OR EXISTS(SELECT 1 FROM held JOIN game_spell_item_temporal_schedules p \
                         USING(item_instance_id), clock \
                        WHERE p.expires_at_unix_ms <= clock.now_ms \
                          AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_receipts done \
                                          WHERE done.item_instance_id = held.item_instance_id))",
    )
    .bind(&items)
    .fetch_one(&mut **tx)
    .await?)
}

/// How many items one pass changed, and how many of them a Character may carry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DueItems {
    pub changed: usize,
    pub carried: usize,
    /// The time ended before the due items did.
    pub rest: bool,
}

/// Executes original source deadlines on the one actual Item store. Inventory
/// is eligible only under a currently active Character in this owned Channel;
/// an offline or foreign-scope item keeps its original overdue schedule. A due
/// Temple Teleport Scroll is removed wherever it is, for an online or offline
/// Character (WU26-06, migration 2762's `game_temple_scroll_expire_due`).
pub async fn drain_due_items_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    limit: usize,
) -> Result<DueItems, SpellItemError> {
    if limit > 500 {
        return Err(SpellItemError::Rejected("Item timer batch bound"));
    }
    if limit == 0 {
        return Ok(DueItems::default());
    }
    check_scope_transaction(tx, authority).await?;
    let world = authority.world_bytes();
    let channel = authority.channel_bytes().ok_or(SpellItemError::Rejected(
        "Channel Item timer scope required",
    ))?;
    let rows=sqlx::query(r#"SELECT i.item_instance_id::text,i.state_revision::text,i.quantity,
       p.target_family,p.target_production_key,p.target_revision,g.stack_ordinal,
       e.character_id::text AS bag_character,e.parent_item_instance_id::text AS parent,e.placement_ordinal::text AS ordinal,
       eq.character_id::text AS equipped_character,eq.slot,es.revision::text AS equipment_revision,
       sess.game_session_id::text AS session,sess.character_lease_generation::text AS lease,sess.current_generation::text AS connection,
       game_character_uuid_v7()::text AS transaction_id,game_character_uuid_v7()::text AS event_id
      FROM game_spell_item_temporal_schedules p JOIN game_item_instances i USING(item_instance_id)
      LEFT JOIN game_item_ground_locations g USING(item_instance_id)
      LEFT JOIN LATERAL (
       -- A detached backpack's entries retain the former Character annotation.
       SELECT c.item_instance_id,c.world_id,c.character_id,c.parent_item_instance_id,c.placement_ordinal
        FROM game_item_container_entries c
        JOIN game_item_container_slots current_bag
          ON (current_bag.item_instance_id,current_bag.world_id,current_bag.character_id)
            =(c.parent_item_instance_id,c.world_id,c.character_id)
        WHERE c.item_instance_id=i.item_instance_id
       UNION ALL
       SELECT n.item_instance_id,n.world_id,owner.owner_character,n.parent_item_instance_id,n.placement_ordinal
        FROM game_item_nested_entries n,LATERAL game_item_loop_owner(n.parent_item_instance_id) owner
        WHERE n.item_instance_id=i.item_instance_id AND owner.owner_character IS NOT NULL AND owner.depth BETWEEN 0 AND 7
      ) e ON TRUE
      LEFT JOIN game_item_container_slots bag ON bag.character_id=e.character_id
      LEFT JOIN game_character_equipment_slots eq ON eq.item_instance_id=p.item_instance_id
      LEFT JOIN game_character_equipment_state es ON es.character_id=eq.character_id
      LEFT JOIN game_durability_admission_character_guards cg ON cg.character_id=COALESCE(e.character_id,eq.character_id)
      LEFT JOIN game_durability_reconnect_sessions sess ON sess.game_session_id=cg.holder_game_session_id
      WHERE i.lifecycle=1 AND i.quantity=1 AND i.world_id=encode($1,'hex')::uuid
       AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)=(p.definition_family,p.definition_production_key,p.definition_revision)
       AND p.expires_at_unix_ms<=floor(extract(epoch FROM statement_timestamp())*1000)::bigint
       AND NOT EXISTS (SELECT FROM game_quest_passage_windows w WHERE w.world_id=i.world_id
            AND w.transition_key='charge/'||i.item_instance_id::text
            AND w.expires_ms>extract(epoch FROM statement_timestamp())*1000)
       AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_receipts done WHERE done.item_instance_id=i.item_instance_id)
       AND ((g.world_id=i.world_id AND g.channel_id=encode($2,'hex')::uuid AND (g.runtime_scope_ownership_generation=$3::text::numeric OR game_event_item_timer_ground_current(i.item_instance_id,i.world_id,encode($2,'hex')::uuid,$3::text::numeric,g.stack_ordinal)))
         OR (((e.world_id=i.world_id AND bag.character_id=e.character_id) OR eq.world_id=i.world_id)
          AND cg.eligible AND cg.lease_generation=sess.character_lease_generation AND sess.session_state IN(1,2)
          AND sess.character_id=cg.character_id AND sess.runtime_scope_kind=1 AND sess.runtime_scope_world_id=i.world_id
          AND sess.runtime_scope_channel_id=encode($2,'hex')::uuid AND sess.scope_ownership_generation=$3::text::numeric))
      ORDER BY p.expires_at_unix_ms,i.item_instance_id LIMIT $4 FOR UPDATE OF i,p"#)
        .bind(world.as_slice()).bind(channel.as_slice()).bind(authority.generation().to_string()).bind(i64::try_from(limit).map_err(|_|SpellItemError::Rejected("Item timer batch bound"))?).fetch_all(&mut **tx).await?;
    let (mut changed, mut carried) = (0, 0);
    let mut rest = false;
    let started = tokio::time::Instant::now();
    for row in rows {
        if changed > 0 && started.elapsed() >= DUE_TIME {
            rest = true;
            break;
        }
        let item: String = row.try_get("item_instance_id")?;
        let transaction: String = row.try_get("transaction_id")?;
        let event: String = row.try_get("event_id")?;
        let revision: String = row.try_get("state_revision")?;
        let parent: Option<String> = row.try_get("parent")?;
        let slot: Option<i16> = row.try_get("slot")?;
        let stack: Option<i64> = row.try_get("stack_ordinal")?;
        let kind: i16 = if stack.is_some() {
            1
        } else if parent.is_some() {
            2
        } else if slot.is_some() {
            3
        } else {
            return Err(SpellItemError::Rejected(
                "Item timer has no supported exact custody",
            ));
        };
        let character: Option<String> = if kind == 2 {
            row.try_get("bag_character")?
        } else if kind == 3 {
            row.try_get("equipped_character")?
        } else {
            None
        };
        let session: Option<String> = if kind == 1 {
            None
        } else {
            row.try_get("session")?
        };
        let lease: Option<String> = if kind == 1 {
            None
        } else {
            row.try_get("lease")?
        };
        let connection: Option<String> = if kind == 1 {
            None
        } else {
            row.try_get("connection")?
        };
        let ordinal: Option<String> = row.try_get("ordinal")?;
        let equipment_revision: Option<String> = row.try_get("equipment_revision")?;
        sqlx::query("INSERT INTO game_spell_item_temporal_receipts(transaction_id,event_id,item_instance_id,world_id,channel_id,ownership_generation,state_revision_before,quantity_before,occurred_at_unix_ms,custody_kind,character_id,game_session_id,character_lease_generation,connection_generation,source_parent,source_ordinal,source_slot,equipment_revision_before,source_stack_ordinal) VALUES($1::uuid,$2::uuid,$3::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6::text::numeric,$7::text::numeric,1,floor(extract(epoch FROM statement_timestamp())*1000)::bigint,$8,$9::uuid,$10::uuid,$11::text::numeric,$12::text::numeric,$13::uuid,$14::text::numeric,$15,$16::text::numeric,$17)")
            .bind(&transaction).bind(&event).bind(&item).bind(world.as_slice()).bind(channel.as_slice()).bind(authority.generation().to_string())
            .bind(&revision).bind(kind).bind(&character).bind(&session).bind(&lease).bind(&connection).bind(&parent).bind(&ordinal).bind(slot).bind(&equipment_revision).bind(stack)
            .execute(&mut **tx).await?;
        let target: Option<String> = row.try_get("target_production_key")?;
        let affected = if let Some(target) = target {
            sqlx::query("UPDATE game_item_instances SET definition_production_key=$1,definition_revision_ref=$2,last_transaction_id=$3::uuid WHERE item_instance_id=$4::uuid AND state_revision=$5::text::numeric AND lifecycle=1 AND definition_family='Item'")
                .bind(target).bind(row.try_get::<String,_>("target_revision")?).bind(&transaction).bind(&item).bind(&revision).execute(&mut **tx).await?.rows_affected()
        } else {
            let changed=sqlx::query("UPDATE game_item_instances SET quantity=0,lifecycle=2,last_transaction_id=$1::uuid WHERE item_instance_id=$2::uuid AND state_revision=$3::text::numeric AND lifecycle=1")
                .bind(&transaction).bind(&item).bind(&revision).execute(&mut **tx).await?.rows_affected();
            let removed=match kind {
                1=>sqlx::query("DELETE FROM game_item_ground_locations WHERE item_instance_id=$1::uuid AND stack_ordinal=$2").bind(&item).bind(stack).execute(&mut **tx).await?.rows_affected(),
                2=> {
                    let main = sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=$1::uuid AND parent_item_instance_id=$2::uuid AND placement_ordinal=$3::text::numeric").bind(&item).bind(&parent).bind(&ordinal).execute(&mut **tx).await?.rows_affected();
                    let nested = sqlx::query("DELETE FROM game_item_nested_entries WHERE item_instance_id=$1::uuid AND parent_item_instance_id=$2::uuid AND placement_ordinal=$3::text::numeric").bind(&item).bind(&parent).bind(&ordinal).execute(&mut **tx).await?.rows_affected();
                    main + nested
                },
                _=>sqlx::query("DELETE FROM game_character_equipment_slots WHERE item_instance_id=$1::uuid AND character_id=$2::uuid AND slot=$3").bind(&item).bind(&character).bind(slot).execute(&mut **tx).await?.rows_affected(),
            };
            if removed != 1 {
                return Err(SpellItemError::Rejected("Item timer exact custody removal"));
            }
            changed
        };
        if affected != 1 {
            return Err(SpellItemError::Rejected("Item timer compare-and-change"));
        }
        if kind == 3 {
            let updated=sqlx::query("UPDATE game_character_equipment_state SET revision=revision+1,last_transaction_id=$1::uuid WHERE character_id=$2::uuid AND revision=$3::text::numeric")
                .bind(&transaction).bind(&character).bind(&equipment_revision).execute(&mut **tx).await?;
            if updated.rows_affected() != 1 {
                return Err(SpellItemError::Rejected("Item timer equipment epoch"));
            }
        }
        let envelope:serde_json::Value=sqlx::query_scalar("SELECT jsonb_build_object('receipt',to_jsonb(r),'schedule',to_jsonb(p)) FROM game_spell_item_temporal_receipts r JOIN game_spell_item_temporal_schedules p USING(item_instance_id) WHERE r.transaction_id=$1::uuid")
            .bind(&transaction).fetch_one(&mut **tx).await?;
        let bytes = serde_json::to_vec(&envelope)
            .map_err(|_| SpellItemError::Rejected("Item timer audit encoding"))?;
        sqlx::query("INSERT INTO game_spell_item_temporal_audit(event_id,transaction_id,envelope,envelope_sha256) VALUES($1::uuid,$2::uuid,$3,sha256($3))")
            .bind(&event).bind(&transaction).bind(bytes).execute(&mut **tx).await?;
        changed += 1;
        carried += usize::from(kind != 1);
    }
    // Stored (Inbox, depot) scrolls and scrolls of offline Characters, under no session.
    let scrolls: i32 = sqlx::query_scalar("SELECT game_temple_scroll_expire_due(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4)")
        .bind(world.as_slice()).bind(channel.as_slice()).bind(authority.generation().to_string())
        .bind(i32::try_from(limit - changed).map_err(|_| SpellItemError::Rejected("Item timer batch bound"))?)
        .fetch_one(&mut **tx).await?;
    let scrolls =
        usize::try_from(scrolls).map_err(|_| SpellItemError::Rejected("Item timer batch bound"))?;
    let changed = changed + scrolls;
    let floor =
        super::item_loop_move::floor_transform::drain_due(tx, authority, limit - changed).await?;
    let torches = super::torch_lifecycle::drain_due(tx, authority, limit - changed - floor).await?;
    // The torches that burn on the ground count as well: the pass does not tell them apart.
    Ok(DueItems {
        changed: changed + floor + torches,
        carried: carried + scrolls + torches,
        rest,
    })
}

/// Every stage is frozen by the complete original source Item policy in the
/// same mint transaction. No timer infers a new definition or duration.
pub async fn schedule_field_chain_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    definition: &QualifiedItemDefinition,
    item: [u8; 16],
    ordinal: u32,
    occurred_at: i64,
) -> Result<(), SpellItemError> {
    check_transaction(tx, authority).await?;
    schedule_field_chain_rows_in_transaction(
        tx,
        request.transaction_id,
        definition,
        item,
        ordinal,
        occurred_at,
    )
    .await
}
pub async fn drain_due_field_chains_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    limit: usize,
) -> Result<usize, SpellItemError> {
    drain_field_chains_in_transaction(tx, authority, limit, 0)
        .await
        .map(|(changed, _)| changed)
}

/// Returns the next eligible deadline's distance from the database clock,
/// within the owner's one-second polling horizon. It is zero when the time of the pass ended first.
pub(super) async fn drain_field_chains_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    limit: usize,
    lookahead_ms: i64,
) -> Result<(usize, Option<u64>), SpellItemError> {
    if limit > 500 {
        return Err(SpellItemError::Rejected("Item timer batch bound"));
    }
    if limit == 0 {
        return Ok((0, None));
    }
    check_scope_transaction(tx, authority).await?;
    let world = authority.world_bytes();
    let channel = authority.channel_bytes();
    let instance = authority.runtime_scope().instance_id();
    let mut changed = 0;
    let started = tokio::time::Instant::now();
    while changed < limit {
        if changed > 0 && started.elapsed() >= DUE_TIME {
            return Ok((changed, Some(0)));
        }
        let rows=sqlx::query(r#"SELECT i.item_instance_id::text,i.state_revision::text,i.quantity,p.source_stage,
       p.target_family,p.target_production_key,p.target_revision,g.stack_ordinal,
       p.expires_at_unix_ms-floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS due_in_ms,
       e.character_id::text AS bag_character,e.parent_item_instance_id::text AS parent,e.placement_ordinal::text AS ordinal,
       eq.character_id::text AS equipped_character,eq.slot,es.revision::text AS equipment_revision,
       sess.game_session_id::text AS session,sess.character_lease_generation::text AS lease,sess.current_generation::text AS connection,
       game_character_uuid_v7()::text AS transaction_id,game_character_uuid_v7()::text AS event_id
      FROM game_spell_field_temporal_schedules p JOIN game_item_instances i USING(item_instance_id)
      LEFT JOIN game_item_ground_locations g USING(item_instance_id)
      LEFT JOIN LATERAL (
       SELECT c.item_instance_id,c.world_id,c.character_id,c.parent_item_instance_id,c.placement_ordinal
        FROM game_item_container_entries c WHERE c.item_instance_id=i.item_instance_id
       UNION ALL
       SELECT n.item_instance_id,n.world_id,owner.owner_character,n.parent_item_instance_id,n.placement_ordinal
        FROM game_item_nested_entries n,LATERAL game_item_loop_owner(n.parent_item_instance_id) owner
        WHERE n.item_instance_id=i.item_instance_id AND (
         (owner.owner_character IS NOT NULL AND owner.depth BETWEEN 0 AND 7)
         OR (owner.owner_character IS NULL AND game_item_general_decay_chain(i.item_instance_id)
             AND game_item_decay_ground_path(n.parent_item_instance_id,i.world_id,encode($2,'hex')::uuid,$3::text::numeric) IS NOT NULL))
      ) e ON TRUE
      LEFT JOIN game_item_container_slots bag ON bag.character_id=e.character_id
      LEFT JOIN game_character_equipment_slots eq ON eq.item_instance_id=p.item_instance_id
      LEFT JOIN game_character_equipment_state es ON es.character_id=eq.character_id
      LEFT JOIN game_durability_admission_character_guards cg ON cg.character_id=COALESCE(e.character_id,eq.character_id)
      LEFT JOIN game_durability_reconnect_sessions sess ON sess.game_session_id=cg.holder_game_session_id
      WHERE i.lifecycle=1 AND i.quantity=1 AND i.world_id=encode($1,'hex')::uuid
       AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)=(p.definition_family,p.definition_production_key,p.definition_revision)
       AND p.expires_at_unix_ms<=floor(extract(epoch FROM statement_timestamp())*1000)::bigint+$6
       AND NOT (g.item_instance_id IS NOT NULL AND p.source_ordinal=0 AND p.target_production_key IS NULL
         AND EXISTS(SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id=i.item_instance_id
           AND m.transaction_id=p.source_transaction_id AND m.loot_purpose_key='CORPSE_MATERIALIZATION'))
       AND (p.source_ordinal<>0 OR p.target_production_key IS NOT NULL OR NOT EXISTS(
         SELECT 1 FROM game_item_corpse_container_entries c WHERE c.parent_item_instance_id=i.item_instance_id))
       AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_receipts done WHERE done.item_instance_id=i.item_instance_id AND done.source_stage=p.source_stage)
       AND ((g.world_id=i.world_id AND g.channel_id=encode($2,'hex')::uuid AND ((g.runtime_scope_ownership_generation=$3::text::numeric OR game_event_item_timer_ground_current(i.item_instance_id,i.world_id,encode($2,'hex')::uuid,$3::text::numeric,g.stack_ordinal)) OR game_corpse_stage_ground_current(i.item_instance_id,i.world_id,encode($2,'hex')::uuid,$3::text::numeric,g.stack_ordinal)))
         OR (g.world_id=i.world_id AND (game_instance_corpse_stage_current(i.item_instance_id,i.world_id,encode($5,'hex')::uuid,$3::text::numeric,g.stack_ordinal)
             OR game_herald_field_ground_source(i.item_instance_id,i.world_id,encode($5,'hex')::uuid,$3::text::numeric,g.stack_ordinal)))
         OR (e.world_id=i.world_id AND e.character_id IS NULL)
         OR (((e.world_id=i.world_id AND bag.character_id=e.character_id) OR eq.world_id=i.world_id)
          AND ((cg.eligible AND cg.lease_generation=sess.character_lease_generation AND sess.session_state IN(1,2)
            AND sess.character_id=cg.character_id AND sess.runtime_scope_kind=1 AND sess.runtime_scope_world_id=i.world_id
            AND sess.runtime_scope_channel_id=encode($2,'hex')::uuid AND sess.scope_ownership_generation=$3::text::numeric)
           OR (g.item_instance_id IS NULL AND game_instance_carried_corpse_timer_current(
             i.item_instance_id,p.source_stage,i.world_id,encode($5,'hex')::uuid,$3::text::numeric,
             cg.character_id,sess.game_session_id,sess.character_lease_generation,sess.current_generation)))))
      ORDER BY p.expires_at_unix_ms,i.item_instance_id,p.source_stage LIMIT $4 FOR UPDATE OF i,p"#)
        .bind(world.as_slice()).bind(channel.map(|id| id.to_vec())).bind(authority.generation().to_string()).bind(1_i64).bind(instance.map(|id| id.to_vec())).bind(lookahead_ms).fetch_all(&mut **tx).await?;
        if rows.is_empty() {
            break;
        }
        for row in rows {
            if let Ok(remaining) = u64::try_from(row.try_get::<i64, _>("due_in_ms")?)
                && remaining != 0
            {
                return Ok((changed, Some(remaining)));
            }
            let item: String = row.try_get("item_instance_id")?;
            let stage: i32 = row.try_get("source_stage")?;
            let transaction: String = row.try_get("transaction_id")?;
            let event: String = row.try_get("event_id")?;
            let revision: String = row.try_get("state_revision")?;
            let parent: Option<String> = row.try_get("parent")?;
            let slot: Option<i16> = row.try_get("slot")?;
            let stack: Option<i64> = row.try_get("stack_ordinal")?;
            let kind: i16 = if stack.is_some() {
                1
            } else if parent.is_some() {
                2
            } else if slot.is_some() {
                3
            } else {
                return Err(SpellItemError::Rejected(
                    "Item timer has no supported exact custody",
                ));
            };
            let character: Option<String> = if kind == 2 {
                row.try_get("bag_character")?
            } else if kind == 3 {
                row.try_get("equipped_character")?
            } else {
                None
            };
            let session: Option<String> = if character.is_none() {
                None
            } else {
                row.try_get("session")?
            };
            let lease: Option<String> = if character.is_none() {
                None
            } else {
                row.try_get("lease")?
            };
            let connection: Option<String> = if character.is_none() {
                None
            } else {
                row.try_get("connection")?
            };
            let ordinal: Option<String> = row.try_get("ordinal")?;
            let equipment_revision: Option<String> = row.try_get("equipment_revision")?;
            sqlx::query("INSERT INTO game_spell_field_temporal_receipts(source_stage,transaction_id,event_id,item_instance_id,world_id,channel_id,ownership_generation,state_revision_before,quantity_before,occurred_at_unix_ms,custody_kind,character_id,game_session_id,character_lease_generation,connection_generation,source_parent,source_ordinal,source_slot,equipment_revision_before,source_stack_ordinal,instance_id) VALUES($18,$1::uuid,$2::uuid,$3::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6::text::numeric,$7::text::numeric,1,floor(extract(epoch FROM statement_timestamp())*1000)::bigint,$8,$9::uuid,$10::uuid,$11::text::numeric,$12::text::numeric,$13::uuid,$14::text::numeric,$15,$16::text::numeric,$17,encode($19,'hex')::uuid)")
            .bind(&transaction).bind(&event).bind(&item).bind(world.as_slice()).bind(channel.map(|id| id.to_vec())).bind(authority.generation().to_string())
            .bind(&revision).bind(kind).bind(&character).bind(&session).bind(&lease).bind(&connection).bind(&parent).bind(&ordinal).bind(slot).bind(&equipment_revision).bind(stack).bind(stage).bind(instance.map(|id| id.to_vec()))
            .execute(&mut **tx).await?;
            let target: Option<String> = row.try_get("target_production_key")?;
            let affected = if let Some(target) = target {
                // The runtime can update the Item key and revision. Its family stays fixed.
                sqlx::query("UPDATE game_item_instances SET definition_production_key=$1,definition_revision_ref=$2,last_transaction_id=$3::uuid WHERE item_instance_id=$4::uuid AND state_revision=$5::text::numeric AND lifecycle=1 AND definition_family='Item'")
                .bind(target).bind(row.try_get::<String,_>("target_revision")?).bind(&transaction).bind(&item).bind(&revision).execute(&mut **tx).await?.rows_affected()
            } else {
                let changed=sqlx::query("UPDATE game_item_instances SET quantity=0,lifecycle=2,last_transaction_id=$1::uuid WHERE item_instance_id=$2::uuid AND state_revision=$3::text::numeric AND lifecycle=1")
                .bind(&transaction).bind(&item).bind(&revision).execute(&mut **tx).await?.rows_affected();
                let removed=match kind {
                1=>sqlx::query("DELETE FROM game_item_ground_locations WHERE item_instance_id=$1::uuid AND stack_ordinal=$2").bind(&item).bind(stack).execute(&mut **tx).await?.rows_affected(),
                2=> {
                    let main = sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=$1::uuid AND parent_item_instance_id=$2::uuid AND placement_ordinal=$3::text::numeric").bind(&item).bind(&parent).bind(&ordinal).execute(&mut **tx).await?.rows_affected();
                    let nested = sqlx::query("DELETE FROM game_item_nested_entries WHERE item_instance_id=$1::uuid AND parent_item_instance_id=$2::uuid AND placement_ordinal=$3::text::numeric").bind(&item).bind(&parent).bind(&ordinal).execute(&mut **tx).await?.rows_affected();
                    main + nested
                },
                _=>sqlx::query("DELETE FROM game_character_equipment_slots WHERE item_instance_id=$1::uuid AND character_id=$2::uuid AND slot=$3").bind(&item).bind(&character).bind(slot).execute(&mut **tx).await?.rows_affected(),
            };
                if removed != 1 {
                    return Err(SpellItemError::Rejected("Item timer exact custody removal"));
                }
                changed
            };
            if affected != 1 {
                return Err(SpellItemError::Rejected("Item timer compare-and-change"));
            }
            if kind == 3 {
                let updated=sqlx::query("UPDATE game_character_equipment_state SET revision=revision+1,last_transaction_id=$1::uuid WHERE character_id=$2::uuid AND revision=$3::text::numeric")
                .bind(&transaction).bind(&character).bind(&equipment_revision).execute(&mut **tx).await?;
                if updated.rows_affected() != 1 {
                    return Err(SpellItemError::Rejected("Item timer equipment epoch"));
                }
            }
            let envelope:serde_json::Value=sqlx::query_scalar("SELECT jsonb_build_object('receipt',game_spell_field_temporal_receipt_json(r),'schedule',to_jsonb(p)) FROM game_spell_field_temporal_receipts r JOIN game_spell_field_temporal_schedules p ON p.item_instance_id=r.item_instance_id AND p.source_stage=r.source_stage WHERE r.transaction_id=$1::uuid")
            .bind(&transaction).fetch_one(&mut **tx).await?;
            let bytes = serde_json::to_vec(&envelope)
                .map_err(|_| SpellItemError::Rejected("Item timer audit encoding"))?;
            sqlx::query("INSERT INTO game_spell_field_temporal_audit(event_id,transaction_id,envelope,envelope_sha256) VALUES($1::uuid,$2::uuid,$3,sha256($3))")
            .bind(&event).bind(&transaction).bind(bytes).execute(&mut **tx).await?;
            // Flush this stage's deferred outcome proof before a bounded catch-up
            // transforms the same current instance again. Never loosen a proof to
            // accept a later item state as this stage's immediate successor.
            sqlx::query("SET CONSTRAINTS game_spell_field_temporal_receipt_proven IMMEDIATE")
                .execute(&mut **tx)
                .await?;
            sqlx::query("SET CONSTRAINTS game_spell_field_temporal_receipt_proven DEFERRED")
                .execute(&mut **tx)
                .await?;
            changed += 1;
        }
    }
    Ok((changed, None))
}

/// Item::transform starts the authentic target ItemType decay. This closed
/// source edge uses the existing scoped temporal owner, including Instances.
pub(super) async fn schedule_source_scope_intrinsic_transform_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    transaction_id: [u8; 16],
    definition: &QualifiedItemDefinition,
    item: [u8; 16],
    ordinal: u32,
    original_execution_unix_ms: i64,
) -> Result<(), SpellItemError> {
    check_scope_transaction(tx, authority).await?;
    let decay = definition
        .decay
        .as_ref()
        .ok_or(SpellItemError::Rejected("source transform decay missing"))?;
    if definition.definition.family != "Item"
        || definition.definition.production_key != GROUND_FIELDS.transform
        || definition.definition.revision_ref != "definition-r1"
        || decay.duration_millis != GROUND_FIELDS.transform_ms
        || decay.target.is_some()
        || !definition.decay_chain.is_empty()
        || !definition.materializable
        || !definition.ground_destination
        || definition.stack_maximum != 1
        || definition.container_capacity.is_some()
        || ordinal == 0
        || original_execution_unix_ms <= 0
    {
        return Err(SpellItemError::Rejected(
            "closed source transform decay policy",
        ));
    }
    let deadline = original_execution_unix_ms
        .checked_add(i64::from(GROUND_FIELDS.transform_ms))
        .ok_or(SpellItemError::Rejected(
            "source transform deadline overflow",
        ))?;
    sqlx::query("INSERT INTO game_spell_field_temporal_schedules(item_instance_id,source_stage,source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms,definition_family,definition_production_key,definition_revision,target_family,target_production_key,target_revision,content_digest,blocks_movement,blocks_projectile,immovable_block_solid) VALUES(encode($1,'hex')::uuid,1,encode($2,'hex')::uuid,$3,248000,$4,'Item','oteryn:item.tibia.i43297','definition-r1',NULL,NULL,NULL,$5,false,false,false)")
        .bind(item.as_slice()).bind(transaction_id.as_slice())
        .bind(i32::try_from(ordinal).map_err(|_|SpellItemError::Rejected("source transform ordinal"))?)
        .bind(deadline).bind(definition.content_generation_digest.as_slice())
        .execute(&mut **tx).await?;
    Ok(())
}

pub(super) async fn schedule_source_scope_field_chain_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    transaction_id: [u8; 16],
    definition: &QualifiedItemDefinition,
    item: [u8; 16],
    ordinal: u32,
    occurred_at: i64,
) -> Result<(), SpellItemError> {
    check_scope_transaction(tx, authority).await?;
    schedule_field_chain_rows_in_transaction(
        tx,
        transaction_id,
        definition,
        item,
        ordinal,
        occurred_at,
    )
    .await
}
async fn schedule_field_chain_rows_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    transaction_id: [u8; 16],
    definition: &QualifiedItemDefinition,
    item: [u8; 16],
    ordinal: u32,
    occurred_at: i64,
) -> Result<(), SpellItemError> {
    if definition.decay_chain.is_empty() {
        return Ok(());
    }
    if definition.decay_chain.len() > 32
        || definition.stack_maximum != 1
        || definition.container_capacity.is_some()
        || (!definition.ground_destination && !definition.inventory_destination)
    {
        return Err(SpellItemError::Rejected("field source chain qualification"));
    }
    let mut deadline = occurred_at;
    let mut expected = Some(&definition.definition);
    for (index, stage) in definition.decay_chain.iter().enumerate() {
        if expected != Some(&stage.definition) || stage.duration_millis == 0 {
            return Err(SpellItemError::Rejected("field source chain continuity"));
        }
        deadline = deadline
            .checked_add(i64::from(stage.duration_millis))
            .ok_or(SpellItemError::Rejected(
                "field source chain deadline overflow",
            ))?;
        sqlx::query("INSERT INTO game_spell_field_temporal_schedules(item_instance_id,source_stage,source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms,definition_family,definition_production_key,definition_revision,target_family,target_production_key,target_revision,content_digest,blocks_movement,blocks_projectile,immovable_block_solid) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)")
            .bind(item.as_slice()).bind(i32::try_from(index+1).map_err(|_|SpellItemError::Rejected("field stage"))?)
            .bind(transaction_id.as_slice()).bind(i32::try_from(ordinal).map_err(|_|SpellItemError::Rejected("field source ordinal"))?)
            .bind(i64::from(stage.duration_millis)).bind(deadline).bind(&stage.definition.family)
            .bind(&stage.definition.production_key).bind(&stage.definition.revision_ref)
            .bind(stage.target.as_ref().map(|t|t.family.as_str())).bind(stage.target.as_ref().map(|t|t.production_key.as_str()))
            .bind(stage.target.as_ref().map(|t|t.revision_ref.as_str())).bind(definition.content_generation_digest.as_slice())
            .bind(stage.blocks_movement).bind(stage.blocks_projectile).bind(stage.immovable_block_solid).execute(&mut **tx).await?;
        expected = stage.target.as_ref();
    }
    // A final permanent transformed definition is allowed only when its
    // qualified source has no further decay; the authoring owner records it.
    Ok(())
}

#[cfg(test)]
mod join_ambiguity_tests {
    /// After `LEFT JOIN game_item_container_slots bag ON ...` the left side carries two
    /// `item_instance_id` columns, so a later `USING(item_instance_id)` fails in PostgreSQL
    /// with "common column name appears more than once in left table".
    #[test]
    fn no_using_item_instance_id_after_the_bag_on_join() {
        let source = include_str!("spell_item_temporal.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or(source);
        let needle = "game_item_container_slots bag ON";
        let mut rest = production;
        let mut joins = 0;
        while let Some(at) = rest.find(needle) {
            joins += 1;
            let tail = &rest[at..];
            let end = tail.find("WHERE").unwrap_or(tail.len());
            assert!(
                !tail[..end].contains("USING(item_instance_id)"),
                "USING(item_instance_id) after the bag ON-join is ambiguous in PostgreSQL"
            );
            rest = &tail[needle.len()..];
        }
        assert_eq!(joins, 2, "both temporal sweep queries are covered");
    }
}
