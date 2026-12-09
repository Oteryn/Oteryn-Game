use super::TestResult;

#[test]
fn imbuement_lost_ack_recovers_on_real_resume() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("imbuement-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            super::imbuement_fixtures::lost_ack_scenario().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "imbuement lost-ack scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn imbuement_sequences_definitive_rollback_and_recovers_after_read_failure_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("imbuement-combined-fault".into())
        .stack_size(64 << 20)
        .spawn(|| super::imbuement_fixtures::combined_imbuement_fault().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "imbuement combined-fault scenario panicked")?
        .map_err(Into::into)
}
