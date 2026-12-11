use super::rune_use_bridge_fixtures::{Case, OffensiveTarget, run_case};
use super::{TestResult, fixture};

#[test]
fn rune_fixture_drops_its_database_after_serving_timeout() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    use super::rune_use_bridge_fixtures::RUNE_SERVING_TIMEOUT;
    use sqlx::Connection;
    use std::cell::{Cell, RefCell};

    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        RUNE_SERVING_TIMEOUT
            .scope((RefCell::new(None), Cell::new(false)), async {
                let failure = run_case(
                    admin.clone(),
                    Case::OffensiveRune(3179, OffensiveTarget::Horizontal),
                )
                .await;
                let name = RUNE_SERVING_TIMEOUT
                    .with(|(name, _)| name.take())
                    .ok_or("shared rune fixture never opened its database")?;
                let mut admin = sqlx::PgConnection::connect(&admin).await?;
                let leaked = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)",
                )
                .bind(&name)
                .fetch_one(&mut admin)
                .await?;
                if leaked {
                    // Clean up after the red control. PostgreSQL quotes the identifier.
                    let drop_database: String = sqlx::query_scalar(
                        "SELECT format('DROP DATABASE %I WITH (FORCE)', $1::text)",
                    )
                    .bind(&name)
                    .fetch_one(&mut admin)
                    .await?;
                    sqlx::query(sqlx::AssertSqlSafe(drop_database))
                        .execute(&mut admin)
                        .await?;
                }
                assert!(
                    RUNE_SERVING_TIMEOUT.with(|(_, reached)| reached.get()),
                    "the rune reply must reach the fixture peer before it stalls"
                );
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
            .await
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
        run_case(admin, Case::OffensiveRune(3179, OffensiveTarget::VerticalEmpty)).await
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
