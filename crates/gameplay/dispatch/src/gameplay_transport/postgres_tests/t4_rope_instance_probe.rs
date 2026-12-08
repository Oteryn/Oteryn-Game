use super::TestResult;

#[test]
fn instance_target_rope_probe_exhaustion_reports_exhausted_on_the_wire_use() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| {
            super::fixture::run(async |admin| {
                crate::gameplay_transport::item_craft::rope::ROPE_INSTANCE_PROBE_BUSY
                    .scope(
                        std::cell::Cell::new(true),
                        super::vertical_move_fixtures::agent_rope(
                            admin,
                            "oteryn:item.tibia.i3003",
                            386,
                            super::vertical_move_fixtures::RopeUse::GroundHandle,
                        ),
                    )
                    .await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "instance-target rope contention dispatch panicked")?
        .map_err(Into::into)
}
