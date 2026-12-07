use super::TestResult;

#[test]
fn timed_item_lost_ack_recovers_on_real_resume() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("timed-item-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            super::timed_item::timed_item_lost_ack_scenario()
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "timed-item lost-ack scenario panicked")?
        .map_err(Into::into)
}
