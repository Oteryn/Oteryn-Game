//! The statistics count a kill whose settlement ends without the ordinary reward: the Soulpit
//! boss, and a death that has no reward row. Each of them ended before the only place that counted.
use super::fixture::{Harness, debug, run};
use super::pending_soulpit_kill_fixtures::queue_soulpit_boss_kill;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::analytics_spool::{AnalyticsSpool, StreamScope};
use crate::gameplay_transport::kill_reward::DrainOutcome;
use std::sync::Arc;

#[test]
fn a_soulpit_kill_is_counted_once_postgres() -> TestResult {
    case("kill_statistics_soulpit", false)
}

#[test]
fn a_kill_without_a_reward_row_is_counted_once_postgres() -> TestResult {
    case("kill_statistics_rowless", true)
}

fn case(name: &'static str, rowless: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| counted_once(admin, name, rowless).await)
    })
}

async fn counted_once(admin: String, name: &str, rowless: bool) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let session = deps.admitted.game_session_id;
    let mut owner = deps.owner(&h, &authority);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence read")?
        .ok_or("current fence")?;
    let (spool, drain) = AnalyticsSpool::bounded(StreamScope {
        world_id: fence.runtime_scope.world_id(),
        channel_id: owner.channel_id,
        node_id: owner.holder.fact().node_id(),
    })
    .ok_or("stream identity")?;
    owner.analytics_spool = Some(Arc::new(spool));
    queue_soulpit_boss_kill(&owner, &fence, deps.actor).await?;
    if rowless {
        owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .without_reward_rows();
    }
    let mut settled = false;
    for _ in 0..8 {
        settled = owner.drain_kill_rewards(session).await == DrainOutcome::Drained;
        if settled {
            break;
        }
        h.root.maintain_ready_once().await.map_err(debug)?;
    }
    assert!(settled, "the kill stays queued");
    let counts = drain
        .closed_minutes(true)
        .into_iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(counts.len(), 1, "one creature, and no loot: {counts:?}");
    assert_eq!(counts[0]["payload"]["creature_key"], "oteryn:creature.rat");
    assert_eq!(counts[0]["payload"]["count"], 1);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
