use super::TestResult;
use super::f_w15d_fixture::{Case, run};

#[test]
fn f_w15d_hoard_reentry_refuses_before_the_first_paid_passage() -> TestResult {
    run(
        "f_w15d_hoard_reentry_refuses_before_the_first_paid_passage",
        Case::Hoard(3),
    )
}

#[test]
fn f_w15d_hoard_reentry_after_the_ring_preserves_durable_progress() -> TestResult {
    run(
        "f_w15d_hoard_reentry_after_the_ring_preserves_durable_progress",
        Case::Hoard(5),
    )
}

#[test]
fn f_w15d_hoard_reentry_refuses_an_occupied_ring_chamber() -> TestResult {
    run(
        "f_w15d_hoard_reentry_refuses_an_occupied_ring_chamber",
        Case::OccupiedHoard,
    )
}

#[test]
fn f_w15d_hoard_refuses_a_diamond_instead_of_cursed_gold() -> TestResult {
    run(
        "f_w15d_hoard_refuses_a_diamond_instead_of_cursed_gold",
        Case::WrongHoardTool,
    )
}
