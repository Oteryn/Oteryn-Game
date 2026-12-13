//! A second Tibiadrome participant's Enter while a battle prepares: joins from the
//! gathering area, refused (never disconnected) elsewhere in the hall.
use super::{
    TestResult,
    reaudit_arena_lifecycle_fixtures::{Physical, physical_context},
};

fn join_from(distance: i32, marker: &'static str) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            physical_context(0, false, false, Physical::Join(distance))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Drome join scenario panicked")??;
    eprintln!("{marker}");
    Ok(())
}

#[test]
fn drome_join_distance_postgres_second_participant_within_three_tiles_joins() -> TestResult {
    join_from(3, "DROME_JOIN_DISTANCE_3_POSTGRES_CASE_COMPLETED")
}

#[test]
fn drome_join_distance_postgres_second_participant_four_tiles_away_is_refused() -> TestResult {
    join_from(4, "DROME_JOIN_DISTANCE_4_POSTGRES_CASE_COMPLETED")
}

#[test]
fn drome_join_distance_postgres_second_participant_five_tiles_away_is_refused() -> TestResult {
    join_from(5, "DROME_JOIN_DISTANCE_5_POSTGRES_CASE_COMPLETED")
}
