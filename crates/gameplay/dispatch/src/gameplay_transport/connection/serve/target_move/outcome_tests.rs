use super::tests::{WalkCase, run};

#[test]
fn blocked_route_sends_terminal_outcome_and_keeps_session_open()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // The shared real route/tick scenario decodes the terminal frame and then completes
    // another tick successfully, proving that the outcome does not close the session.
    run(WalkCase::Refused)
}
