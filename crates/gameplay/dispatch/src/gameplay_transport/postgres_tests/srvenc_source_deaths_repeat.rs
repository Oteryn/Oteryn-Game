//! A repeat native boss kill whose quest effects are all unchanged settles
//! without a quest write and leaves the kill settlement queue moving.
use super::{TestResult, srvenc_source_deaths_fixtures::scenario};

#[test]
fn srvenc_m24_postgres_jaul_repeat_kill_settles() -> TestResult {
    scenario("srvenc_m24_postgres_jaul_repeat_kill_settles", "jaul")
}
