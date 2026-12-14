//! Fund and settle Guild wars through the admitted command stream.
use super::{TestResult, guild_war_fixtures::threaded_scenario};

#[test]
fn guild_war_escrow_refuses_unfunded_acceptance_and_settles_refunds_and_timeout() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    threaded_scenario(false, true)?;
    eprintln!("POSTGRES_CASE_COMPLETED guild_war_escrow");
    Ok(())
}

#[test]
fn guild_war_reserves_and_settles_each_guild_stake() -> TestResult {
    use super::guild_war_fixtures::{WireCase, threaded_wire_scenario};
    threaded_wire_scenario(WireCase::War)
}
