use super::TestResult;

#[test]
fn quick_loot_lost_ack_recovers_on_real_resume() -> TestResult {
    std::thread::Builder::new()
        .name("quick-loot-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| super::quick_loot::lost_ack_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "quick-loot lost-ack scenario panicked")?
        .map_err(Into::into)
}
