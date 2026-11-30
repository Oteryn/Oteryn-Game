//! The expert-mode command must report retryable PvP context failures.
use super::TestResult;

#[test]
fn pvp_expert_context_postgres_returns_busy_and_keeps_session_live() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| {
        super::pvp_live_fixtures::scenario(super::pvp_live_fixtures::EXPERT_CONTEXT_RETRY)
    })
}
