use oteryn_protocol_oteryn::cyclopedia_tracker::{
    COMMAND_TYPE_BOSSTIARY_TRACKER, MAX_TRACKED, TrackerAction, TrackerEntry, TrackerRequest,
    TrackerSnapshot,
};

use super::bosstiary_fixtures::{death, settle};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FreshAdmissionAuthority},
};

const BOSS: &str = "oteryn:creature.ferumbras";

async fn with_tracker(
    admin: String,
    name: &str,
    scenario: impl AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        CurrentCharacterGameplayFence,
    ) -> TestResult,
) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "f_p22b", false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let (controller, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        admitted.world_id,
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    );
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active content")?);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("session")?;
    admitted.continuity.connection_generation = fence.connection_generation.get();
    admitted.item_fence = Some(fence.item_fence());
    scenario(&h, &owner, admitted, fence).await?;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn tracker(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: TrackerRequest,
) -> Option<TrackerSnapshot> {
    owner
        .cyclopedia_tracker(admitted, COMMAND_TYPE_BOSSTIARY_TRACKER, request)
        .await
        .ok()
        .flatten()
}

fn change(action: TrackerAction, key: &str) -> TrackerRequest {
    TrackerRequest::Change {
        action,
        creature_key: key.into(),
    }
}

async fn seed_kills(h: &Harness, key: &str, count: u32) -> TestResult {
    sqlx::query("INSERT INTO game_character_bosstiary_progress (character_id, boss_key, kill_count) VALUES (encode($1,'hex')::uuid,$2,$3) ON CONFLICT (character_id,boss_key) DO UPDATE SET kill_count=EXCLUDED.kill_count")
        .bind(id(41).as_slice()).bind(key).bind(i64::from(count)).execute(&h.pool).await?;
    Ok(())
}

async fn membership(h: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT creature_key FROM game_character_cyclopedia_tracker WHERE character_id=encode($1,'hex')::uuid AND tracker_kind=2 ORDER BY creature_key")
        .bind(id(41).as_slice()).fetch_all(&h.pool).await?)
}

#[test]
fn bosstiary_add_over_snapshot_capacity_rolls_back_membership() -> TestResult {
    let name = "bosstiary_add_over_snapshot_capacity_rolls_back_membership";
    scenario_thread::run_async(async move |admin| {
        with_tracker(
            admin,
            name,
            bosstiary_add_over_snapshot_capacity_rolls_back_membership_case,
        )
        .await
    })
}

async fn bosstiary_add_over_snapshot_capacity_rolls_back_membership_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    _fence: CurrentCharacterGameplayFence,
) -> TestResult {
    seed_kills(h, BOSS, 1).await?;
    // Retired memberships still occupy the Bosstiary wire entry budget.
    let keys: Vec<_> = (0..MAX_TRACKED)
        .map(|n| format!("fixture:boss_{n:04}"))
        .collect();
    sqlx::query("INSERT INTO game_character_cyclopedia_tracker (character_id, tracker_kind, creature_key) SELECT encode($1,'hex')::uuid,2,key FROM unnest($2::text[]) AS key")
.bind(id(41).as_slice()).bind(&keys).execute(&h.pool).await?;
    assert_eq!(
        tracker(owner, admitted, change(TrackerAction::Add, BOSS)).await,
        None
    );
    assert_eq!(membership(h).await?, keys);

    // Releasing one slot admits the same known, credited boss.
    sqlx::query("DELETE FROM game_character_cyclopedia_tracker WHERE character_id=encode($1,'hex')::uuid AND tracker_kind=2 AND creature_key=$2")
.bind(id(41).as_slice()).bind(&keys[0]).execute(&h.pool).await?;
    assert_boss(tracker(owner, admitted, change(TrackerAction::Add, BOSS)).await);
    Ok(())
}

fn assert_boss(snapshot: Option<TrackerSnapshot>) {
    assert_eq!(
        snapshot,
        Some(TrackerSnapshot {
            boss: true,
            entries: vec![TrackerEntry {
                creature_key: BOSS.into(),
                kill_count: 1,
                thresholds: [1, 3, 5],
                completed: false
            }],
        })
    );
}

#[test]
fn stale_character_lease_cannot_add_or_remove_credited_boss() -> TestResult {
    let name = "stale_character_lease_cannot_add_or_remove_credited_boss";
    scenario_thread::run_async(async move |admin| {
        with_tracker(
            admin,
            name,
            stale_character_lease_cannot_add_or_remove_credited_boss_case,
        )
        .await
    })
}

async fn stale_character_lease_cannot_add_or_remove_credited_boss_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    fence: CurrentCharacterGameplayFence,
) -> TestResult {
    seed_kills(h, BOSS, 1).await?;
    let mut stale = admitted;
    let mut stale_fence = fence.item_fence();
    stale_fence.character_lease_generation -= 1;
    stale.item_fence = Some(stale_fence);
    assert_eq!(
        tracker(owner, stale, change(TrackerAction::Add, BOSS)).await,
        None
    );
    assert!(membership(h).await?.is_empty());

    assert_boss(tracker(owner, admitted, change(TrackerAction::Add, BOSS)).await);
    assert_eq!(
        tracker(owner, stale, change(TrackerAction::Remove, BOSS)).await,
        None
    );
    assert_eq!(membership(h).await?, [BOSS]);
    Ok(())
}

#[test]
fn lost_boss_add_reply_and_reconnect_replay_keep_one_membership_and_one_kill() -> TestResult {
    let name = "lost_boss_add_reply_and_reconnect_replay_keep_one_membership_and_one_kill";
    scenario_thread::run_async(async move |admin| {
        with_tracker(
            admin,
            name,
            lost_boss_add_reply_and_reconnect_replay_keep_one_membership_and_one_kill_case,
        )
        .await
    })
}

async fn lost_boss_add_reply_and_reconnect_replay_keep_one_membership_and_one_kill_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    fence: CurrentCharacterGameplayFence,
) -> TestResult {
    let boss = owner.reward_table().boss(BOSS).ok_or("boss metadata")?;
    let facts = death(&mut *owner.runtime.lock().await, fence)?;
    settle(owner, facts, boss).await?;
    let add = || change(TrackerAction::Add, BOSS);
    // Lose the acknowledgement at the authority boundary. Synchronize on
    // the committed row before replaying the command across the handoff.
    drop(tracker(owner, admitted, add()).await);
    assert_eq!(membership(h).await?, [BOSS]);
    settle(owner, facts, boss).await?;
    let mut reconnect = h.pool.begin().await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *reconnect)
        .await?;
    let changed = sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid")
    .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&mut *reconnect).await?;
    assert_eq!(changed.rows_affected(), 1);
    let replay = tracker(owner, admitted, add());
    tokio::pin!(replay);
    tokio::select! {
        result = &mut replay => return Err(format!("Add completed before the reconnect committed: {result:?}").into()),
        blocked = tokio::time::timeout(std::time::Duration::from_secs(5), wait_for_blocked_replay(h, blocker)) => blocked??,
    }
    reconnect.commit().await?;
    assert_eq!(
        replay.await,
        None,
        "the superseded connection cannot replay Add"
    );
    assert_eq!(
        tracker(owner, admitted, change(TrackerAction::Remove, BOSS)).await,
        None
    );
    assert_eq!(membership(h).await?, [BOSS]);

    let mut reconnected = admitted;
    let current = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "reconnect fence")?
        .ok_or("reconnected session")?;
    assert_eq!(
        current.connection_generation.get(),
        fence.connection_generation.get() + 1
    );
    reconnected.continuity.connection_generation = current.connection_generation.get();
    reconnected.item_fence = Some(current.item_fence());
    assert_boss(tracker(owner, reconnected, add()).await);
    assert_eq!(membership(h).await?, [BOSS]);
    let (kills, points, receipts): (i64, i64, i64) = sqlx::query_as("SELECT kill_count, boss_points, (SELECT count(*) FROM game_character_bosstiary_kill_receipts WHERE character_id=p.character_id) FROM game_character_bosstiary_progress p WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2")
.bind(id(41).as_slice()).bind(BOSS).fetch_one(&h.pool).await?;
    assert_eq!((kills, points, receipts), (1, 10, 1));
    Ok(())
}

async fn wait_for_blocked_replay(h: &Harness, blocker: i32) -> TestResult {
    loop {
        let waiting: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
        )
        .bind(blocker)
        .fetch_one(&h.pool)
        .await?;
        if waiting {
            return Ok(());
        }
        tokio::task::yield_now().await;
    }
}

#[test]
fn bosstiary_snapshots_order_bosses_and_complete_each_category_at_mastery() -> TestResult {
    let name = "bosstiary_snapshots_order_bosses_and_complete_each_category_at_mastery";
    scenario_thread::run_async(async move |admin| {
        with_tracker(
            admin,
            name,
            bosstiary_snapshots_order_bosses_and_complete_each_category_at_mastery_case,
        )
        .await
    })
}

async fn bosstiary_snapshots_order_bosses_and_complete_each_category_at_mastery_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    _fence: CurrentCharacterGameplayFence,
) -> TestResult {
    // Crystal 201189f8 src/io/io_bosstiary.hpp:52-56 and
    // src/server/network/protocol/protocolgame.cpp:3171-3209. The canonical-key
    // row order follows the Oteryn cyclopedia-tracker-v1 contract.
    let categories = [
        ("oteryn:creature.abyssador", [5, 20, 60]),
        ("oteryn:creature.black_knight", [25, 100, 300]),
        (BOSS, [1, 3, 5]),
    ];
    for (key, thresholds) in categories.into_iter().rev() {
        seed_kills(h, key, thresholds[2] - 1).await?;
        assert!(
            tracker(owner, admitted, change(TrackerAction::Add, key))
                .await
                .is_some(),
            "{key}"
        );
    }
    for completed in [false, true] {
        let mut entries = Vec::new();
        for (key, thresholds) in categories {
            let kill_count = thresholds[2] - u32::from(!completed);
            seed_kills(h, key, kill_count).await?;
            entries.push(TrackerEntry {
                creature_key: key.into(),
                kill_count,
                thresholds,
                completed,
            });
        }
        assert_eq!(
            tracker(owner, admitted, TrackerRequest::Read).await,
            Some(TrackerSnapshot {
                boss: true,
                entries
            })
        );
    }
    Ok(())
}
