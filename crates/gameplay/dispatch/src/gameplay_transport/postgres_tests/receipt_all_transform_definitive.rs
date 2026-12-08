//! Definitive sibling consume/transform outcomes must reply without recovery.
use super::TestResult;
use super::receipt_all_use_fixtures::{Case, TerminalOwner, run};

#[test]
fn receipt_all_lottery_commit_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Lottery, false))
}

#[test]
fn receipt_all_lottery_definitive_refusal_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Lottery, true))
}

#[test]
fn receipt_all_demonic_blood_commit_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::DemonicBlood, false))
}
