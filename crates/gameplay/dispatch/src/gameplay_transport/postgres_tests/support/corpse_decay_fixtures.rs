use super::TestResult;
use sha2::Digest;

use super::fixture::{Harness, debug, id};

use crate::durability::DurabilityRoot;
use crate::durability::item_decay_retire::CorpseDecayFence;

use crate::durability::item_mint::{
    GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
};
use crate::foundation::RuntimeScopeRefV1;

use crate::gameplay_transport::{
    ComposedFreshAdmission, connection::AdmittedSession,
    source_item_cycle::SOURCE_OWNER_SWEEP_COMPLETE,
};

use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use sqlx::types::Uuid;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

pub(super) const BATCH_SCENARIO: &str = "qengine-rewards-corpse-decay-batch";

pub(super) const POISON_SCENARIO: &str = "qengine-rewards-corpse-decay-poison";

pub(super) async fn qualify_batch(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    poison: bool,
) -> TestResult {
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active native policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    for command in 60000..60003 {
        super::creature_death_fixtures::death(owner, admitted, "oteryn:creature.orc", command)
            .await?;
    }
    let (scope, corpses) = {
        let runtime = owner.runtime.lock().await;
        (runtime.binding().runtime_scope(), runtime.visible_corpses())
    };
    assert_eq!(corpses.len(), 3);
    let before = retired_corpses(h, scope).await?;
    let mut tx = h.pool.begin().await?;
    for corpse in corpses {
        age_past_corpse_retirement(&mut tx, corpse.item.item_instance_id).await?;
    }
    tx.commit().await?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us = 0;
    owner.drain_source_item_deadlines().await;

    let schedule = owner
        .root
        .read_scoped_corpse_decay_schedule(owner.character, scope)
        .await
        .map_err(debug)?;
    assert!(schedule.complete);
    let [first, unrelated, last] = schedule.corpses.as_slice() else {
        return Err("expected a three-corpse schedule".into());
    };
    for corpse in [first, unrelated, last] {
        assert!(
            corpse
                .decay_at_unix_ms
                .is_some_and(|deadline| deadline <= schedule.database_now_unix_ms)
        );
    }
    assert_eq!(owner.background_start("corpse", schedule.corpses.len()), 0);
    if poison {
        let item = Uuid::from_bytes(first.corpse_item_instance_id);
        let poison = format!(
            "CREATE FUNCTION fixture_reject_corpse_retirement() RETURNS trigger
             LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture corpse refuses retirement'; END; $$;
             CREATE TRIGGER fixture_reject_corpse_retirement BEFORE INSERT ON game_item_decay_retire_receipts
             FOR EACH ROW WHEN (NEW.item_instance_id = '{item}'::uuid)
             EXECUTE FUNCTION fixture_reject_corpse_retirement();"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(poison))
            .execute(&h.pool)
            .await?;
        owner.drain_corpse_deadlines().await;
        assert_retired_corpses(h, scope, &before, &[]).await?;
        owner.drain_corpse_deadlines().await;
        return assert_retired_corpses(h, scope, &before, &[unrelated.corpse_item_instance_id])
            .await;
    }
    let hunted = [first.corpse_item_instance_id, last.corpse_item_instance_id];
    owner.drain_corpse_deadline_batch(hunted.len()).await;
    assert_retired_corpses(h, scope, &before, &hunted).await
}

pub(super) async fn qualify(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    children: i64,
    reconcile: bool,
) -> TestResult {
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .next()
        .ok_or("the committed kill has a visible corpse")?;
    let generation = owner
        .runtime
        .lock()
        .await
        .owner_fence()
        .map_err(debug)?
        .generation();
    // An unrelated ordinary item on a neighboring tile in the same scope, through MINT.
    let ground = {
        let mut candidate = h
            .root
            .freeze_item_mint(
                owner.character,
                &h.node,
                ItemMintRequest {
                    cause: ItemMintCause::for_test(
                        owner.world_id,
                        owner.channel_id,
                        generation,
                        1_000,
                        1,
                        TypedDefinitionRef {
                            family: "LootTable".into(),
                            production_key: "fixture:loot.corpse-decay-control".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        "fixture:purpose.corpse-decay-control".into(),
                        0,
                    ),
                    item: TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: "oteryn:item.tibia.i3031".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    quantity: 1,
                    ground: GroundPlacement {
                        spatial_position:
                            crate::durability::map_item_mint_audit::map_item_spatial_position(
                                corpse
                                    .position
                                    .x
                                    .checked_add(1)
                                    .ok_or("Ground x")?
                                    .try_into()?,
                                corpse.position.y.try_into()?,
                                corpse.position.floor.try_into()?,
                            ),
                        corpse_ref: vec![3; 16],
                        map_revision: "map-1".into(),
                        content_revision: "content-1".into(),
                        native_room_placement_context: vec![6; 16],
                    },
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                },
            )
            .await
            .map_err(|error| format!("ordinary Ground MINT freeze: {error:?}"))?;
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("item lane")?;
        match h
            .root
            .commit_item_mint(&permit, owner.character, &h.node, &mut candidate)
            .await
            .map_err(|error| format!("ordinary Ground MINT commit: {error:?}"))?
        {
            ItemMintOutcome::Committed(item) => item.item_instance_id,
            other => return Err(debug(other)),
        }
    };
    owner.tick_timed_items().await;
    assert_eq!(
        retire_count(h).await?,
        0,
        "a young corpse never retires early"
    );
    assert_eq!(
        owner.runtime.lock().await.visible_corpses(),
        vec![corpse.clone()]
    );

    // Let the real Item deadline pass finish the transforms before testing
    // terminal retirement. Rebase the durable clock without changing durations.
    let item = corpse.item.item_instance_id;
    let lifetime: i64 = sqlx::query_scalar(
        "SELECT game_corpse_retirement_deadline(item_instance_id) - materialized_at
         FROM game_item_mint_receipts WHERE item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    set_corpse_age(h, item, lifetime - 30_000).await?;
    sweep_until(owner, async || {
        Ok(current_definition(h, item).await? == "oteryn:item.tibia.i3996")
    })
    .await?;
    set_corpse_age(h, item, lifetime).await?;
    // Ordinary Ground has no materialization deadline. Age its creation
    // receipt by the same amount to keep it as the retirement control.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_item_mint_receipts
         SET occurred_at = floor(extract(epoch FROM clock_timestamp())*1000)::bigint - $2
         WHERE item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(ground.as_slice())
    .bind(lifetime)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    if reconcile {
        owner.drain_source_item_deadlines().await;
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("item lane")?;
        h.root
            .retire_decayed_corpse(
                &permit,
                owner.character,
                &h.node,
                CorpseDecayFence {
                    // W02 keeps this pinned Channel fixture in its exact tagged scope.
                    runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(
                        owner.world_id,
                        owner.channel_id,
                    ),
                    scope_ownership_generation: generation,
                },
                corpse.item.item_instance_id,
            )
            .await
            .map_err(debug)?;
        assert_eq!(owner.runtime.lock().await.visible_corpses().len(), 1);
    }
    // A background pass may yield after committing only a prefix of the
    // retirement. Allow one sweep per remaining item plus the existing slack.
    let retire_sweeps = usize::try_from(children + 1)? + MAX_SWEEPS;
    for _ in 0..retire_sweeps {
        owner_sweep(owner).await?;
        if retire_count(h).await? == children + 1
            && owner.runtime.lock().await.visible_corpses().is_empty()
        {
            break;
        }
    }
    assert_eq!(retire_count(h).await?, children + 1);
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_corpse_container_entries")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(remaining, 0, "no loot is spilled to Ground");
    let grounds: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(grounds, 1, "only the ordinary Ground item remains");
    let retired: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE lifecycle = 2 AND quantity = 0",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(retired, children + 1);
    let ordinary: (i16, i64) = sqlx::query_as("SELECT i.lifecycle, i.quantity FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id) WHERE i.item_instance_id = encode($1,'hex')::uuid")
        .bind(ground.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        ordinary,
        (1, 1),
        "ordinary Ground survives the same elapsed time"
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .bound_corpse(corpse.identity)
            .is_none()
    );
    // A subsequent owner sweep cannot emit another retirement.
    owner_sweep(owner).await?;
    assert_eq!(retire_count(h).await?, children + 1);
    Ok(())
}

pub(super) async fn retire_hunted_corpse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    corpse: [u8; 16],
) -> TestResult {
    retire_hunted_corpses(owner, h, &[corpse]).await
}

pub(super) async fn retire_hunted_corpses(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    corpses: &[[u8; 16]],
) -> TestResult {
    let scope = owner.runtime.lock().await.binding().runtime_scope();
    let before = retired_corpses(h, scope).await?;
    let mut tx = h.pool.begin().await?;
    for &corpse in corpses {
        age_past_corpse_retirement(&mut tx, corpse).await?;
    }
    tx.commit().await?;
    // A refused pass can leave hunted corpses for the next attempt.
    let items: Vec<_> = corpses.iter().map(|id| id.to_vec()).collect();
    let mut remaining = corpses.len();
    let mut passes = 0;
    // Four attempts for the largest batch of a hunt.
    while remaining > 0 && passes + remaining <= 64 {
        // A corpse goes only after its last stage, and one item pass is bounded in time.
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = 0;
        // A pass whose COMMIT answer was lost opens its connection again on its own.
        owner.root.await_ready().await?;
        owner.drain_source_item_deadlines().await;
        owner.root.await_ready().await?;
        owner.drain_corpse_deadline_batch(remaining).await;
        passes += remaining;
        let retired: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_instances WHERE lifecycle=2
             AND item_instance_id IN (SELECT encode(item,'hex')::uuid FROM unnest($1::bytea[]) AS item)",
        ).bind(&items).fetch_one(&h.pool).await?;
        remaining = corpses.len() - usize::try_from(retired)?;
    }
    assert_eq!(
        remaining, 0,
        "the real decay owner must retire every hunted corpse"
    );
    assert_retired_corpses(h, scope, &before, corpses).await
}

async fn retired_corpses(h: &Harness, scope: RuntimeScopeRefV1) -> TestResult<BTreeSet<Uuid>> {
    let ids = sqlx::query_scalar(
        "SELECT r.item_instance_id
         FROM game_item_decay_retire_receipts r
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_mint_receipts m USING(item_instance_id)
         WHERE r.world_id = encode($1,'hex')::uuid
           AND r.channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid
           AND r.instance_id IS NOT DISTINCT FROM encode($3,'hex')::uuid
           AND m.loot_purpose_key = 'CORPSE_MATERIALIZATION' AND m.draw_ordinal = 0
           AND i.lifecycle = 2",
    )
    .bind(scope.world_id().as_bytes().as_slice())
    .bind(scope.channel_id().map(|id| id.as_bytes().to_vec()))
    .bind(scope.instance_id().map(|id| id.to_vec()))
    .fetch_all(&h.pool)
    .await?;
    Ok(ids.into_iter().collect())
}

async fn assert_retired_corpses(
    h: &Harness,
    scope: RuntimeScopeRefV1,
    before: &BTreeSet<Uuid>,
    hunted: &[[u8; 16]],
) -> TestResult {
    let after = retired_corpses(h, scope).await?;
    let retired: BTreeSet<_> = after.difference(before).copied().collect();
    let expected = hunted.iter().copied().map(Uuid::from_bytes).collect();
    assert_eq!(
        retired, expected,
        "retirement batch must retire exactly the hunted corpses"
    );
    Ok(())
}

/// Shift the fixture's MINT anchor and stage deadlines by the same amount.
/// The authored durations, stage proofs and retirement guards stay in force.
pub(super) async fn age_past_corpse_retirement(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    item: [u8; 16],
) -> TestResult<i64> {
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut **tx)
        .await?;
    let shift: i64 = sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint - 1000 \
             - game_corpse_retirement_deadline(encode($1,'hex')::uuid)",
    )
    .bind(item.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let aged_at = sqlx::query_scalar(
        "UPDATE game_item_mint_receipts SET materialized_at = materialized_at + $2 \
         WHERE item_instance_id = encode($1,'hex')::uuid RETURNING materialized_at",
    )
    .bind(item.as_slice())
    .bind(shift)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms = expires_at_unix_ms + $2 \
         WHERE item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .bind(shift)
    .execute(&mut **tx)
    .await?;
    Ok(aged_at)
}

async fn retire_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_decay_retire_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

/// Advance the owner clock and Tokio's clock together. The Item deadline cadence
/// follows Tokio's clock, not `test_owner_time`. Time runs again for the SQL work.
async fn advance_owner(clock: &std::sync::atomic::AtomicU64, by: Duration) -> TestResult {
    clock.fetch_add(
        u64::try_from(by.as_micros())?,
        std::sync::atomic::Ordering::Relaxed,
    );
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
    Ok(())
}

/// A held holder at the due tick retries the Item deadline pass on the next
/// short owner wake instead of the next one-second sweep.
pub(super) async fn qualify_transform_timing(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    held_at_due: bool,
) -> TestResult {
    use std::sync::atomic::Ordering::Relaxed;

    let item = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .next()
        .ok_or("committed Rat corpse")?
        .item
        .item_instance_id;
    let fresh = "oteryn:item.tibia.i5964";
    let target = "oteryn:item.tibia.i3994";
    let tick = Duration::from_millis(50);

    super::journal_inventory::runtime_role(owner.root).await?;
    set_corpse_age(h, item, 0).await?;
    assert_eq!(current_definition(h, item).await?, fresh);
    assert_eq!(transform_count(h, item).await?, 0);

    let clock = &owner.states.test_owner_time;
    let sweep = Duration::from_secs(1);
    clock.store(100_000_001, Relaxed);
    // Any sweep of the kill itself is over, so the next pass is due.
    advance_owner(clock, sweep).await?;
    if held_at_due {
        // First complete an ordinary sweep while the corpse is still fresh.
        DurabilityRoot::with_background_holder(owner.drain_source_item_deadlines()).await;
        assert_eq!(transform_count(h, item).await?, 0);
        advance_owner(clock, sweep).await?;
        set_corpse_age(h, item, 10_000).await?;
    }

    owner.root.maintain_ready_once().await.map_err(debug)?;
    let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
        .map_err(debug)?;
    DurabilityRoot::with_background_holder(owner.drain_source_item_deadlines()).await;
    assert_eq!(current_definition(h, item).await?, fresh);
    assert_eq!(transform_count(h, item).await?, 0);
    assert!(owner.runtime.try_lock().is_ok());

    // The fixture controls the monotonic owner clock independently of PostgreSQL's
    // clock. Advance one owner tick and rebase only the SQL fixture if this tick
    // marks the authored deadline.
    advance_owner(clock, tick).await?;
    held.run(|_, _| Box::pin(async { Ok(()) }))
        .await
        .map_err(debug)?;
    if !held_at_due {
        set_corpse_age(h, item, 10_000).await?;
    }
    DurabilityRoot::with_background_holder(owner.drain_source_item_deadlines()).await;
    assert_eq!(
        current_definition(h, item).await?,
        target,
        "Rat must transform {}",
        if held_at_due {
            "within one tick of its deadline"
        } else {
            "on its due tick"
        }
    );
    assert_eq!(transform_count(h, item).await?, 1);

    advance_owner(clock, sweep).await?;
    DurabilityRoot::with_background_holder(owner.drain_source_item_deadlines()).await;
    assert_eq!(current_definition(h, item).await?, target);
    assert_eq!(
        transform_count(h, item).await?,
        1,
        "replay must not duplicate the stage"
    );
    eprintln!("POSTGRES_CASE_EXECUTED corpse_decay_transform held_at_due={held_at_due} receipts=1");
    Ok(())
}

pub(super) async fn qualify_live_condition_tick(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    use oteryn_gameplay_domain::domain::condition::DotElement;
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition, DamageSchedule, DamageSegment,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    use std::sync::atomic::Ordering::Relaxed;

    assert!(
        owner.ensure_source_map_initialized().await,
        "live owner map is ready"
    );
    let armed_at = 100_000_001;
    let interval_ms = 1_000;
    let until_due = Duration::from_millis(u64::from(interval_ms));
    let interval_us = u64::from(interval_ms) * 1_000;
    let poison = ConditionDefinition::new_damage_schedule(
        "test.source.poison",
        1,
        DotElement::Poison,
        DamageSchedule::Fixed {
            delayed: true,
            segments: vec![DamageSegment {
                count: 2,
                interval_ms,
                amount: 2,
            }],
        },
    )
    .ok_or("authored test poison")?;
    let before = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, session)
            .ok_or("live player spell state")?;
        let health = state.vitals().health;
        let effect = state
            .stage_owned_test_conditions(
                &[poison],
                &ApplicationFacts {
                    now: armed_at,
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &GameplayDecisionRoot::from_bytes([36; 32]),
                    occurrence: DecisionOccurrenceId::from_bytes([77; 16]),
                },
            )
            .ok_or("install delayed poison")?;
        assert!(states.commit(&runtime, actor, session, effect));
        health
    };
    let health = async || {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .get(&runtime, actor, session)
            .map(|state| state.vitals().health)
    };
    super::journal_inventory::runtime_role(owner.root).await?;
    let clock = &owner.states.test_owner_time;
    // Zero is a sentinel, so test_owner_time stores the owner time plus one.
    clock.store(armed_at + 1, Relaxed);
    let demand = h.root.foreground_demand()?;
    let held = h.root.issue_ready_semantic_pass().await?;
    let stop = oteryn_foundation::CancellationToken::new();
    let swept = Arc::new(tokio::sync::Notify::new());
    let wake = owner.states.spell_states.lock().await.owner_wake.clone();
    wake.notify_one();
    let cycle = DurabilityRoot::with_background_holder(
        SOURCE_OWNER_SWEEP_COMPLETE.scope(Arc::clone(&swept), owner.run_source_owner_cycles(&stop)),
    );
    tokio::pin!(cycle);
    let (release_clock, wait) = std::sync::mpsc::channel::<()>();
    // A blocking task prevents paused-clock auto-advance while PostgreSQL does
    // real I/O. The receive avoids a runnable loop competing for CPU.
    let clock_guard = tokio::task::spawn_blocking(move || {
        let _ = wait.recv();
    });
    tokio::time::pause();
    let observe = async {
        swept.notified().await;
        assert_eq!(
            health().await,
            Some(before),
            "a future poison tick is pending"
        );
        clock.fetch_add(interval_us, Relaxed);
        tokio::time::advance(until_due).await;
        assert_eq!(owner.owner_now().get(), armed_at + interval_us);
        assert_eq!(
            health().await,
            Some(before),
            "standing-tile facts require the holder"
        );
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        // The reads of the tick take real time. Advancing Tokio's clock by one millisecond
        // per poll would outrun them: it expires their deadlines and makes every background
        // sweep due again at once. The owner clock stays exactly on the due tick.
        tokio::time::resume();
        let limit = std::time::Instant::now() + Duration::from_millis(500);
        while health().await == Some(before) && std::time::Instant::now() < limit {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        tokio::time::pause();
        assert_eq!(
            health().await,
            Some(before - 2),
            "the live owner must process the poison at its due tick, once",
        );
        clock.fetch_add(50_000, Relaxed);
        tokio::time::advance(Duration::from_millis(50)).await;
        assert_eq!(
            health().await,
            Some(before - 2),
            "the next poison tick is still pending"
        );
        Ok(())
    };
    let result: TestResult = tokio::select! {
        result = observe => result,
        () = &mut cycle => Err("owner cycle stopped before poison was due".into()),
    };
    tokio::time::resume();
    drop(release_clock);
    clock_guard.await?;
    stop.cancel();
    cycle.await;
    drop(demand);
    result?;
    eprintln!(
        "POSTGRES_CASE_EXECUTED live player poison due_us={} damage=2",
        armed_at + interval_us
    );
    Ok(())
}

pub(super) async fn qualify_first_transform(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: crate::foundation::ExactActorRef,
    command: crate::gameplay_transport::connection::UseCommand,
    floor_destination: Option<crate::foundation::MovementLocalPosition>,
    successor_drag: bool,
) -> TestResult {
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .next()
        .ok_or("committed Rat corpse")?;
    let item = corpse.item.item_instance_id;
    let fresh = "oteryn:item.tibia.i5964";
    let target = "oteryn:item.tibia.i3994";
    assert_eq!(corpse.item.production_key, fresh);
    let schedule: (i64, i64, String, String) = sqlx::query_as(
        "SELECT p.duration_millis, p.expires_at_unix_ms - m.materialized_at,
                p.definition_production_key, p.target_production_key
         FROM game_item_mint_receipts m JOIN game_spell_field_temporal_schedules p
           ON p.item_instance_id = m.item_instance_id AND p.source_transaction_id = m.transaction_id
         WHERE m.item_instance_id = encode($1,'hex')::uuid AND m.draw_ordinal = 0
           AND p.source_ordinal = 0 AND p.source_stage = 1",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(schedule, (10_000, 10_000, fresh.into(), target.into()));

    // nb_runtime inherits this role on a node. Apply it to the existing root's
    // single physical holder; the admin pool only moves fixture timestamps
    // and observes committed rows.
    super::journal_inventory::runtime_role(owner.root).await?;
    let grants: (bool, bool, bool) = sqlx::query_as(
        "SELECT has_column_privilege('oteryn_game_runtime', 'game_item_instances', 'definition_family', 'UPDATE'),
                has_column_privilege('oteryn_game_runtime', 'game_item_instances', 'definition_production_key', 'UPDATE'),
                has_column_privilege('oteryn_game_runtime', 'game_item_instances', 'definition_revision_ref', 'UPDATE')",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grants, (false, true, true));

    // PostgreSQL is the deadline authority. Rebase only this fixture's timestamps
    // and let the actual background loop read and write under its normal guards.
    set_corpse_age(h, item, -30_000).await?;
    owner_sweep(owner).await?;
    assert_eq!(current_definition(h, item).await?, fresh);
    assert_eq!(transform_count(h, item).await?, 0);

    // The database clock is independent of Tokio. Move only the fixture's
    // receipt clock, then use a paused executor to elapse the projected wait.
    use std::sync::atomic::Ordering;
    // The age first: the time this write takes must not count against the second below.
    set_corpse_age(h, item, schedule.0 - 950).await?;
    let owner_start = owner.owner_now().get() + 2_000_000;
    owner
        .states
        .test_owner_time
        .store(owner_start + 1, Ordering::Relaxed);
    owner_sweep(owner).await?;
    let next = owner
        .states
        .spell_states
        .lock()
        .await
        .next_item_deadline_pass_us;
    assert!(
        (owner_start + 1..owner_start + 1_000_000).contains(&next),
        "the real sweep must schedule the next pass before the fixed one-second poll"
    );
    assert_eq!(transform_count(h, item).await?, 0);
    set_corpse_age(h, item, schedule.0).await?;
    let swept = Arc::new(tokio::sync::Notify::new());
    let stop = oteryn_foundation::CancellationToken::new();
    {
        use std::{
            future::{Future, poll_fn},
            pin::pin,
            task::Poll,
        };
        let mut cycle = pin!(DurabilityRoot::with_background_holder(
            SOURCE_OWNER_SWEEP_COMPLETE
                .scope(Arc::clone(&swept), owner.run_source_owner_cycles(&stop)),
        ));
        tokio::time::pause();
        // Arm the actual owner loop before advancing Tokio's clock.
        poll_fn(|cx| {
            assert!(cycle.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        tokio::time::advance(Duration::from_micros(next - owner_start)).await;
        owner
            .states
            .test_owner_time
            .store(next + 1, Ordering::Relaxed);
        tokio::time::resume();
        tokio::time::timeout(
            Duration::from_secs(15),
            super::fixture::join_two(cycle, async {
                swept.notified().await;
                stop.cancel();
            }),
        )
        .await?;
    }
    owner.states.test_owner_time.store(0, Ordering::Relaxed);
    assert_eq!(current_definition(h, item).await?, target);

    for _ in 0..MAX_SWEEPS {
        owner_sweep(owner).await?;
        if owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .iter()
            .any(|corpse| {
                corpse.item.item_instance_id == item && corpse.item.production_key == target
            })
        {
            break;
        }
    }
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .iter()
            .any(|corpse| corpse.item.item_instance_id == item
                && corpse.item.production_key == target),
        "the runtime projects the committed stage"
    );
    assert_eq!(transform_count(h, item).await?, 1);

    // The fixture pool has one holder. Verify it retained the restricted
    // role, so replacing the connection cannot turn this into an admin test.
    let role: String =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT current_user::text")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await?;
    assert_eq!(role, "oteryn_game_runtime");
    let proven: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_spell_field_temporal_receipts r
            JOIN game_spell_field_temporal_schedules p USING (item_instance_id, source_stage)
            JOIN game_spell_field_temporal_audit a USING (transaction_id, event_id)
            JOIN game_item_instances i USING (item_instance_id)
            JOIN game_item_ground_locations g USING (item_instance_id)
            WHERE r.item_instance_id = encode($1,'hex')::uuid AND r.source_stage = 1
              AND r.occurred_at_unix_ms >= p.expires_at_unix_ms
              AND i.last_transaction_id = r.transaction_id AND i.lifecycle = 1
              AND i.definition_production_key = p.target_production_key
              AND r.source_stack_ordinal = g.stack_ordinal
         )",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(
        proven,
        "the stage receipt and audit committed with the same Ground item"
    );
    eprintln!(
        "RAT_CORPSE_OWNER_TICK_REACHED first_stage_ms={}",
        schedule.0
    );
    let Some(floor_destination) = floor_destination else {
        return Ok(());
    };
    let protection = async || -> TestResult<(Option<String>, i64)> {
        Ok(sqlx::query_as(
            "SELECT corpse_top_damage_character_id::text, materialized_at
             FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?)
    };
    let before_protection = protection().await?;
    let contents = owner
        .root
        .read_corpse_contents(owner.character, item)
        .await?
        .ok_or("Rat contents")?;
    qualify_rat_ground_move(owner, h, actor, command, item, floor_destination).await?;
    assert_eq!(
        owner
            .root
            .read_corpse_contents(owner.character, item)
            .await?,
        Some(contents.clone()),
    );
    assert_eq!(protection().await?, before_protection);
    let projected = owner
        .runtime
        .lock()
        .await
        .bound_corpse(corpse.identity)
        .ok_or("bound Rat corpse")?;
    assert_eq!(projected.position, floor_destination);
    assert_ne!(projected.position, corpse.position);
    assert!(projected.revision > corpse.revision);
    let map = owner.bundle_map().ok_or("Rat map")?;
    let index = {
        let runtime = owner.runtime.lock().await;
        crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            owner.active_generation,
        )
    };
    let overlay =
        crate::gameplay_transport::loop_move::loop_ground(owner, map.overlay.base(), index)
            .await
            .ok_or("Rat Ground overlay")?;
    let tile = |position: crate::foundation::MovementLocalPosition| -> TestResult<crate::map::overlay::TilePos> {
        Ok(crate::map::overlay::TilePos {
            x: position.x.try_into()?,
            y: position.y.try_into()?,
            floor: (-position.floor).try_into()?,
        })
    };
    let (at, _) = overlay.ground_entry(&item).ok_or("indexed Rat corpse")?;
    assert_eq!(at, tile(floor_destination)?);
    assert!(!overlay.overlay().tile(tile(corpse.position)?).is_some_and(|old| {
        old.added().iter().any(|entry| {
            matches!(entry.item(), crate::map::overlay::AddedItem::Ground(item_row) if item_row.item_instance_id == item)
        })
    }));

    let session = command.game_session_id;
    let (decay_actor, decay_fence, terminal_destination) = if successor_drag {
        let (successor, fence) = restart_rat_session(owner, h, session).await?;
        super::journal_inventory::runtime_role(owner.root).await?;
        use crate::durability::item_loop_move::{QuickLootCommand, QuickLootInput};
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
        use oteryn_protocol_oteryn::quick_loot::{
            QuickLootAction, QuickLootRequest, decode_quick_loot_result,
        };
        {
            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("successor item lane")?;
            let native = owner
                .active_generation
                .and_then(|generation| generation.native_gameplay())
                .ok_or("Rat fixture native content")?;
            let cell: Vec<u8> = sqlx::query_scalar(
                "SELECT spatial_position FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid",
            ).bind(item.as_slice()).fetch_one(&h.pool).await?;
            let result = owner
                .root
                .commit_quick_loot(
                    &permit,
                    owner.character,
                    owner.holder,
                    fence,
                    &NativeItemWeights(native),
                    QuickLootCommand {
                        command: CommandRef::new(
                            session,
                            CommandId::new(command.command_id + 2).map_err(debug)?,
                        ),
                        cell: cell.try_into().map_err(|_| "Rat loot cell")?,
                        loop_map_revision: owner
                            .bundle_map()
                            .map(|map| crate::map::overlay::map_revision(map.overlay.base())),
                        premium: true,
                        input: QuickLootInput::Legacy(QuickLootRequest {
                            action: QuickLootAction::Click,
                            corpse: Some(item),
                            category: None,
                            recipient: None,
                            recipient_id: None,
                            fallback_to_main: false,
                            filter_mode: None,
                            filter_definition_ref: None,
                        }),
                        selected_corpse: Some(item),
                        include_committed_corpse_count: false,
                    },
                )
                .await?
                .map_err(debug)?;
            let result = decode_quick_loot_result(&result).map_err(debug)?;
            assert!(
                result.items.iter().any(|entry| entry.accepted),
                "successor must loot the moved Rat: {result:?}"
            );
        }
        qualify_rat_ground_move(
            owner,
            h,
            successor,
            crate::gameplay_transport::connection::UseCommand {
                command_id: command.command_id + 3,
                item_fence: Some(fence),
                ..command
            },
            item,
            corpse.position,
        )
        .await?;
        let move_generation: String = sqlx::query_scalar(
            "SELECT runtime_scope_ownership_generation::text FROM game_item_ground_locations
             WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            move_generation,
            fence.scope_ownership_generation.get().to_string()
        );
        let (successor, fence) = restart_rat_session(owner, h, session).await?;
        super::journal_inventory::runtime_role(owner.root).await?;
        (successor, Some(fence), floor_destination)
    } else {
        (actor, command.item_fence, corpse.position)
    };
    let remaining = owner
        .root
        .read_corpse_contents(owner.character, item)
        .await?
        .ok_or("remaining Rat contents")?
        .len();
    let before_retirement: i64 = sqlx::query_scalar(
        "SELECT game_corpse_retirement_deadline(encode($1,'hex')::uuid) - materialized_at
           FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    let terminal_age: i64 = sqlx::query_scalar(
        "SELECT max(p.expires_at_unix_ms - m.materialized_at)
         FROM game_spell_field_temporal_schedules p JOIN game_item_mint_receipts m USING(item_instance_id)
         WHERE p.item_instance_id=encode($1,'hex')::uuid",
    ).bind(item.as_slice()).fetch_one(&h.pool).await?;
    set_corpse_age(h, item, terminal_age).await?;
    sweep_until(owner, async || {
        Ok(current_definition(h, item).await? == "oteryn:item.tibia.i3996")
    })
    .await?;
    if successor_drag {
        let generations: Vec<String> = sqlx::query_scalar(
            "SELECT ownership_generation::text FROM game_spell_field_temporal_receipts
             WHERE item_instance_id=encode($1,'hex')::uuid AND source_stage IN(2,3)
             ORDER BY source_stage",
        )
        .bind(item.as_slice())
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            generations,
            vec![decay_actor.scope_generation().get().to_string(); 2]
        );
    }
    let later_command = crate::gameplay_transport::connection::UseCommand {
        command_id: command.command_id + 5,
        item_fence: decay_fence,
        ..command
    };
    qualify_rat_ground_move(
        owner,
        h,
        decay_actor,
        later_command,
        item,
        terminal_destination,
    )
    .await?;
    let (later_actor, later_command) = if successor_drag {
        (decay_actor, later_command)
    } else {
        let (actor, fence) = restart_rat_session(owner, h, session).await?;
        super::journal_inventory::runtime_role(owner.root).await?;
        (
            actor,
            crate::gameplay_transport::connection::UseCommand {
                item_fence: Some(fence),
                ..later_command
            },
        )
    };
    let map = owner.bundle_map().ok_or("Rat map")?;
    let index = {
        let runtime = owner.runtime.lock().await;
        crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            owner.active_generation,
        )
    };
    let base = map.overlay.base();
    let overlay = crate::gameplay_transport::loop_move::loop_ground(owner, base, index)
        .await
        .ok_or("Rat Ground overlay before retirement")?;
    assert!(overlay.ground_entry(&item).is_some());
    set_corpse_age(h, item, before_retirement).await?;
    let expected_retirements = i64::try_from(remaining)? + 1;
    sweep_until(owner, async || {
        Ok(retire_count(h).await? == expected_retirements)
    })
    .await?;
    owner_sweep(owner).await?;
    use crate::gameplay_transport::item_move::{
        LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget,
    };
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::item_view::WorldTilePosition;
    let map = owner.bundle_map().ok_or("Rat map")?;
    let base = map.overlay.base();
    let index = {
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .loop_ground
                .current_for(&runtime, base)
                .is_none_or(|cached| cached.ground_entry(&item).is_none()),
            "retired Rat remains cached"
        );
        crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            owner.active_generation,
        )
    };
    let overlay = crate::gameplay_transport::loop_move::loop_ground(owner, base, index)
        .await
        .ok_or("Rat Ground overlay after retirement")?;
    assert!(
        overlay.ground_entry(&item).is_none(),
        "retired Rat remains visible"
    );
    let outcome = crate::gameplay_transport::loop_move::move_loop_item(
        owner,
        later_actor,
        crate::gameplay_transport::connection::UseCommand {
            command_id: later_command.command_id + 2,
            ..later_command
        },
        LoopMove {
            item: ItemKey::Instance(item),
            count: None,
            slot: None,
            target: LoopTarget::Ground(WorldTilePosition {
                x: corpse.position.x,
                y: corpse.position.y,
                floor: -corpse.position.floor,
            }),
        },
    )
    .await;
    assert_eq!(outcome, LoopMoveResult::Refused(LoopMoveRefusal::Stale));
    assert_eq!(transform_count(h, item).await?, 3);
    assert_eq!(retire_count(h).await?, expected_retirements);
    let handoffs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_decay_handoffs WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        handoffs,
        if successor_drag { 3 } else { 2 },
        "each floor move preserves its stage lineage once"
    );
    eprintln!(
        "RAT_CORPSE_ITEM_MOVE_REACHED inventory=NotPickupable floor=Moved handoffs={handoffs}"
    );
    Ok(())
}

async fn qualify_rat_ground_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: crate::foundation::ExactActorRef,
    command: crate::gameplay_transport::connection::UseCommand,
    item: [u8; 16],
    floor_destination: crate::foundation::MovementLocalPosition,
) -> TestResult {
    use crate::gameplay_transport::item_move::{ItemMoveStep, item_move};
    use crate::gameplay_transport::item_view::{ItemKey, ItemViewError, SessionItemView};
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
        encode_item_move_intent_for,
    };

    let key = ItemKey::Instance(item);
    let mut view = SessionItemView::resume(Default::default()).with_map_view();
    let source = view
        .map_view(&[key], |table| {
            table.handle(&key).ok_or(ItemViewError::Encode)
        })
        .map_err(debug)?;
    let selection = ItemMoveSelection {
        world_interaction: true,
        ..Default::default()
    };
    let pickup = encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::MainBackpack,
        },
        selection,
    )
    .map_err(debug)?;
    let refusal = item_move(owner, actor, command, &pickup, selection, false, &mut view).await;
    assert!(
        matches!(
            refusal,
            ItemMoveStep::Refused(
                ItemMoveOutcome::NotPickupable,
                oteryn_protocol_oteryn::refusal_detail::RefusalDetail::CannotPickup,
            )
        ),
        "Rat floor-only corpse inventory pickup: {refusal:?}"
    );
    let drag = encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                x: floor_destination.x,
                y: floor_destination.y,
                floor: floor_destination.floor,
            }),
        },
        selection,
    )
    .map_err(debug)?;
    let drag_command = crate::gameplay_transport::connection::UseCommand {
        command_id: command.command_id + 1,
        ..command
    };
    let moved = item_move(
        owner,
        actor,
        drag_command,
        &drag,
        selection,
        false,
        &mut view,
    )
    .await;
    assert!(
        matches!(moved, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
        "Rat floor-only corpse drag: {moved:?}"
    );
    let mut expected_cell = floor_destination.x.to_be_bytes().to_vec();
    expected_cell.extend_from_slice(&floor_destination.y.to_be_bytes());
    expected_cell.extend_from_slice(&floor_destination.floor.to_be_bytes());
    let moved_cell: Vec<u8> = sqlx::query_scalar(
        "SELECT spatial_position FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(moved_cell, expected_cell);
    Ok(())
}

const MAX_SWEEPS: usize = 8;

async fn sweep_until(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut observed: impl AsyncFnMut() -> TestResult<bool>,
) -> TestResult {
    for _ in 0..MAX_SWEEPS {
        owner_sweep(owner).await?;
        if observed().await? {
            return Ok(());
        }
    }
    Err("no committed corpse transform after bounded owner sweeps".into())
}

async fn owner_sweep(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    let wake = owner.states.spell_states.lock().await.owner_wake.clone();
    let swept = Arc::new(tokio::sync::Notify::new());
    let stop = oteryn_foundation::CancellationToken::new();
    wake.notify_one();
    tokio::time::timeout(Duration::from_secs(15), async {
        let cycle = DurabilityRoot::with_background_holder(
            SOURCE_OWNER_SWEEP_COMPLETE
                .scope(Arc::clone(&swept), owner.run_source_owner_cycles(&stop)),
        );
        let observe = async {
            swept.notified().await;
            stop.cancel();
        };
        super::fixture::join_two(cycle, observe).await;
    })
    .await
    .map_err(|_| "Channel owner did not complete the Item deadline sweep")?;
    Ok(())
}

pub(super) async fn set_corpse_age(h: &Harness, item: [u8; 16], age_ms: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let delta: i64 = sqlx::query_scalar(
        "SELECT materialized_at - floor(extract(epoch FROM clock_timestamp())*1000)::bigint + $2
         FROM game_item_mint_receipts WHERE item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .bind(age_ms)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE game_item_mint_receipts SET materialized_at = materialized_at - $2 WHERE item_instance_id = encode($1,'hex')::uuid")
        .bind(item.as_slice()).bind(delta).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_spell_field_temporal_schedules SET expires_at_unix_ms = expires_at_unix_ms - $2 WHERE item_instance_id = encode($1,'hex')::uuid")
        .bind(item.as_slice()).bind(delta).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn current_definition(h: &Harness, item: [u8; 16]) -> TestResult<String> {
    Ok(sqlx::query_scalar("SELECT definition_production_key FROM game_item_instances WHERE item_instance_id = encode($1,'hex')::uuid")
        .bind(item.as_slice()).fetch_one(&h.pool).await?)
}

async fn transform_count(h: &Harness, item: [u8; 16]) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_spell_field_temporal_receipts WHERE item_instance_id = encode($1,'hex')::uuid")
        .bind(item.as_slice()).fetch_one(&h.pool).await?)
}
pub(super) async fn restart_channel_owner(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
) -> TestResult<crate::foundation::ExactActorRef> {
    replace_channel_owner(
        owner,
        harness,
        crate::foundation::GameSessionId::decode(&id(110)).map_err(debug)?,
    )
    .await
}

pub(super) async fn restart_rat_session(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    session: crate::foundation::GameSessionId,
) -> TestResult<(
    crate::foundation::ExactActorRef,
    crate::durability::item_transfer::CurrentCharacterItemFence,
)> {
    crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?
        .run(|holder, _| {
            Box::pin(async move {
                sqlx::query("RESET ROLE").execute(&mut **holder).await?;
                Ok(())
            })
        })
        .await?;
    let actor = replace_channel_owner(owner, harness, session).await?;
    let updated = sqlx::query("UPDATE game_durability_reconnect_sessions SET scope_ownership_generation=$2::text::numeric
        WHERE game_session_id=encode($1,'hex')::uuid AND scope_ownership_generation=$2::text::numeric-1")
        .bind(session.as_bytes().as_slice()).bind(actor.scope_generation().get().to_string())
        .execute(&harness.pool).await?;
    assert_eq!(updated.rows_affected(), 1);
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    Ok((
        actor,
        crate::gameplay_transport::item_fence_of(current).ok_or("successor item fence")?,
    ))
}

async fn replace_channel_owner(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    session: crate::foundation::GameSessionId,
) -> TestResult<crate::foundation::ExactActorRef> {
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    use crate::foundation::admission_authority_publication::*;
    let scope = crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id);
    let predecessor = owner
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("scope predecessor")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2) ON CONFLICT DO NOTHING").bind(owner.world_id.as_bytes().as_slice()).bind(owner.channel_id.as_bytes().as_slice()).execute(&harness.pool).await?;
    let writer = RuntimeScopeAssignmentWriter::open(owner.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(replacement) = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes(
                sha2::Sha256::digest(predecessor.ownership_generation.to_be_bytes()).into(),
            ),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: harness.node.fact(),
            },
        })
        .await
        .map_err(debug)?
    else {
        return Err("scope replacement refused".into());
    };
    let generation = replacement.assignment.ownership_generation;
    assert_eq!(generation, predecessor.ownership_generation + 1);
    let publication_revision = replacement
        .fenced_publication_revision
        .ok_or("replacement runtime fence")?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
            .fetch_one(&harness.pool)
            .await?;
    let guards = crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(
        owner.root.clone(),
    );
    let mut change = guards
        .load(&[AdmissionAuthorityGuardKeyV1::Runtime(scope)])
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or("fenced Runtime guard")?;
    assert_eq!(change.publication_revision, publication_revision);
    change.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
        expected_publication_revision: publication_revision,
    };
    change.publication_revision += 1;
    change.source.source_revision += 1;
    change.source.decision_identity = format!("corpse-fixture-runtime-ready-{generation}");
    change.source.source_observed_at = now;
    let AdmissionAuthorityGuardStateV1::Runtime {
        ownership_generation,
        ready,
        ..
    } = &mut change.state
    else {
        return Err("Runtime guard shape".into());
    };
    assert_eq!(*ownership_generation, generation);
    *ready = true;
    let mut publisher = super::fresh_fixture::fresh::Source::new(now)?;
    publisher.rows = vec![change];
    let publication = AdmissionAuthorityPublicationV1::prepare(&publisher, now).map_err(debug)?;
    assert_eq!(
        owner
            .root
            .publish_runtime_readiness(&harness.node, &publication)
            .await
            .map_err(debug)?,
        crate::durability::admission_authority_guards::GuardPublicationDisposition::Applied
    );
    let fact = harness.node.fact();
    let mut runtime = owner.runtime.lock().await;
    let mut restarted = crate::foundation::ChannelRuntimeV1::from_committed_assignment(
        owner.world_id,
        owner.channel_id,
        fact.node_id(),
        fact.registration_revision(),
        generation,
        replacement.assignment.source_revision,
        &replacement.assignment.decision_identity,
        2,
        runtime.content_pin().clone(),
    )
    .map_err(debug)?;
    let reserved = restarted.reserve_fresh_session(session).map_err(debug)?;
    let peer = restarted.commit_fresh_session(reserved).map_err(debug)?;
    restarted
        .initialize_first_entry_position(peer)
        .map_err(debug)?;
    *runtime = restarted;
    drop(runtime);
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        &[11, 30],
        scope,
        generation,
        "policy-1",
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .map_err(debug)?;
    Ok(peer)
}

pub(super) async fn open_fresh_rat_while_holder_returns(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    children: i64,
) -> TestResult {
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::{FreshAdmissionAuthority, regression_routed_corpse_open},
        item_view::SessionItemView,
        session_ingress::{CommandAction, SessionCommandStream},
        world_spatial::{SessionVisibility, encode_visibility_snapshot},
    };
    use oteryn_protocol_oteryn::{
        item_view::{STATE_DOMAIN_OPEN_CONTAINER, decode_open_container},
        world_spatial_entities::{
            EntityDetail, EntityKind, decode_world_spatial_entities_snapshot_with_item_handles,
        },
    };

    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 15])
            .ok_or("corpse view capabilities")?;
    let actor = admitted.runtime_actor.ok_or("corpse opener")?;
    let channel = owner
        .observe_channel_entities(actor)
        .await
        .ok_or("kill projection")?;
    let mut visibility = SessionVisibility::with_objects(true);
    let mut view = SessionItemView::resume(admitted.continuity.item_view);
    let snapshot = visibility
        .snapshot(&channel, &mut |entities| {
            view.attach_spatial_handles(entities)
                .map_err(|_| oteryn_protocol_oteryn::world_spatial::WorldSpatialError::Malformed)
        })
        .map_err(debug)?;
    let (_, bytes) = encode_visibility_snapshot(&[4, 6], &snapshot).map_err(debug)?;
    let decoded =
        decode_world_spatial_entities_snapshot_with_item_handles(&bytes).map_err(debug)?;
    let handle = decoded
        .entities
        .iter()
        .filter(|entity| entity.kind == EntityKind::Corpse)
        .find_map(|entity| match entity.detail {
            EntityDetail::Object { item_handle, .. } => item_handle,
            _ => None,
        })
        .ok_or("visible Rat corpse handle")?;
    let mut items = Some(view);
    // The connection reserves the command before it routes a USE, and the route binds the
    // original wire to that reservation.
    let ingress = &owner.states.command_ingress;
    ingress.admit(admitted.game_session_id);
    let mut commands =
        SessionCommandStream::open(Some(ingress), &admitted).ok_or("command stream")?;
    assert!(matches!(
        commands.begin(
            admitted.continuity.next_command_id,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false,
        ),
        Ok(CommandAction::Execute)
    ));

    // The real owner cadence and USE share a holder. Keep it occupied for the first
    // dispatch poll, then return it through the same observed pass-completion path.
    owner.root.maintain_ready_once().await.map_err(debug)?;
    let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
        .map_err(debug)?;
    let open = regression_routed_corpse_open(owner, &mut admitted, handle, &mut items, visibility);
    tokio::pin!(open);
    let first_poll = tokio::select! {
        biased;
        result = &mut open => Some(result),
        () = std::future::ready(()) => None,
    };
    held.run(|_, _| Box::pin(async { Ok(()) }))
        .await
        .map_err(debug)?;
    let delta = match first_poll {
        Some(result) => result?,
        None => open.await?,
    };
    assert_eq!(delta.domain_id, STATE_DOMAIN_OPEN_CONTAINER);
    let opened = decode_open_container(&delta.payload).map_err(debug)?;
    assert_eq!(opened.container_handle, Some(handle));
    assert_eq!(i64::try_from(opened.entries.len())?, children);
    Ok(())
}

pub(super) const ROUND_SCENARIO: &str = "qengine-rewards-corpse-round";

/// Nearly as many corpses as a Channel may hold are due together and one of them refuses. One
/// round of the clock takes all the others away in time, and the refused one stays whole.
pub(super) async fn qualify_round(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    const CORPSES: u64 = 60;
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active native policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    for command in 62_000..62_000 + CORPSES {
        super::creature_death_fixtures::death(owner, admitted, "oteryn:creature.orc", command)
            .await?;
    }
    let scope = owner.runtime.lock().await.binding().runtime_scope();
    let schedule = owner
        .root
        .read_scoped_corpse_decay_schedule(owner.character, scope)
        .await
        .map_err(debug)?;
    let mut hunted: Vec<_> = schedule
        .corpses
        .iter()
        .map(|corpse| corpse.corpse_item_instance_id)
        .collect();
    assert_eq!(hunted.len(), usize::try_from(CORPSES)?);
    let before = retired_corpses(h, scope).await?;
    let mut tx = h.pool.begin().await?;
    for &corpse in &hunted {
        age_past_corpse_retirement(&mut tx, corpse).await?;
    }
    tx.commit().await?;
    // The corpses first change to their last stage, as in `retire_hunted_corpses`.
    let items: Vec<_> = hunted.iter().copied().map(Uuid::from_bytes).collect();
    // On this slow database all the stages together never fit into the time of one pass.
    sqlx::raw_sql(
        "CREATE FUNCTION fixture_slow_stage() RETURNS trigger
         LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(0.04); RETURN NEW; END; $$;
         CREATE TRIGGER fixture_slow_stage BEFORE INSERT ON game_spell_field_temporal_receipts
         FOR EACH ROW EXECUTE FUNCTION fixture_slow_stage();",
    )
    .execute(&h.pool)
    .await?;
    for _ in 0..CORPSES {
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = 0;
        owner.drain_source_item_deadlines().await;
        let ready: bool = sqlx::query_scalar(
            "SELECT bool_and(game_corpse_terminal_stage_ready(item)) FROM unnest($1::uuid[]) AS item",
        )
        .bind(&items)
        .fetch_one(&h.pool)
        .await?;
        if ready {
            break;
        }
    }
    sqlx::raw_sql(
        "DROP TRIGGER fixture_slow_stage ON game_spell_field_temporal_receipts;
         DROP FUNCTION fixture_slow_stage();",
    )
    .execute(&h.pool)
    .await?;
    let refused = hunted.remove(1);
    let contents: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_corpse_container_entries WHERE parent_item_instance_id=$1",
    )
    .bind(Uuid::from_bytes(refused))
    .fetch_one(&h.pool)
    .await?;
    let refuse = format!(
        "CREATE FUNCTION fixture_refuse_one_corpse() RETURNS trigger
         LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture corpse refuses retirement'; END; $$;
         CREATE TRIGGER fixture_refuse_one_corpse BEFORE INSERT ON game_item_decay_retire_receipts
         FOR EACH ROW WHEN (NEW.item_instance_id = '{}'::uuid)
         EXECUTE FUNCTION fixture_refuse_one_corpse();",
        Uuid::from_bytes(refused)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(refuse))
        .execute(&h.pool)
        .await?;
    let started = std::time::Instant::now();
    // A slow computer may need the rounds of the next seconds. The time below is the limit.
    for _ in 0..3 {
        owner.drain_due_corpses().await;
    }
    let took = started.elapsed();
    eprintln!("CORPSE_ROUND corpses={CORPSES} took={took:?}");
    assert_retired_corpses(h, scope, &before, &hunted).await?;
    assert!(
        took < Duration::from_secs(4),
        "the rounds and what is on its way at their ends: {took:?}"
    );
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_corpse_container_entries WHERE parent_item_instance_id=$1",
    )
    .bind(Uuid::from_bytes(refused))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(kept, contents, "a refused corpse keeps all that lies in it");
    let visible: Vec<_> = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .iter()
        .map(|corpse| corpse.item.item_instance_id)
        .collect();
    assert_eq!(visible, [refused]);
    let findings: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_custody_findings()")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(findings, 0);
    Ok(())
}

pub(super) const LIVENESS_SCENARIO: &str = "qengine-rewards-corpse-worker-liveness";

pub(super) async fn qualify_liveness(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::worker_liveness::{self, Disposition, Item, Observation, Violations};
    use std::cell::Cell;

    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active native policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    sqlx::raw_sql(
        "CREATE TABLE fixture_decay_refusal (item UUID NOT NULL);
         CREATE SEQUENCE fixture_decay_attempts;
         CREATE FUNCTION fixture_refuse_retirement() RETURNS trigger
         LANGUAGE plpgsql SECURITY DEFINER AS $$
         BEGIN
             IF NEW.lifecycle=2 AND EXISTS (SELECT 1 FROM public.fixture_decay_refusal
                                           WHERE item=NEW.item_instance_id) THEN
                 PERFORM pg_catalog.nextval('public.fixture_decay_attempts');
                 RAISE EXCEPTION 'fixture retirement refused' USING ERRCODE='23514';
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER fixture_refuse_retirement BEFORE UPDATE ON game_item_instances
         FOR EACH ROW EXECUTE FUNCTION fixture_refuse_retirement();",
    )
    .execute(&h.pool)
    .await?;

    let scope = owner.runtime.lock().await.binding().runtime_scope();
    let poison = Cell::new(None);
    let valid = Cell::new(None);
    let mut tick = 0;
    let violations = worker_liveness::exercise(
        4,
        async |item| {
            let command = match item {
                Item::Poison => 61000,
                Item::Valid => 61001,
            };
            super::creature_death_fixtures::death(owner, admitted, "oteryn:creature.orc", command)
                .await?;
            let corpses = owner.runtime.lock().await.visible_corpses();
            let id = corpses
                .iter()
                .map(|corpse| corpse.item.item_instance_id)
                .find(|id| Some(*id) != poison.get())
                .ok_or("missing new corpse")?;
            let mut transaction = h.pool.begin().await?;
            age_past_corpse_retirement(&mut transaction, id).await?;
            match item {
                Item::Poison => {
                    poison.set(Some(id));
                    sqlx::query("INSERT INTO fixture_decay_refusal VALUES ($1)")
                        .bind(Uuid::from_bytes(id))
                        .execute(&mut *transaction)
                        .await?;
                }
                Item::Valid => valid.set(Some(id)),
            }
            transaction.commit().await?;
            Ok(())
        },
        async || {
            super::maintain_ready(owner.root).await?;
            // The aged corpses reach their terminal stage before retirement, as in
            // `retire_hunted_corpses`.
            owner
                .states
                .spell_states
                .lock()
                .await
                .next_item_deadline_pass_us = 0;
            owner.drain_source_item_deadlines().await;
            if tick == 0 {
                let schedule = owner
                    .root
                    .read_scoped_corpse_decay_schedule(owner.character, scope)
                    .await?;
                assert_eq!(
                    schedule
                        .corpses
                        .first()
                        .map(|corpse| corpse.corpse_item_instance_id),
                    poison.get(),
                    "the refused entry must be first in retirement order"
                );
                super::maintain_ready(owner.root).await?;
            }
            tick += 1;
            owner.drain_corpse_deadlines().await;
            Ok(())
        },
        async || {
            let poison = Uuid::from_bytes(poison.get().ok_or("missing refused corpse")?);
            let valid = Uuid::from_bytes(valid.get().ok_or("missing valid corpse")?);
            let retired = retired_corpses(h, scope).await?;
            super::maintain_ready(owner.root).await?;
            let schedule = owner
                .root
                .read_scoped_corpse_decay_schedule(owner.character, scope)
                .await?;
            let attempts: i64 = sqlx::query_scalar(
                "SELECT CASE WHEN is_called THEN last_value ELSE 0 END FROM fixture_decay_attempts",
            )
            .fetch_one(&h.pool)
            .await?;
            Ok(Observation {
                poison: if retired.contains(&poison) {
                    Disposition::Completed
                } else if schedule.complete
                    && !schedule.corpses.iter().any(|corpse| {
                        corpse.corpse_item_instance_id == *poison.as_bytes()
                            && corpse
                                .decay_at_unix_ms
                                .is_some_and(|due| due <= schedule.database_now_unix_ms)
                    })
                {
                    Disposition::Parked
                } else {
                    Disposition::Pending
                },
                valid: if retired.contains(&valid) {
                    Disposition::Completed
                } else {
                    Disposition::Pending
                },
                poison_attempts: u64::try_from(attempts)?,
            })
        },
    )
    .await?;
    let attempts: bool = sqlx::query_scalar("SELECT is_called FROM fixture_decay_attempts")
        .fetch_one(&h.pool)
        .await?;
    assert!(
        attempts,
        "the real retirement writer must encounter the refusal"
    );
    worker_liveness::assert_allowlisted("decay-01", violations, Violations::POISON_PENDING);
    Ok(())
}

pub(super) async fn assert_first_corpse_open(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    identity: [u8; 16],
    children: usize,
) -> TestResult {
    use super::autowalk_fixtures::{read, send};
    use crate::durability::item_transfer::with_refused_first_corpse_read;
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::{
            ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
            serve_admitted,
        },
    };
    use oteryn_protocol_oteryn::{
        CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
        decode_state_delta, decode_wire_envelope,
        item_view::{
            CAPABILITY_ITEM_VIEW_MOVE_V1, STATE_DOMAIN_OPEN_CONTAINER, decode_open_container,
        },
        world_object::{
            COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_item_intent,
        },
        world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        world_spatial_entities::{
            CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityDetail,
            decode_world_spatial_entities_snapshot_with_item_handles,
        },
    };
    use tokio::io::AsyncWriteExt;

    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
        ],
    )
    .ok_or("corpse view capabilities")?;
    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = async {
        let mut handle = None;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                            let snapshot =
                                decode_world_spatial_entities_snapshot_with_item_handles(
                                    domain.payload,
                                )
                                .map_err(debug)?;
                            handle =
                                snapshot
                                    .entities
                                    .iter()
                                    .find_map(|entry| match entry.detail {
                                        EntityDetail::Object { item_handle, .. }
                                            if entry.entity.identity == identity =>
                                        {
                                            item_handle
                                        }
                                        _ => None,
                                    });
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let handle = handle.ok_or("published corpse handle")?;
        send(
            &mut client,
            command_id,
            COMMAND_TYPE_USE_INTENT,
            &encode_use_item_intent(handle),
        )
        .await?;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_use_result(reply.payload).map_err(debug)?,
                    UseDisposition::Committed,
                    "the first USE must open the corpse"
                );
                break;
            }
        }
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER {
                    let opened = decode_open_container(delta.payload).map_err(debug)?;
                    assert_eq!(opened.container_handle, Some(handle));
                    assert_eq!(opened.entries.len(), children);
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let serving = with_refused_first_corpse_read(Box::pin(serve_admitted(
        &mut server,
        admitted,
        owner,
        IDLE_LIVENESS,
    )));
    let ((end, injected), result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, drive),
    )
    .await?;
    result?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    assert!(
        injected,
        "the first issued corpse read returned the transient failure"
    );
    Ok(())
}
