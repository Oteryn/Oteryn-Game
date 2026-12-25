use super::TestResult;
use super::f_w15d_fixture::{Case, run};

#[test]
fn f_w15d_dread_lord_without_diamond_refuses_without_claiming_scroll() -> TestResult {
    run(
        "f_w15d_dread_lord_without_diamond_refuses_without_claiming_scroll",
        Case::MissingOffering,
    )
}

#[test]
fn f_w15d_dread_lord_stale_lever_revision_refuses_without_claiming_scroll() -> TestResult {
    run(
        "f_w15d_dread_lord_stale_lever_revision_refuses_without_claiming_scroll",
        Case::StaleOverlay,
    )
}

#[test]
fn f_w15d_dread_lord_lost_ack_replays_one_diamond_claim_after_resume() -> TestResult {
    run(
        "f_w15d_dread_lord_lost_ack_replays_one_diamond_claim_after_resume",
        Case::LostAck,
    )
}
