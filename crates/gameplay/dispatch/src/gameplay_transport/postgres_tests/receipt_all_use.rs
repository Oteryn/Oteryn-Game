//! RECEIPT-ALL R2 production writer, park/wake and resume regressions.
use super::TestResult;
use super::receipt_all_use_fixtures::{Case, run};

#[test]
fn receipt_all_food_lost_commit_ack_resumes_once_postgres() -> TestResult {
    run(Case::Food)
}
#[test]
fn receipt_all_condition_lost_commit_ack_resumes_once_postgres() -> TestResult {
    run(Case::Condition)
}
#[test]
fn receipt_all_essence_channel_lost_commit_ack_resumes_once_postgres() -> TestResult {
    run(Case::Essence)
}
#[test]
fn receipt_all_essence_house_lost_commit_ack_resumes_once_postgres() -> TestResult {
    run(Case::HouseEssence)
}
#[test]
fn receipt_all_rust_remover_lost_commit_ack_never_falls_through_postgres() -> TestResult {
    run(Case::Rust)
}

#[test]
fn receipt_all_use_writer_class_guard() -> TestResult {
    let transform = include_str!("../consume_transform_use.rs")
        .split("pub(super) async fn use_lottery_ticket")
        .next()
        .ok_or("transform USE body")?;
    assert!(
        !transform.contains(".ok()??"),
        "writer errors cannot fall through to a stale source"
    );
    for (source, owner) in [
        (include_str!("../item_use.rs"), "ConsumableReceipt::ItemUse"),
        (
            include_str!("../condition_potions.rs"),
            "ConsumableReceipt::ConditionPotion",
        ),
        (
            include_str!("../item_use/rotten_essence.rs"),
            "ConsumableReceipt::RottenEssence",
        ),
        (
            include_str!("../imbuement.rs"),
            "ConsumableReceipt::Imbuement",
        ),
        (transform, "ConsumableReceipt::Transform"),
        (
            include_str!("../item_use_temple_scroll.rs"),
            "ConsumableReceipt::ItemUse",
        ),
    ] {
        assert!(
            source.contains(owner),
            "every USE writer retains its recovery owner: {owner}"
        );
    }
    let exit = include_str!("../connection/serve/wake_exit.rs");
    assert!(exit.contains("COMMAND_TYPE_USE_INTENT"));
    assert!(exit.contains("WriteState::IssuedUnknown(_) | WriteState::ReceiptReadFailed(_)"));
    Ok(())
}
