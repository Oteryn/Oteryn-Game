use super::TestResult;

#[test]
fn offline_boundary_preserves_fresh_admission_and_reconnect() -> TestResult {
    super::fast_reconnect::executor_boundary()
}
