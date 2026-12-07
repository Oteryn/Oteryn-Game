use super::TestResult;

#[test]
fn rope_pull_lost_ack_recovers_on_real_resume() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("rope-pull-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| super::crystal_rope_pull::lost_ack_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "rope-pull lost-ack scenario panicked")?
        .map_err(Into::into)
}
