//! Ratmiral lethal settlement and the existing Rascoohan voucher owner.
use super::{TestResult, srvenc_source_deaths_fixtures};

#[test]
fn ratmiral_credits_damagers_once_and_rascoohan_vouchers_redeem() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    srvenc_source_deaths_fixtures::scenario("rascoohan_journey", "ratmiral_blackwhiskers")
}

#[test]
fn ratmiral_progress_rolls_back_without_an_admitted_outfit_mapping() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    srvenc_source_deaths_fixtures::scenario("rascoohan_unavailable_outfit", "ratmiral_blackwhiskers")
}
