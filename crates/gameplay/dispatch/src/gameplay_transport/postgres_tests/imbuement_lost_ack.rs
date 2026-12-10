use super::TestResult;

#[test]
fn shrine_imbuement_parked_writer_then_failed_target_read_refuses_on_same_socket_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "imbuement-parked-writer",
        super::imbuement_fixtures::imbuement_parked_writer_target_read_failure,
    )
}

#[test]
fn shrine_imbuement_sequences_an_initial_receipt_read_error_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "imbuement-prewrite", super::imbuement_fixtures::imbuement_prewrite_read_failure,
    )
}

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
