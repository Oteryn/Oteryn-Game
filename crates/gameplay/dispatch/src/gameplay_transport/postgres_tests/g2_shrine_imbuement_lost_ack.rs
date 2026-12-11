use super::TestResult;

/// The shared fixture drives the production Imbuement ingress, deliberately drops the
/// post-COMMIT result, rejects forged recovery evidence, and admits a signed successor.
#[test]
fn shrine_apply_lost_ack_replays_once_with_exact_slots_materials_and_charge() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("g2-shrine-apply-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            super::imbuement_fixtures::lost_ack_scenario().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "shrine Apply lost-ack scenario panicked")?
        .map_err(Into::into)
}
