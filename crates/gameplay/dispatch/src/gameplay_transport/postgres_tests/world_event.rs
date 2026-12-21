//! Real reset finalization -> admitted command bytes -> receipt -> result -> restart.
use super::world_event_fixtures::{scenario_run};

use super::*;

#[path = "client_e2e/w05b.rs"]
mod client_e2e_daily;
#[path = "client_e2e/w05d.rs"]
mod client_e2e_seasonal;

#[test]
fn world_event_postgres_real_dispatch_reset_restart_and_fences() -> TestResult {
    let started = std::time::Instant::now();
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            for epochs in [1, 2] {
                scenario(epochs).map_err(|e| e.to_string())?;
            }
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| "world event e2e panicked")??;
    eprintln!(
        "T94_DISPATCH_PG_EXECUTED reset/dispatch/restart elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

#[test]
fn flower_month_wire_replays_june_after_the_july_reset() -> TestResult {
    super::world_event_fixtures::scenario_client("Flower Month", "Flower Month")
}

#[test]
fn flower_month_reset_decision_is_active_in_june_only() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_run(2, Some("Flower Month"), false, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "seasonal reset query thread panicked")??;
    Ok(())
}

#[test]
fn w05d_halloween_calendar_reaches_real_reset_query_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_run(2, Some("Halloween"), false, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "seasonal reset query thread panicked")??;
    Ok(())
}

#[test]
fn world_event_christmas_with_three_changes_replies_within_wire_limit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("christmas-world-changes", || {
        scenario_run(1, Some("Christmas with three changes"), false, None)
    })
}

#[test]
fn w05d_christmas_real_npc_present_replay_and_permanent_claim() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_run(2, Some("Christmas"), false, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Christmas native NPC thread panicked")??;
    eprintln!(
        "W05D_CHRISTMAS_PG_EXECUTED elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

#[test]
fn w05d_cake_real_baker_burns_only_remaining_goal_and_replays() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_run(2, Some("A Piece of Cake"), false, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Cake native NPC thread panicked")??;
    eprintln!(
        "W05D_CAKE_BAKER_PG_EXECUTED elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

pub(super) fn scenario(epochs: u64) -> TestResult {
    scenario_run(epochs, None, false, None)
}
