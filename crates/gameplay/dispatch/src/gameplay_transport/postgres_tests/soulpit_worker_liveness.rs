use super::{TestResult, soulpit_shared_entry_fixtures::native::return_liveness_scenario};

#[test]
fn soulpit_worker_liveness_parks_unavailable_room_and_returns_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    return_liveness_scenario()
}
