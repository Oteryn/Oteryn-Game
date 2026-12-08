use super::{TestResult, e2e_trade_confirm_fixtures as trade};

#[test]
fn e2e_trade_disconnect_before_commit() -> TestResult {
    trade::run("e2e_trade_disconnect_before_commit", false)
}

#[test]
fn e2e_trade_disconnect_after_commit_before_ack() -> TestResult {
    trade::run("e2e_trade_disconnect_after_commit_before_ack", true)
}
