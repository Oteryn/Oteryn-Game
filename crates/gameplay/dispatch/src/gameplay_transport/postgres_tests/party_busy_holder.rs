//! MP01: named visibility and party invites when the shared holder is busy.
use super::party_membership_fixtures::{BusyCase, run_party_retry};
use crate::bestiary_postgres_harness::TestResult;

#[test]
fn nbmp0_party_invite_retries_busy_holder_through_real_caller() -> TestResult {
    super::party_membership_fixtures::run_busy_holder()
}

#[test]
fn first_party_invite_with_busy_holder_completes() -> TestResult {
    run_party_retry(BusyCase::Invite)
}

#[test]
fn party_join_notice_reaches_peer_after_retry() -> TestResult {
    run_party_retry(BusyCase::JoinNotice)
}
