//! Source guards for the cross-crate holder contract. PostgreSQL and wire
//! behavior is exercised by the separately mounted integration regressions.

#[test]
fn house_acl_contention_retries_the_required_appearance_read() {
    let observation = include_str!("appearance_change/observation.rs");
    let house = include_str!("connection/serve/house_hireling/mod.rs");
    let house_read = include_str!("appearance_change/observation/house.rs");
    assert!(observation.contains("retry.retries_changed_snapshot().await"));
    assert!(house_read.contains("AppearanceWriteError::HouseAccessChanged"));
    assert!(
        house_read
            .split_whitespace()
            .collect::<String>()
            .contains("super::ReadFailure::Changed{current_revision:None,}")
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
    let (_, cleanup) = db
        .split_once("impl Drop for HolderCheckout")
        .unwrap_or_default();
    let (cleanup, _) = cleanup.split_once("type Site").unwrap_or_default();
    assert!(cleanup.contains("root.pool.size() == 0"));
    assert!(cleanup.contains("root.recover_retired_holder()"));
    assert!(db.contains("outside_holder_deadline(root.maintain_ready_once_inner()).await"));
    assert!(db.contains("self.retired_demand.compare_exchange("));
}

#[test]
fn initial_join_appearance_uses_bounded_required_observation() {
    let initial = include_str!("connection/appearance_change.rs");
    assert!(initial.contains("within_operation(deadline, projected)"));
    assert!(initial.contains("JOIN_APPEARANCE_WINDOW"));
    assert!(!initial.contains("crate::durability::holder_deadline().is_some(),"));
}

#[tokio::test(start_paused = true)]
async fn live_waits_share_the_ingress_deadline_and_keep_retained_acknowledgement() {
    use std::time::Duration;
    use tokio::sync::{Mutex, Notify};
    let lock = Mutex::new(());
    let locked = lock.lock().await;
    let entered = Notify::new();
    let publication = Notify::new();
    let acknowledged = std::cell::Cell::new(None);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    let operation = super::within_operation(deadline, async {
        assert_eq!(crate::durability::holder_deadline(), Some(deadline));
        entered.notify_one();
        let _lock = lock.lock().await;
        // A completed local translation keeps its acknowledgement when its
        // publication wait is cancelled.
        acknowledged.set(Some(7));
        publication.notified().await;
    });
    let release = async {
        entered.notified().await;
        tokio::time::advance(Duration::from_millis(800)).await;
        drop(locked);
    };
    let (result, ()) = tokio::join!(operation, release);
    assert!(result.is_err());
    assert!(tokio::time::Instant::now() >= deadline);
    assert!(tokio::time::Instant::now() <= deadline + Duration::from_millis(1));
    assert_eq!(acknowledged.get(), Some(7));
}

#[tokio::test(start_paused = true)]
async fn cancelled_logout_hands_its_fence_to_control_loss() -> Result<(), Box<dyn std::error::Error>>
{
    super::logout::cancelled_logout_hands_its_fence_to_control_loss().await
}
