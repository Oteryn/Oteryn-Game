//! I18 dispatch and PostgreSQL custody cases.
use super::TestResult;
use super::browse_field_fixtures::{Case, run_case};

#[test]
fn browse_field_postgres_drop_pickup_backpack_and_stale_handle_replay() -> TestResult {
    run_case(Case::Backpack)
}

#[test]
fn browse_field_postgres_pickup_carried_container_and_atomic_refusal() -> TestResult {
    run_case(Case::Nested)
}

#[test]
fn browse_field_postgres_ground_container_up_and_movement_close() -> TestResult {
    run_case(Case::Navigation)
}

#[test]
fn browse_field_postgres_seek_sees_items_beyond_map_stack_cut() -> TestResult {
    run_case(Case::Paging)
}

#[test]
fn browse_field_postgres_fresh_open_lists_physical_stack_lowest_first() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    run_case(Case::StackOrder)
}

#[test]
fn browse_field_postgres_distant_open_walks_and_retries_with_floor_and_path_refusals() -> TestResult
{
    run_case(Case::Autowalk)
}

#[test]
fn browse_field_postgres_retries_cancelled_ground_overlay_read() -> TestResult {
    run_case(Case::RetryGroundRead)
}
