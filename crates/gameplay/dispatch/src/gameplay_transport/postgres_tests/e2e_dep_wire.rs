//! Durable Depot and Market Inbox custody through the composed gameplay connection.

use super::TestResult;
use super::e2e_dep_wire_fixture::{Case, RecoveryCheck, timed};

#[test]
fn depot_deposit_lost_commit_replays_once() -> TestResult {
    timed(
        "depot_deposit_lost_commit_replays_once",
        Case::LostAck { deposit: true },
    )
}

#[test]
fn depot_withdraw_lost_commit_replays_once() -> TestResult {
    timed(
        "depot_withdraw_lost_commit_replays_once",
        Case::LostAck { deposit: false },
    )
}

#[test]
fn definitive_rollback() -> TestResult {
    timed(
        "definitive_rollback",
        Case::Recovery(RecoveryCheck::Rollback),
    )
}

#[test]
fn changed_binding_replay_is_rejected() -> TestResult {
    let deposit = timed(
        "changed_binding_deposit",
        Case::Recovery(RecoveryCheck::ChangedBinding { deposit: true }),
    );
    let withdraw = timed(
        "changed_binding_withdraw",
        Case::Recovery(RecoveryCheck::ChangedBinding { deposit: false }),
    );
    deposit.and(withdraw)
}

#[test]
fn manual_sort_recovery_keeps_display_ordinal() -> TestResult {
    let local = timed(
        "manual_sort_recovery_local",
        Case::Recovery(RecoveryCheck::ManualSort { cross_town: false }),
    );
    let remote = timed(
        "manual_sort_recovery_cross_town",
        Case::Recovery(RecoveryCheck::ManualSort { cross_town: true }),
    );
    local.and(remote)
}

#[test]
fn recovery_survives_unknown_definition_revision() -> TestResult {
    timed(
        "recovery_survives_unknown_definition_revision",
        Case::Recovery(RecoveryCheck::UnknownRevision),
    )
}

#[test]
fn market_delivery_picked_up_once_after_scope_restart() -> TestResult {
    timed(
        "market_delivery_picked_up_once_after_scope_restart",
        Case::MarketRestart,
    )
}
