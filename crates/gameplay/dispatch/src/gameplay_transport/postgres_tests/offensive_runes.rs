use super::rune_use_bridge_fixtures::{Case, OffensiveTarget, run_case};
use super::{TestResult, fixture};

#[test]
fn rune_fixture_drops_its_database_after_serving_timeout() -> TestResult {
    use sqlx::Connection;
    use std::time::Duration;

    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let harness = fixture::Harness::create_with_admission_seed(
            admin.clone(),
            "rune_cleanup",
            true,
            false,
        )
        .await?;
        let database = harness.database.clone();
        let name: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&harness.pool)
            .await?;
        let mut admin = sqlx::PgConnection::connect(&admin).await?;
        let exists = "SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)";
        assert!(
            sqlx::query_scalar::<_, bool>(exists)
                .bind(&name)
                .fetch_one(&mut admin)
                .await?
        );

        let failure =
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(harness, async |_| {
                tokio::time::timeout(Duration::ZERO, std::future::pending::<()>()).await?;
                Ok(())
            })
            .await;
        let leaked = sqlx::query_scalar::<_, bool>(exists)
            .bind(&name)
            .fetch_one(&mut admin)
            .await?;
        if leaked {
            database.cleanup().await?;
        }
        assert!(matches!(
            failure,
            Err(error) if error.is::<tokio::time::error::Elapsed>()
        ));
        assert!(
            !leaked,
            "rune fixture database survived the serving timeout"
        );
        Ok(())
    })
}

#[test]
fn offensive_rune_use_dispatch_obeys_open_pvp_and_spends_only_on_hit() -> TestResult {
    scenario(3179, OffensiveTarget::Horizontal)
}

#[test]
fn committed_offensive_rune_keeps_result_through_reward_holder_expiry_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        super::rune_use_bridge_fixtures::run_case_with_reward_holder(
            admin,
            Case::OffensiveRune(3179, OffensiveTarget::Horizontal),
            true,
        )
        .await
    })
}

#[test]
fn offensive_rune_use_dispatch_refuses_six_tiles_north() -> TestResult {
    scenario(3179, OffensiveTarget::Vertical)
}

#[test]
fn stalagmite_empty_tile_six_north_is_too_far() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        run_case(
            admin,
            Case::OffensiveRune(3179, OffensiveTarget::VerticalEmpty),
        )
        .await
    })
}

#[test]
fn offensive_rune_use_dispatch_hits_the_bottom_visible_actor() -> TestResult {
    scenario(3179, OffensiveTarget::Stack)
}

#[test]
fn offensive_rune_use_dispatch_skips_native_invisibility_on_the_tile() -> TestResult {
    scenario(3179, OffensiveTarget::NativeHiddenStack)
}

#[test]
fn offensive_rune_use_dispatch_skips_the_hidden_top_player() -> TestResult {
    scenario(3179, OffensiveTarget::HiddenStack)
}

#[test]
fn offensive_rune_use_dispatch_bare_use_does_not_hit_a_stacked_creature() -> TestResult {
    scenario(3179, OffensiveTarget::Bare)
}

#[test]
fn offensive_rune_use_dispatch_casts_sudden_death() -> TestResult {
    scenario(3155, OffensiveTarget::Near)
}

#[test]
fn offensive_rune_use_dispatch_casts_icicle() -> TestResult {
    scenario(3158, OffensiveTarget::Near)
}

#[test]
fn offensive_rune_use_dispatch_casts_holy_missile() -> TestResult {
    scenario(3182, OffensiveTarget::Near)
}

#[test]
fn offensive_rune_use_dispatch_casts_fireball() -> TestResult {
    scenario(3189, OffensiveTarget::Near)
}

#[test]
fn offensive_rune_use_dispatch_casts_heavy_magic_missile() -> TestResult {
    scenario(3198, OffensiveTarget::Near)
}

#[test]
fn offensive_rune_use_dispatch_casts_lightest_missile() -> TestResult {
    scenario(21352, OffensiveTarget::Near)
}

fn scenario(item: u32, target: OffensiveTarget) -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            fixture::run(async move |admin| {
                run_case(admin, Case::OffensiveRune(item, target)).await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "offensive rune dispatch thread panicked")??;
    Ok(())
}
