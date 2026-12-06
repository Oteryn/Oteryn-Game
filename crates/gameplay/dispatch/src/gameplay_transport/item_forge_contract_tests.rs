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
fn forge_guard_keeps_ambiguous_input_pending() -> Result<(), &'static str> {
    let serve = include_str!("connection/serve/command.rs");
    let (_, guard) = serve.split_once("async fn guards").ok_or("serve guard")?;
    assert!(guard.contains("DurabilityError::RootUnavailable"));
    assert!(guard.contains("DurabilityError::RootPassDeadlineExceeded"));
    assert!(!guard.contains("DurabilityError::InvalidStoredState"));

    let dispatch = include_str!("mod.rs");
    let (_, retry) = dispatch
        .split_once("async fn retry_input_guard")
        .ok_or("input guard retry")?;
    assert!(
        retry.contains("Err(_) if outcome_unknown => Err(DurabilityError::CommitOutcomeUnknown)")
    );
    Ok(())
}
