use super::TestResult;
use super::fixture::run;
use super::item_look_fixtures::large_stack;
use super::rune_use_bridge_fixtures::{Case, run_case};

#[test]
fn c06_admitted_rune_use_returns_floor_detail_when_negotiated() -> TestResult {
    large_stack(|| run(async |admin| run_case(admin, Case::CrossFloor { detail: true }).await))
}

#[test]
fn c06_admitted_rune_use_preserves_unnegotiated_refusal_bytes() -> TestResult {
    large_stack(|| run(async |admin| run_case(admin, Case::CrossFloor { detail: false }).await))
}
