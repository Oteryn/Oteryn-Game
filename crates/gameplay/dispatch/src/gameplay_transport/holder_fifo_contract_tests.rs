//! Source guards for the cross-crate holder contract. PostgreSQL and wire
//! behavior is exercised by the separately mounted integration regressions.

#[test]
fn house_acl_contention_retries_the_required_appearance_read() {
    let observation = include_str!("appearance_change/observation.rs");
    let house = include_str!("connection/serve/house_hireling/mod.rs");
    assert!(
        observation.contains("Ok(Err(ObservationError::HolderBusy | ObservationError::Changed))")
    );
    assert!(house.contains("(moved_to.is_some(), periodic)"));
}

#[test]
fn kept_logout_session_read_uses_the_foreground_holder_queue() {
    let logout = include_str!("logout.rs");
    let (_, finishing) = logout
        .split_once("async fn finish_kept_logout(")
        .unwrap_or_default();
    assert!(finishing.contains(
        r#".retry_durability("terminal_session", || store.current_session(hold.session))"#
    ));
}

#[test]
fn field_step_reproves_its_predecessor_after_detached_sql() {
    let ingress = include_str!("field_step_ingress.rs");
    let (before, detached) = ingress.split_once("drop(previous);").unwrap_or_default();
    assert!(before.contains("previous.permit.read_fence()"));
    let (sql, publish) = detached
        .split_once("FieldStepTurn::try_resume(owner, &lane, object_revision)")
        .unwrap_or_default();
    assert!(sql.contains("current_session_in_transaction"));
    assert!(publish.contains("step.matches_current(runtime)"));
}

#[test]
fn carried_and_equipped_inspection_share_a_detached_read_fence() {
    let inspection = include_str!("inspection.rs");
    assert!(inspection.contains("struct InspectionRead(SpellLaneReadFence)"));
    assert!(inspection.contains(".try_observe_unchanged(&self.0)"));
    assert!(inspection.contains("InspectionRetry::Changed => budget.retries_changed_snapshot()"));
}

#[test]
fn movement_preflight_refusals_have_closed_operator_evidence() {
    let source = include_str!("paced_movement.rs");
    let (_, after_rotten) = source
        .split_once("runtime.note_rotten_movement_time(now).is_err()")
        .unwrap_or_default();
    let (rotten_refusal, _) = after_rotten
        .split_once("StepOutcome::rejected()")
        .unwrap_or_default();
    assert!(
        rotten_refusal
            .contains(r#"operator_event("event=step_rejected_movement kind=NotQualified")"#)
    );
    assert!(source.contains(r#"operator_event("event=step_rejected_source_map");"#));
}

#[test]
fn retired_pass_schedules_bounded_root_recovery() {
    let db = include_str!("../../../durability/src/durability/db.rs");
    let (_, closed) = db.split_once("reason=closed").unwrap_or_default();
    let (closed, _) = closed
        .split_once("PoolConnectionReturnDisposition::NoEvidence")
        .unwrap_or_default();
    assert!(closed.contains("self.root.recover_retired_holder()"));
    let (_, recovery) = db
        .split_once("fn recover_retired_holder(")
        .unwrap_or_default();
    assert!(recovery.contains("root.maintain_ready_once_inner().await"));
}

#[test]
fn initial_join_appearance_uses_bounded_required_observation() {
    let initial = include_str!("connection/appearance_change.rs");
    assert!(initial.contains("with_holder_deadline(appearance_deadline, projected)"));
    assert!(initial.contains("JOIN_APPEARANCE_WINDOW"));
    assert!(!initial.contains("crate::durability::holder_deadline().is_some(),"));
}
