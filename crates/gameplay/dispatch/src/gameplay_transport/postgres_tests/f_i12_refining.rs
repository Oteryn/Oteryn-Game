//! I12 refusal and reference parity through the composed USE owner.
use crate::bestiary_postgres_harness as postgres_fixture;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, ExactActorRef, GameSessionId, NodeId, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use postgres_fixture::{Harness, TestResult, configured_admin, debug, id, item_fence};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::time::Duration;
use tokio::sync::Mutex;

// The existing fixture calls its parent module's `run` with the live owner.
#[allow(
    clippy::duplicate_mod,
    reason = "the private mining fixture dispatches to its parent module's scenario"
)]
#[path = "mining/fixture.rs"]
mod fixture;
#[allow(
    dead_code,
    reason = "only the shared runtime-role setup is needed here"
)]
#[allow(
    clippy::duplicate_mod,
    reason = "the reused mining fixture requires its sibling runtime-role hook"
)]
#[path = "mining/restart.rs"]
mod restart;

#[derive(Clone, Copy)]
enum Case {
    MissingBackpack,
    ForgedTarget,
    ControlLost,
    DeadActor,
    SupersededWriter,
    StorageUnavailable,
    RollBoundaries,
}

thread_local! {
    static CASE: Cell<Case> = const { Cell::new(Case::MissingBackpack) };
}

fn postgres_case(case: Case, name: &str) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            CASE.set(case);
            postgres_fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(fixture::scenario(admin, false))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I12 scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

#[test]
fn i12_missing_backpack_refuses_without_spending_items() -> TestResult {
    postgres_case(
        Case::MissingBackpack,
        "i12_missing_backpack_refuses_without_spending_items",
    )
}

#[test]
fn i12_forged_target_refuses_without_spending_items() -> TestResult {
    postgres_case(
        Case::ForgedTarget,
        "i12_forged_target_refuses_without_spending_items",
    )
}

#[test]
fn i12_control_lost_actor_cannot_refine() -> TestResult {
    postgres_case(Case::ControlLost, "i12_control_lost_actor_cannot_refine")
}

#[test]
fn i12_unavailable_storage_refuses_without_spending_items() -> TestResult {
    postgres_case(
        Case::StorageUnavailable,
        "i12_unavailable_storage_refuses_without_spending_items",
    )
}

#[test]
fn i12_dead_actor_cannot_refine() -> TestResult {
    postgres_case(Case::DeadActor, "i12_dead_actor_cannot_refine")
}

#[test]
fn i12_only_the_new_generation_refines_after_the_writer_is_blocked() -> TestResult {
    postgres_case(
        Case::SupersededWriter,
        "i12_only_the_new_generation_refines_after_the_writer_is_blocked",
    )
}

#[test]
fn i12_donor_roll_boundaries_refine_one_stone_and_keep_the_pick() -> TestResult {
    postgres_case(
        Case::RollBoundaries,
        "i12_donor_roll_boundaries_refine_one_stone_and_keep_the_pick",
    )
}

async fn run(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
    _: bool,
) -> TestResult {
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session(session)
            .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("I12 item fence")?;
    let use_command = |command_id, fence: CurrentCharacterItemFence| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence),
    };
    let pick_key = oteryn_gameplay_items::mining::PICK;
    let pick = index
        .definition_ref(
            "Item",
            pick_key,
            index.revision(pick_key).ok_or("pick revision")?,
        )
        .ok_or("pick definition reference")?;
    let intent = UseIntent {
        target: UseTarget::ItemByDefinition(pick),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(4_u64.try_into()?)),
        use_with_position: None,
    };
    let attempt = |command_id, fence, target: Option<[u8; 16]>| {
        owner.use_pick(
            actor,
            use_command(command_id, fence),
            intent.clone(),
            None,
            target.map(ItemKey::Instance),
        )
    };
    let case = CASE.get();
    if matches!(case, Case::RollBoundaries) {
        let native = owner
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .ok_or("native content")?;
        let root = GameplayDecisionRoot::from_bytes(native.source_digest());
        // Crystal 201189f8, data-global/scripts/lib/register_actions.lua:614-628.
        // Each interval includes both endpoints, with one stone consumed and the pick retained.
        for (command_id, (roll, output)) in (1..).zip([
            (1, 3043),
            (2, 3031),
            (6, 3031),
            (7, 3035),
            (51, 3035),
            (52, 3028),
            (100, 3028),
        ]) {
            let stone = seed_stone(harness, &root, roll).await?;
            let before = output_quantity(harness, output).await?;
            let result = attempt(command_id, fence, Some(stone))
                .await
                .ok_or("missing USE reply")?;
            assert_eq!(result.disposition, UseDisposition::Committed, "roll {roll}");
            let persisted: (i16, String) = sqlx::query_as(
                "SELECT p.percentile, u.flask_definition_production_key
                 FROM game_pick_refinements p JOIN game_item_use_records u USING (transaction_id)
                 WHERE u.command_id=$1",
            )
            .bind(i64::try_from(command_id)?)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(persisted, (roll, format!("oteryn:item.tibia.i{output}")));
            assert_eq!(output_quantity(harness, output).await?, before + 1);
            assert_eq!(quantity(harness, stone).await?, 1);
            assert_eq!(quantity(harness, id(100)).await?, 1);
        }
        assert_eq!(progress(harness).await?, 7);
        return Ok(());
    }

    if matches!(case, Case::SupersededWriter) {
        use crate::durability::item_mint_audit::TYPE2_AUDIT_ACTIVATION_FENCE;
        let mut blocker = harness.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(TYPE2_AUDIT_ACTIVATION_FENCE)
            .execute(&mut *blocker)
            .await?;
        let mut old = std::pin::pin!(attempt(901, fence, Some(id(110))));
        tokio::select! {
            result = &mut old => return Err(format!("USE finished before its writer blocked: {result:?}").into()),
            blocked = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                         WHERE $1 = ANY(pg_blocking_pids(pid))
                         AND query = 'SELECT pg_advisory_xact_lock_shared($1)')",
                    ).bind(pid).fetch_one(&harness.pool).await?;
                    if blocked {
                        return Ok::<(), sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            }) => blocked??,
        }
        let mut current = fence;
        let generation = fence.connection_generation.get() + 1;
        current.connection_generation =
            crate::foundation::ConnectionGeneration::new(generation).map_err(debug)?;
        // Reconnect replaces the transport generation of this durable GameSession.
        super::set_receipt_replay_generation(&harness.pool, fence, generation).await?;
        blocker.commit().await?;
        assert_eq!(
            old.await.ok_or("old USE reply")?.disposition,
            UseDisposition::Rejected
        );
        assert_eq!(quantity(harness, id(110)).await?, 2);
        assert_eq!(progress(harness).await?, 0);
        assert_eq!(
            attempt(901, current, Some(id(110)))
                .await
                .ok_or("successor USE reply")?
                .disposition,
            UseDisposition::Committed
        );
        let receipt_generation: String = sqlx::query_scalar(
            "SELECT expected_session_generation::text FROM game_item_use_records",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(receipt_generation, generation.to_string());
        assert_eq!(
            attempt(901, current, None)
                .await
                .ok_or("replayed USE reply")?
                .disposition,
            UseDisposition::Committed
        );
        assert_eq!(harness.count("game_pick_refinements").await?, 1);
        assert_eq!(quantity(harness, id(110)).await?, 1);
        assert_eq!(quantity(harness, id(100)).await?, 1);
        assert_eq!(progress(harness).await?, 1);
        return Ok(());
    }

    let (target, expected) = match case {
        Case::MissingBackpack => {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let deleted = sqlx::query("DELETE FROM game_item_container_slots")
                .execute(&mut *tx)
                .await?;
            assert_eq!(deleted.rows_affected(), 1);
            tx.commit().await?;
            (Some(id(110)), UseDisposition::StaleState)
        }
        Case::ForgedTarget => (Some(id(111)), UseDisposition::StaleState),
        Case::ControlLost => {
            owner
                .runtime
                .lock()
                .await
                .record_control_loss(
                    actor,
                    session,
                    crate::foundation::ControlLossMark {
                        epoch: 1,
                        grace_deadline: i64::MAX,
                    },
                )
                .map_err(debug)?;
            (Some(id(110)), UseDisposition::Rejected)
        }
        Case::DeadActor => {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                owner.owner_now().get(),
            );
            states
                .apply_creature_damage_native(&runtime, actor, session, u32::MAX, now)
                .ok_or("lethal damage")?;
            assert!(states.is_dead(actor));
            (Some(id(110)), UseDisposition::Rejected)
        }
        Case::StorageUnavailable => {
            sqlx::query("ALTER TABLE game_pick_refinements RENAME TO i12_unavailable_refinements")
                .execute(&harness.pool)
                .await?;
            (Some(id(110)), UseDisposition::Rejected)
        }
        Case::RollBoundaries | Case::SupersededWriter => {
            return Err("unexpected refusal case".into());
        }
    };
    let result = attempt(1, fence, target).await;
    if matches!(case, Case::StorageUnavailable) {
        sqlx::query("ALTER TABLE i12_unavailable_refinements RENAME TO game_pick_refinements")
            .execute(&harness.pool)
            .await?;
    }
    assert_eq!(result.ok_or("missing USE refusal")?.disposition, expected);
    assert_eq!(quantity(harness, id(100)).await?, 1);
    assert_eq!(quantity(harness, id(110)).await?, 2);
    assert_eq!(harness.count("game_pick_refinements").await?, 0);
    assert_eq!(harness.count("game_item_use_records").await?, 0);
    assert_eq!(progress(harness).await?, 0);
    Ok(())
}

async fn seed_stone(
    harness: &Harness,
    root: &GameplayDecisionRoot,
    roll: i16,
) -> TestResult<[u8; 16]> {
    let mut found = None;
    for candidate in 1_u16..=u16::MAX {
        let mut stone = id(110);
        stone[..2].copy_from_slice(&roll.to_be_bytes());
        stone[2..4].copy_from_slice(&candidate.to_be_bytes());
        let digest = Sha256::new()
            .chain_update(b"oteryn.pick.refine.v1")
            .chain_update(stone)
            .chain_update(2_u32.to_be_bytes())
            .finalize();
        let occurrence = DecisionOccurrenceId::from_bytes(digest[..16].try_into()?);
        let draw =
            deterministic_decision_u64(root, occurrence, "pick.refine.draw", 0).map_err(debug)?;
        if draw % 100 + 1 == u64::try_from(roll)? {
            found = Some(stone);
            break;
        }
    }
    let stone = found.ok_or("no fixture stone for requested roll")?;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_instances
         (item_instance_id,world_id,definition_family,definition_production_key,
          definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         SELECT encode($1,'hex')::uuid, world_id, definition_family, definition_production_key,
                definition_revision_ref, quantity, lifecycle, encode($1,'hex')::uuid
         FROM game_item_instances WHERE item_instance_id=encode($2,'hex')::uuid",
    )
    .bind(stone.as_slice())
    .bind(id(110).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_nested_entries
         (item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
         SELECT encode($1,'hex')::uuid,world_id,parent_item_instance_id,$3,placed_transaction_id
         FROM game_item_nested_entries WHERE item_instance_id=encode($2,'hex')::uuid",
    )
    .bind(stone.as_slice())
    .bind(id(110).as_slice())
    .bind(i64::from(roll) + 2)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(stone)
}

async fn output_quantity(harness: &Harness, output: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
         WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(format!("oteryn:item.tibia.i{output}"))
    .fetch_one(&harness.pool)
    .await?)
}

async fn quantity(harness: &Harness, item: [u8; 16]) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item.as_slice())
    .fetch_one(&harness.pool)
    .await?)
}

async fn progress(harness: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(progress),0)::bigint FROM game_character_achievement_progress
         WHERE achievement_key='oteryn:achievement/petrologist'",
    )
    .fetch_one(&harness.pool)
    .await?)
}
