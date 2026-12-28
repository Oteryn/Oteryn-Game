//! Spider Nest uses the real reset, Character fence and native death drain.
use super::spider_nest_fixtures::recipe;
use super::*;

#[test]
fn spider_nest_postgres_open_kills_claim_and_entry_limit() -> TestResult {
    scenario(true)
}

#[test]
fn spider_nest_postgres_sealed_day_refuses_entry_after_reload() -> TestResult {
    scenario(false)
}

fn scenario(active: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let exercise = || -> TestResult {
                let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
                let recipe = recipe()?;
                let epoch = (1..=32)
                    .find(|epoch| {
                        // The reset takes the nest's state from the daily recipe draw.
                        oteryn_gameplay_world_change::recipes::Selected::roll(
                            world.as_bytes(),
                            *epoch,
                        )
                        .is_ok_and(|recipes| {
                            recipes.active().any(|(family, variant)| {
                                family.key == recipe.key && variant.key == "open"
                            }) == active
                        })
                    })
                    .ok_or("selected reset")?;
                super::world_event_fixtures::scenario_with_native_deaths(
                    epoch,
                    "spider_nest",
                    active,
                )
            };
            exercise().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Spider Nest PostgreSQL thread")??;
    Ok(())
}
