use super::TestResult;
use super::house_balloon_fixtures::{Case, run_case};

#[test]
fn wooden_chair_rotation_follows_the_crystal_cycle() -> TestResult {
    // Crystal 201189f8 data/items/items.xml:4704–4719.
    check_cycle(
        "wooden_chair_rotation_follows_the_crystal_cycle",
        &[2358, 2359, 2360, 2361, 2358],
    )
}

#[test]
fn standing_mirror_rotation_follows_the_crystal_cycle() -> TestResult {
    // Crystal 201189f8 data/items/items.xml:4975–4982.
    check_cycle(
        "standing_mirror_rotation_follows_the_crystal_cycle",
        &[2453, 2454, 2453],
    )
}

#[test]
fn blue_headboard_rotation_follows_the_crystal_cycle() -> TestResult {
    // Crystal 201189f8 data/items/items.xml:60735–60744 and 60932–60941.
    check_cycle(
        "blue_headboard_rotation_follows_the_crystal_cycle",
        &[32473, 32491, 32473],
    )
}

fn check_cycle(name: &str, cycle: &[u32]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // The fixture runs every edge through the framed House rotation route and
    // checks the resulting definition, revision, custody and receipt in PostgreSQL.
    for (before, after) in cycle.iter().zip(cycle.iter().skip(1)) {
        run_case(Case::Decoration(*before, *after))?;
    }
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
