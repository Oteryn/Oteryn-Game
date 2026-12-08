use super::{
    TestResult,
    e2e_eqp_cases::{Case, run},
};

#[test]
fn e2e_eqp_hotkey_lost_ack_postgres() -> TestResult {
    run(Case::Hotkey)
}

#[test]
fn e2e_eqp_container_lost_ack_postgres() -> TestResult {
    run(Case::Container)
}

#[test]
fn e2e_eqp_timed_ring_restart_postgres() -> TestResult {
    run(Case::Ring)
}
