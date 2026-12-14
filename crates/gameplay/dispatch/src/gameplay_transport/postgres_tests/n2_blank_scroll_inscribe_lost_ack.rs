use super::TestResult;

#[test]
fn n2_blank_scroll_inscribe_lost_ack_replays_once_after_authenticated_successor_admission(
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("n2-blank-scroll-inscribe-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            super::imbuement_fixtures::inscribe_lost_ack_scenario()
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "blank-scroll Inscribe lost-ack scenario panicked")?
        .map_err(Into::into)
}
