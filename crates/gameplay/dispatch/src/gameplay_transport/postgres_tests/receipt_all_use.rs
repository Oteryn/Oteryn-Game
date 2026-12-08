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
fn receipt_all_use_targeted_fixture_capabilities_admit_complete_intent() -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, decode_use_intent_target, encode_item_use_intent,
    };
    let intent = UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            std::num::NonZeroU64::new(2).ok_or("target handle")?,
        )),
        use_with_position: None,
    };
    let payload = encode_item_use_intent(&intent).map_err(super::fixture::debug)?;
    for case in [
        Case::Rust,
        Case::Terminal(TerminalOwner::Imbuement, false),
        Case::Terminal(TerminalOwner::Transform, false),
        Case::Terminal(TerminalOwner::Temple, false),
        Case::Terminal(TerminalOwner::Temple, true),
    ] {
        let selected = super::receipt_all_use_fixtures::select_capabilities(case)
            .ok_or("interaction USE selection")?;
        assert!(
            selected.contains(
                oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1
            )
        );
        assert!(selected.contains(oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1));
        assert_eq!(
            decode_use_intent_target(selected.as_slice(), &payload)
                .map_err(super::fixture::debug)?,
            intent
        );
    }
    Ok(())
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
        (include_str!("../imbuement.rs"), "UseReceipt::ImbuementItem"),
        (transform, "UseReceipt::ConsumeTransform"),
        (
            include_str!("../item_use_temple_scroll.rs"),
            "ConsumableReceipt::ItemUse",
        ),
    ] {
        assert!(
            source.contains(owner),
            "every USE writer retains its recovery owner: {owner}"
        );
        assert!(
            source.contains("complete_consumable("),
            "definitive USE outcomes must complete their retained owner: {owner}"
        );
    }
    let exit = include_str!("../connection/serve/wake_exit.rs");
    assert!(exit.contains("COMMAND_TYPE_USE_INTENT"));
    assert!(exit.contains("WriteState::IssuedUnknown(_) | WriteState::ReceiptReadFailed(_)"));
    Ok(())
}

use super::receipt_all_use_fixtures::TerminalOwner;

#[test]
fn receipt_all_imbuement_success_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Imbuement, false))
}

#[test]
fn receipt_all_imbuement_definitive_refusal_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Imbuement, true))
}

#[test]
fn receipt_all_transform_success_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Transform, false))
}

#[test]
fn receipt_all_transform_definitive_refusal_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Transform, true))
}

#[test]
fn receipt_all_temple_success_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Temple, false))
}

#[test]
fn receipt_all_temple_definitive_refusal_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Temple, true))
}

#[test]
fn receipt_all_essence_channel_success_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::Essence, false))
}

#[test]
fn receipt_all_essence_channel_definitive_refusal_replies_and_keeps_stream_postgres() -> TestResult
{
    run(Case::Terminal(TerminalOwner::Essence, true))
}

#[test]
fn receipt_all_essence_house_success_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::HouseEssence, false))
}

#[test]
fn receipt_all_essence_house_definitive_refusal_replies_and_keeps_stream_postgres() -> TestResult {
    run(Case::Terminal(TerminalOwner::HouseEssence, true))
}

#[test]
fn receipt_all_essence_cursor_read_timeout_keeps_stream_postgres() -> TestResult {
    run(Case::CursorReadTimeout)
}

#[test]
fn receipt_all_essence_cursor_provenance_guard() -> TestResult {
    let source = include_str!("../item_use/rotten_essence.rs");
    assert!(
        source.find("slot.cursor(").ok_or("cursor read")?
            < source.find("pending.issued.set(").ok_or("issuance")?
    );
    assert!(
        source.contains("EssenceUseCommitError::Read"),
        "mismatch retry reads retain their provenance"
    );
    Ok(())
}

#[test]
fn receipt_all_transform_read_waits_for_inflight_commit_postgres() -> TestResult {
    run(Case::TransformLock)
}
#[test]
fn receipt_all_initial_read_failure_sequences_refusal_postgres() -> TestResult {
    run(Case::InitialReadFailure)
}
#[test]
fn receipt_all_tibiadrome_potion_lost_ack_recovers_committed_postgres() -> TestResult {
    run(Case::Potion(true))
}
#[test]
fn receipt_all_restore_potion_lost_ack_has_no_late_effect_postgres() -> TestResult {
    run(Case::Potion(false))
}

#[test]
fn receipt_all_busy_agent_jam_clears_unissued_owner_postgres() -> TestResult {
    run(Case::JamBusy)
}

#[test]
fn receipt_all_rune_prewrite_read_failure_is_refusal_postgres() -> TestResult {
    run(Case::PreRead(0))
}
#[test]
fn receipt_all_coin_prewrite_read_failure_is_refusal_postgres() -> TestResult {
    run(Case::PreRead(1))
}
#[test]
fn receipt_all_crystal_probe_read_failure_is_refusal_postgres() -> TestResult {
    run(Case::PreRead(2))
}
#[test]
fn receipt_all_novelty_probe_read_failure_is_refusal_postgres() -> TestResult {
    run(Case::PreRead(3))
}

#[test]
fn receipt_all_house_initial_read_failure_sequences_refusal_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::hireling_lifecycle_fixtures::run_case(
        super::hireling_lifecycle_fixtures::Case::EssenceInitialReadFailure,
    )
}
