use super::TestResult;

#[test]
fn n2_shrine_clear_lost_ack_replays_once_after_authenticated_successor_admission() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("n2-shrine-clear-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            super::imbuement_fixtures::clear_lost_ack_scenario()
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "shrine Clear lost-ack scenario panicked")?
        .map_err(Into::into)
}
