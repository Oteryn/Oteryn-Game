//! Guard the ordering across ownership boundaries. The Forge PostgreSQL cases
//! drive these same paths with authenticated fences and retained rows.

#[test]
fn forge_occurrence_receipt_precedes_live_checks() -> Result<(), &'static str> {
    let storage = include_str!("../../../durability/src/durability/item_forge_live/storage.rs");
    let (_, command_probe) = storage
        .split_once("async fn read_command")
        .ok_or("command probe")?;
    let occurrence = command_probe
        .find("read_reply(")
        .ok_or("historical occurrence probe")?;
    let legacy = command_probe
        .find("let legacy_only")
        .ok_or("legacy deduplication")?;
    assert!(occurrence < legacy);

    let owner = include_str!("item_forge.rs");
    let (_, execute) = owner.split_once("async fn execute(").ok_or("Forge owner")?;
    let probe = execute
        .find("probe_owner_receipt(")
        .ok_or("owner receipt probe")?;
    let lane = execute
        .find("spell_lane_permit(")
        .ok_or("live mutation lane")?;
    assert!(probe < lane);
    Ok(())
}

#[test]
fn forge_unknown_commit_can_only_exit_through_receipt_or_recovery() -> Result<(), &'static str> {
    let owner = include_str!("item_forge.rs");
    assert!(!owner.contains("RefusalReason::Uncertain"));
    let (_, issued_read) = owner
        .split_once("async fn read_issued_receipt(")
        .ok_or("issued receipt reader")?;
    assert!(issued_read.contains("Ok(Some(CommandReceipt::Forge(Ok(result)))) => Some(result)"));
    let resume = include_str!("resume.rs");
    let recover = resume
        .find("item_forge::recover_pending(")
        .ok_or("Forge recovery")?;
    let placement = resume
        .find("resume_house_placement_before_prepare")
        .ok_or("resume placement")?;
    assert!(recover < placement);
    Ok(())
}

#[test]
fn forge_pair_rejection_distinguishes_repeated_selection_from_expired_handles()
-> Result<(), &'static str> {
    let owner = include_str!("../../../durability/src/durability/item_forge_live.rs");
    let (_, pair_check) = owner
        .split_once("request.operation.requires_pair() && reserved.resolved_items.is_none()")
        .ok_or("unresolved pair check")?;
    let (rejection, _) = pair_check
        .split_once("let result =")
        .ok_or("pair rejection")?;
    assert!(rejection.contains("RefusalReason::ItemsNotMatching"));
    assert!(rejection.contains("RefusalReason::InvalidItemHandle"));
    assert!(rejection.contains("\"INVALID_ITEM_HANDLE\""));
    Ok(())
}

#[test]
fn forge_guard_preserves_marker_uncertainty_and_rejects_the_unissued_command() -> Result<(), &'static str> {
    let serve = include_str!("connection/serve/command.rs");
    let (_, guard) = serve.split_once("async fn guards").ok_or("serve guard")?;
    assert!(guard.contains("error.is_holder_unavailable()"));
    let (_, deadline) = guard
        .split_once("DurabilityError::RootPassDeadlineExceeded")
        .ok_or("input deadline classification")?;
    let (deadline, _) = deadline.split_once("(\"deadline\", GuardOutcome::Deadline)")
        .ok_or("deferred input deadline")?;
    assert!(deadline.contains("DurabilityError::CommitOutcomeUnknown"));
    let (_, invalid) = guard
        .split_once("DurabilityError::InvalidStoredState")
        .ok_or("missing marker evidence classification")?;
    let (invalid, _) = invalid.split_once("(\"unavailable\", GuardOutcome::Deadline)")
        .ok_or("deferred Forge input guard")?;
    assert!(invalid.contains("item_forge::is_command(command.command_type)"));

    let dispatch = include_str!("mod.rs");
    let (_, retry) = dispatch
        .split_once("async fn retry_input_guard")
        .ok_or("input guard retry")?;
    assert!(
        retry.contains("Err(_) if outcome_unknown => Err(DurabilityError::CommitOutcomeUnknown)")
    );
    Ok(())
}

#[test]
fn forge_occurrence_accepts_successor_but_exact_ordinal_still_checks_fence()
-> Result<(), &'static str> {
    let storage = include_str!("../../../durability/src/durability/item_forge_live/storage.rs");
    let (_, readers) = storage
        .split_once("async fn read_reply(")
        .ok_or("occurrence receipt")?;
    let (occurrence, ordinal) = readers
        .split_once("async fn read_command(")
        .ok_or("ordinal receipt")?;
    assert!(occurrence.contains("same_session"));
    assert!(!occurrence.contains("replay_fence"));
    assert!(ordinal.contains("replay_fence IS NOT DISTINCT FROM"));
    Ok(())
}

#[test]
fn forge_reservation_has_commit_evidence_and_history_is_read_only() -> Result<(), &'static str> {
    let owner = include_str!("../../../durability/src/durability/item_forge_live.rs");
    let (_, prepare) = owner
        .split_once("let mut history_read")
        .ok_or("history read")?;
    let (history, prepare) = prepare
        .split_once("match retained_reply")
        .ok_or("reservation stage")?;
    assert!(history.contains("commit_semantic_read"));
    assert!(!history.contains("charge_cooldown"));
    let charged = prepare
        .find("storage::charge_attempt(")
        .ok_or("work charge")?;
    let receipt = prepare
        .find("storage::record_prepared_command(")
        .ok_or("preparation receipt")?;
    let commit = prepare
        .find("after_forge_commit(ForgeCommitPhase::Reservation)")
        .ok_or("reservation COMMIT fault")?;
    assert!(charged < receipt && receipt < commit);
    Ok(())
}
