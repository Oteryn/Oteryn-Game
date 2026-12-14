//! Kroazur's sourced entrance and deadline through the native STEP owner.

use super::TestResult;

#[test]
fn kroazur_step_admission_cooldown_and_ejection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let callback = super::quest_world_callbacks_fixtures::callback(
                "threatened-dreams-kroazur-entry",
            ).map_err(|error| error.to_string())?;
            let entrance = callback.selector.native.ok_or("Kroazur source")?.position;
            super::quest_world_callbacks_fixtures::scenario(
                "threatened-dreams-kroazur-entry", entrance, false,
            ).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Kroazur STEP PostgreSQL thread")?
        .map_err(Into::into)
}
