//! Confirmation fence failures must leave a paid-travel quote consistent.

use super::fixture::{Harness, debug, id};
use super::npc_paid_travel_fixtures::{line, scenario_with_client, seed_bank};
use super::{ClientExercise, TestResult};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    newhaven_travel::{PAID_CONFIRMATION_BACKPACK, PAID_CONFIRMATION_FENCE},
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::future::Future;
use std::{sync::Arc, time::Duration};
use tokio::sync::Notify;

#[test]
fn npc_paid_travel_confirmation_retries_holder_and_records_arrival() -> TestResult {
    run("npc-paid-travel-holder", |h, owner, admitted| {
        Box::pin(confirm(h, owner, admitted, false, false))
    })
}

#[test]
fn npc_paid_travel_confirmation_reports_nontransient_fence_error() -> TestResult {
    run("npc-paid-travel-fence-error", |h, owner, admitted| {
        Box::pin(confirm(h, owner, admitted, true, false))
    })
}

#[test]
fn npc_paid_travel_backpack_checkout_timeout_keeps_confirmation() -> TestResult {
    run("npc-paid-travel-backpack-timeout", |h, owner, admitted| {
        Box::pin(confirm(h, owner, admitted, false, true))
    })
}

fn run(name: &'static str, exercise: ClientExercise) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, move || {
        scenario_with_client(false, false, Some(exercise))
    })
}

async fn confirm(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    missing_relation: bool,
    busy_backpack: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("travel actor")?;
    let session = admitted.game_session_id;
    let captain = {
        let runtime = owner.runtime.lock().await;
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|npc| runtime.npc_key(npc.actor) == Some("oteryn:npc.captain_bluebear"))
            .ok_or("captain")?;
        EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        }
    };
    let mut tx = h.pool.begin().await?;
    // Use the same isolated bank ledger seed as the live S10 client case.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
    )
    .execute(&mut *tx)
    .await?;
    seed_bank(&mut tx).await?;
    tx.commit().await?;
    let command = |command_id, item_fence| UseCommand {
        game_session_id: session,
        command_id,
        item_fence,
    };
    for (id, text) in [(6, "hi"), (7, "venore")] {
        let result = owner
            .npc_talk(
                actor,
                command(id, admitted.item_fence),
                NpcTalkIntent {
                    npc_actor: captain,
                    text: text.to_owned(),
                },
            )
            .await;
        assert_eq!(
            result.disposition,
            NpcIntentDisposition::Ok,
            "{}",
            line(&result)
        );
    }
    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("current fence")?
        .item_fence();
    let confirmation = owner.npc_talk(
        actor,
        command(8, Some(fence)),
        NpcTalkIntent {
            npc_actor: captain,
            text: "yes".to_owned(),
        },
    );
    if busy_backpack {
        let barrier = Arc::new((Notify::new(), Notify::new()));
        let mut attempt = std::pin::pin!(PAID_CONFIRMATION_BACKPACK.scope(
            Arc::clone(&barrier),
            crate::durability::DurabilityRoot::with_holder_owner(confirmation),
        ));
        tokio::select! {
            result = attempt.as_mut() => return Err(format!("confirmation finished before the backpack read: {}", line(&result)).into()),
            reached = tokio::time::timeout(Duration::from_secs(5), barrier.0.notified()) => reached?,
        }
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())
            .map_err(debug)?;
        barrier.1.notify_one();
        let refused = tokio::time::timeout(Duration::from_secs(5), attempt).await?;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert_eq!(refused.disposition, NpcIntentDisposition::RateLimited);
        assert!(!refused.unknown);
        let retry = owner
            .npc_talk(
                actor,
                command(8, Some(fence)),
                NpcTalkIntent {
                    npc_actor: captain,
                    text: "yes".into(),
                },
            )
            .await;
        assert_eq!(
            retry.disposition,
            NpcIntentDisposition::Ok,
            "{}",
            line(&retry)
        );
        eprintln!("PG_EXECUTED npc_paid_travel_backpack_checkout_timeout_keeps_confirmation");
        return Ok(());
    }
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let mut confirmation = std::pin::pin!(PAID_CONFIRMATION_FENCE.scope(
        Arc::clone(&barrier),
        crate::durability::DurabilityRoot::with_holder_owner(confirmation),
    ));
    // The captain cannot receive stolen gold. A blocked robbery receipt query
    // must not intercept this confirmation before it reaches the travel fence.
    let mut receipt_lock = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_bank_robbery_returns IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *receipt_lock)
        .await?;
    tokio::select! {
        result = confirmation.as_mut() => {
            return Err(format!("confirmation finished before the fence read: {}", line(&result)).into());
        }
        reached = tokio::time::timeout(Duration::from_secs(5), barrier.0.notified()) => reached?,
    }
    receipt_lock.rollback().await?;
    let result = if missing_relation {
        sqlx::query("ALTER TABLE game_character_roots RENAME TO travel_test_character_roots")
            .execute(&h.pool)
            .await?;
        barrier.1.notify_one();
        let result = tokio::time::timeout(Duration::from_secs(5), confirmation).await;
        sqlx::query("ALTER TABLE travel_test_character_roots RENAME TO game_character_roots")
            .execute(&h.pool)
            .await?;
        result?
    } else {
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())
            .map_err(debug)?;
        barrier.1.notify_one();
        let first =
            std::future::poll_fn(|cx| std::task::Poll::Ready(confirmation.as_mut().poll(cx))).await;
        assert!(
            first.is_pending(),
            "confirmation refused the busy fence holder"
        );
        assert!(owner.runtime.try_lock().is_ok());
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        tokio::time::timeout(Duration::from_secs(5), confirmation).await?
    };
    assert!(!result.unknown);
    let receipts: (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(arrived_at) FROM game_newhaven_travel_receipts
          WHERE game_session_id=encode($1,'hex')::uuid AND command_id=8",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    if missing_relation {
        assert_eq!(result.disposition, NpcIntentDisposition::Rejected);
        assert_eq!(line(&result), "I could not verify your request.");
        assert_eq!(receipts, (0, 0));
        let (balance, fees): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid),
                    (SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=8)",
        )
        .bind(id(40).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!((balance, fees), (200, 0));
    } else {
        assert_eq!(result.disposition, NpcIntentDisposition::Ok);
        assert_eq!(line(&result), "Set the sails!");
        assert_eq!(receipts, (1, 1));
    }
    assert!(!owner.states.newhaven_travel.held(session));
    Ok(())
}
