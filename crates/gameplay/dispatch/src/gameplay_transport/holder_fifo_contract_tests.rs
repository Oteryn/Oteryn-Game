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

/// The busy-holder routes: a refused holder checkout issued nothing, so it is mapped
/// only by `checkout_outcome` (to `HolderBusy`) and never matched, swallowed, retried
/// as a stale move or reported as an unknown outcome at a call site.
const CHECKOUT_ROUTES: [(&str, &str); 10] = [
    ("field_removal.rs", include_str!("field_removal.rs")),
    ("item_craft.rs", include_str!("item_craft.rs")),
    ("item_craft/rope.rs", include_str!("item_craft/rope.rs")),
    (
        "item_craft/skinning.rs",
        include_str!("item_craft/skinning.rs"),
    ),
    (
        "item_craft/terrain.rs",
        include_str!("item_craft/terrain.rs"),
    ),
    ("item_move.rs", include_str!("item_move.rs")),
    ("loop_map_pickup.rs", include_str!("loop_map_pickup.rs")),
    ("loop_move.rs", include_str!("loop_move.rs")),
    ("paced_movement.rs", include_str!("paced_movement.rs")),
    (
        "paced_movement/special_movement.rs",
        include_str!("paced_movement/special_movement.rs"),
    ),
];

/// Command 9 and movement-policy consumers whose holder-FIFO exhaustion must
/// remain a retry/park outcome. Keeping these as `include_str!` inputs makes
/// the contract cover the exact source even when the wider source walk below
/// excludes a test-shaped or newly nested path.
const FIFO_CONSUMERS: [(&str, &str); 9] = [
    ("equipment_move.rs", include_str!("equipment_move.rs")),
    (
        "loop_move/house_container.rs",
        include_str!("loop_move/house_container.rs"),
    ),
    ("item_move.rs", include_str!("item_move.rs")),
    ("loop_map_pickup.rs", include_str!("loop_map_pickup.rs")),
    ("loop_move.rs", include_str!("loop_move.rs")),
    (
        "composed_admission/objects.rs",
        include_str!("composed_admission/objects.rs"),
    ),
    (
        "composed_admission/objects/dropdown.rs",
        include_str!("composed_admission/objects/dropdown.rs"),
    ),
    (
        "quest_callbacks/rafzane_elevator.rs",
        include_str!("quest_callbacks/rafzane_elevator.rs"),
    ),
    (
        "paced_movement/special_movement.rs",
        include_str!("paced_movement/special_movement.rs"),
    ),
];

/// Untyped holder checkouts retained by durability for callers that have not
/// migrated to `CheckoutResult`. Dispatch must use the typed counterparts.
const LEGACY_UNTYPED_CHECKOUTS: [&str; 4] = [
    "try_acquire_ready",
    "try_issue_background_semantic_pass",
    "try_issue_semantic_pass",
    "try_issue_semantic_pass_by",
];

fn source_line(source: &str, offset: usize) -> usize {
    source[..offset]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1
}

fn fifo_source_violations(name: &str, source: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for legacy in LEGACY_UNTYPED_CHECKOUTS {
        for (offset, _) in source.match_indices(&format!(".{legacy}(")) {
            violations.push(format!(
                "{name}:{}: legacy untyped checkout `{legacy}`",
                source_line(source, offset)
            ));
        }
    }

    let code = compact_code(source);
    for offset in swallowed_checkout_offsets(&code, true) {
        violations.push(format!(
            "{name}: compact source byte {offset}: checkout/HolderBusy erased with map_err(|_| ..), Err(_), or .ok()"
        ));
    }

    // A typed busy arm may preserve the busy value, park the command, or
    // return the existing retry/busy outcome. It may never become the terminal
    // transport outcomes named here. Limit inspection to the arm body so
    // unrelated validation refusals in the same function are not allow-listed.
    for marker in ["CheckoutOutcome::Busy", "HolderBusy("] {
        for (offset, _) in code.match_indices(marker) {
            let tail = &code[offset..];
            let Some(arrow) = tail.find("=>") else {
                continue;
            };
            // A constructor in an expression is not a match pattern.
            if tail[..arrow].contains([';', '{', '}']) {
                continue;
            }
            let body = &tail[arrow + 2..];
            let mut depth = 0_i32;
            let end = body
                .char_indices()
                .find_map(|(at, token)| match token {
                    '(' | '[' | '{' => {
                        depth += 1;
                        None
                    }
                    ')' | ']' | '}' if depth > 0 => {
                        depth -= 1;
                        None
                    }
                    ',' if depth == 0 => Some(at),
                    _ => None,
                })
                .unwrap_or(body.len());
            let arm = &body[..end];
            if ["Disconnect", "Rejected", "rejected()"]
                .iter()
                .any(|terminal| arm.contains(terminal))
            {
                violations.push(format!(
                    "{name}: compact source byte {offset}: FIFO exhaustion becomes disconnect/reject"
                ));
            }
        }
    }
    violations
}

#[test]
fn command_nine_and_movement_fifo_exhaustion_stays_parked_or_retryable() {
    let violations: Vec<_> = FIFO_CONSUMERS
        .into_iter()
        .flat_map(|(name, source)| fifo_source_violations(name, source))
        .collect();
    assert!(violations.is_empty(), "{violations:#?}");
}

/// Holder checkouts whose error must reach `checkout_outcome` before it is dropped.
const CHECKOUT_CALLS: [&str; 10] = [
    ".commit_agent_jam(",
    ".current_quest_fence(",
    ".current_quest_fence_durable(",
    ".current_session_at(",
    ".read_item_loop_",
    ".read_item_use_inventory(",
    "loop_ground_in_lane(",
    ".skin_corpse(",
    "try_issue_semantic_pass()",
    "try_spell_lane_permit()",
];

fn compact_code(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn closing_delimiter(code: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (offset, token) in code.char_indices() {
        if token == open {
            depth += 1;
        } else if token == close {
            depth -= 1;
            if depth == 0 {
                return Some(offset);
            }
        }
    }
    None
}

fn swallowed_checkout_offsets(code: &str, check_legacy: bool) -> Vec<usize> {
    let legacy_calls = [
        "read_item_use_inventory",
        "read_current_character",
        "read_item_loop_move_receipt_with_corpse",
        "read_corpse_schedule_page",
        "reconcile_map_item_mint",
        "try_issue_semantic_pass",
        "try_spell_lane_permit",
        "special_movement_policy",
    ];
    let mut violations = Vec::new();
    for (offset, _) in code.match_indices('.') {
        let suffix = &code[offset + 1..];
        let Some(arg_start) =
            suffix.find(|token: char| !token.is_ascii_alphanumeric() && token != '_')
        else {
            continue;
        };
        let (name, args) = suffix.split_at(arg_start);
        if !args.starts_with('(')
            || !(name.starts_with("checkout_") || (check_legacy && legacy_calls.contains(&name)))
        {
            continue;
        }
        let Some(arg_end) = closing_delimiter(args, '(', ')') else {
            continue;
        };
        let tail = &args[arg_end + 1..];
        let tail = tail.strip_prefix(".await").unwrap_or(tail);
        if tail.starts_with(".map_err(|_|") || tail.starts_with(".ok()") {
            violations.push(offset);
        }
        let direct_match = code[..offset].rfind("match").is_some_and(|start| {
            !code[start + "match".len()..offset].contains(['{', '}', ';', '='])
        });
        if direct_match
            && tail.starts_with('{')
            && let Some(end) = closing_delimiter(tail, '{', '}')
        {
            for (offset, _) in tail[..end].match_indices("Err(_)=>") {
                violations.push(offset);
            }
        }
    }
    violations
}

#[test]
fn checkout_refusals_are_not_erased_by_transport_source() -> std::io::Result<()> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gameplay_transport");
    let mut pending = vec![root.clone()];
    let mut violations = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory)? {
            let path = entry?.path();
            if path.is_dir() {
                if path
                    .file_name()
                    .is_some_and(|name| name != "postgres_tests")
                {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with("tests.rs"))
            {
                let code = compact_code(&std::fs::read_to_string(&path)?);
                let check_legacy = CHECKOUT_ROUTES
                    .iter()
                    .any(|(name, _)| path == root.join(name));
                violations.extend(
                    swallowed_checkout_offsets(&code, check_legacy)
                        .into_iter()
                        .map(|offset| format!("{}: compact source byte {offset}", path.display())),
                );
            }
        }
    }
    assert!(violations.is_empty(), "{violations:#?}");
    Ok(())
}

#[test]
fn source_guard_detects_both_checkout_error_erasures() {
    assert_eq!(
        swallowed_checkout_offsets(
            &compact_code("root.checkout_cursor().await.map_err(|_| ())"),
            false
        )
        .len(),
        1
    );
    assert_eq!(swallowed_checkout_offsets(&compact_code("match root.read_corpse_schedule_page().await { Err(_) => return LoopMoveResult::Unknown, Ok(value) => value } "), true).len(), 1);
    assert_eq!(
        swallowed_checkout_offsets(
            &compact_code("root.checkout_cursor().await.map_err(|_| Refused)"),
            false
        )
        .len(),
        1
    );
    assert_eq!(
        swallowed_checkout_offsets(&compact_code("root.checkout_cursor().await.ok()"), false).len(),
        1
    );
    assert!(swallowed_checkout_offsets(&compact_code("match root.checkout_cursor().await.checkout_outcome() { CheckoutOutcome::Busy(busy) => return Err(busy), CheckoutOutcome::Failed(_) => return LoopMoveResult::Unknown } "), false).is_empty());
}

#[test]
fn holder_checkout_errors_map_only_through_checkout_outcome() {
    let mut violations = Vec::new();
    for (name, source) in CHECKOUT_ROUTES {
        let code = compact_code(source);
        for (at, word) in code.match_indices("RootUnavailable") {
            let after = code[at + word.len()..].trim_start_matches([')', ',']);
            let before = &code[..at];
            let in_matches = before
                .rfind("matches!(")
                .is_some_and(|open| !before[open..].contains(';'));
            if in_matches
                || after.starts_with("=>")
                || after.starts_with('|')
                || after.starts_with("if")
            {
                violations.push(format!("{name}: RootUnavailable matched at byte {at}"));
            }
        }
        // The Option wrapper hides the checkout error; these routes take
        // `try_spell_lane_permit` or `queued_spell_lane_permit`.
        for (at, _) in code.match_indices(".spell_lane_permit()") {
            violations.push(format!(
                "{name}: spell_lane_permit() at byte {at} hides its checkout error"
            ));
        }
        for call in CHECKOUT_CALLS {
            for (at, _) in code.match_indices(call) {
                let chain = &code[at..];
                let chain = &chain[..chain.find(';').unwrap_or(chain.len())];
                let swallowed = chain.contains(".ok()")
                    || chain.contains("else{returnfalse")
                    || chain.contains("map_err(|_|())")
                    || chain.contains("elsereturnSome(None)")
                    || chain.contains("elsereturnNone");
                let statement = &code[code[..at].rfind(';').map_or(0, |end| end + 1)..at];
                // `retry_command_guard` queues a busy holder on the holder FIFO
                // (`retries_unavailable`, which flags it under a lane-held attempt).
                let routed = ["checkout_outcome", "flag_checkout", "flag_busy"]
                    .iter()
                    .any(|route| chain.contains(route))
                    || statement.contains(".retry_command_guard(");
                if swallowed && !routed {
                    violations.push(format!("{name}: {call} drops its checkout error"));
                }
            }
        }
    }
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn a_busy_holder_is_not_a_retryable_move() {
    use crate::durability::DurabilityError;
    assert!(!super::loop_move::retryable_move_error(
        &DurabilityError::RootUnavailable
    ));
    assert!(super::checkout_outcome(&DurabilityError::RootUnavailable).is_some());
    assert!(super::checkout_outcome(&DurabilityError::RootPassDeadlineExceeded).is_none());
}
