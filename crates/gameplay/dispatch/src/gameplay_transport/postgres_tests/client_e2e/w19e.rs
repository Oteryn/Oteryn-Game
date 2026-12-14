use super::{Case, TestResult, run_cases_with_client};

#[test]
fn client_e2e_w19e_anniversary_gift_and_consumed_source_refusal() -> TestResult {
    run_cases_with_client(
        "client_e2e_w19e_anniversary_gift_and_consumed_source_refusal",
        [Case::Anniversary],
        true,
    )
}
