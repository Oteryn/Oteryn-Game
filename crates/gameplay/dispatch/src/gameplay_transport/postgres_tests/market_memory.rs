//! The Market of a Channel from memory: looks without the write connection, a stale offer that
//! another Channel took, and jobs that run while nobody looks.
use super::{TestResult, market_fixtures::scenario_with_market_memory};

#[test]
fn market_looks_need_no_write_connection_and_a_stale_offer_moves_nothing() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_with_market_memory().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "market memory scenario panicked")??;
    Ok(())
}
