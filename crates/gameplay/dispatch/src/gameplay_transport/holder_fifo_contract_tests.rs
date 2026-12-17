//! Source guards for the cross-crate holder contract. PostgreSQL and wire
//! behavior is exercised by the separately mounted integration regressions.

#[test]
fn creature_push_can_name_spell_state_without_test_reexports() {
    let push = include_str!("creature_push.rs");
    let imports = push
        .split_once("enum Target")
        .map_or("", |(imports, _)| imports);
    assert!(
        imports.contains("use super::actor_spell::ChannelSpellStates;"),
        "creature push needs the production spell state import"
    );
}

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
fn house_move_checkout_and_receipt_failures_have_distinct_exits() {
    let route = include_str!("connection/routing/item_move.rs");
    let serve = include_str!("connection/serve/house_transfer.rs");
    let exits = include_str!("connection/serve/wake_exit.rs");
    assert!(route.contains("ReceiptReadFailure::RetainedOwner"));
    assert!(exits.contains("ReceiptReadFailure::RetainedOwner"));
    assert!(exits.contains("WriteState::IssuedUnknown(pending)"));
    let (_, retry) = serve
        .split_once("if let Dispatch::Retry(busy) = dispatch")
        .unwrap_or_default();
    let (retry, _) = retry
        .split_once("integrity.observe(&dispatch)")
        .unwrap_or_default();
    assert!(retry.contains("queue.park(buffered)"));
    assert!(retry.contains("write.is_not_issued()"));
    assert!(retry.contains("ItemMutationReceipt::UnissuedMove"));

    let equipment = include_str!("equipment_move.rs");
    let (_, busy) = equipment
        .split_once("super::CheckoutOutcome::Busy(_) if house =>")
        .unwrap_or_default();
    assert!(
        busy.trim_start()
            .starts_with("{\n                    super::record_unresolved();")
    );
}

#[test]
fn house_move_probe_parks_and_conflicts_keep_the_original_owner_evidence() {
    let route = include_str!("connection/routing/item_move.rs");
    let (_, probe) = route
        .split_once(".committed_house_loop_move(")
        .unwrap_or_default();
    let (probe, live) = probe.split_once("async fn route").unwrap_or_default();
    let decoded = live.find("item_move::decode_move(");
    let probed = live.find("probe_house_move(");
    assert!(
        decoded
            .zip(probed)
            .is_some_and(|(decoded, probed)| decoded < probed)
    );
    assert!(probe.contains("Ok(Some(LoopMoveReplay::Conflicting))"));
    assert!(probe.contains("HouseProbe::Conflicting(original)"));
    assert!(probe.contains("return Err(busy)"));
    assert!(live.contains("return Dispatch::Retry(busy)"));

    let recovery = include_str!("use_receipt_recovery.rs");
    assert!(recovery.contains("ItemMutationReceipt::UnissuedMove =>"));
    assert!(recovery.contains("ReceiptOutcome::NotIssued => return absent()"));
    let (_, house_receipt) = recovery
        .split_once("ItemMutationReceipt::HouseMove(original) =>")
        .unwrap_or_default();
    let (before_house_read, _) = house_receipt
        .split_once(".read_house_item_loop_move_receipt(")
        .unwrap_or_default();
    assert!(
        before_house_read.contains(".recover_item_move_outcome(lost, reference, fence, false)")
    );
}

#[test]
fn kept_logout_session_read_uses_the_foreground_holder_queue() {
    let logout = include_str!("logout.rs");
    let (_, finishing) = logout
        .split_once("async fn finish_kept_logout(")
        .unwrap_or_default();
    let (finishing, _) = finishing
        .split_once("async fn reconcile_terminal_session(")
        .unwrap_or_default();
    assert!(
        finishing
            .contains("let Ok(retry) = AdmissionRetryBudget::for_foreground_command(self.root)")
    );
    assert!(finishing.contains(
        r#"let Ok(current) = retry
            .retry_durability("terminal_session", || {
                store.try_current_session(hold.session)
            })"#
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
fn initial_join_appearance_uses_bounded_required_observation() {
    let initial = include_str!("connection/appearance_change.rs");
    let observation = include_str!("appearance_change/observation.rs");
    assert!(
        initial.contains("let deadline = tokio::time::Instant::now() + JOIN_APPEARANCE_WINDOW;")
    );
    assert!(initial.contains("with_join_deadline(deadline, projected)"));
    assert!(!initial.contains("crate::durability::holder_deadline().is_some(),"));
    assert!(observation.contains(".scope((), super::super::within_operation(deadline, read))"));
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
const FIFO_CONSUMERS: &[(&str, &str)] = &[
    (
        "connection/routing/hotkey_equip.rs",
        include_str!("connection/routing/hotkey_equip.rs"),
    ),
    (
        "connection/routing/item_move.rs",
        include_str!("connection/routing/item_move.rs"),
    ),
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
    ("quest_callbacks.rs", include_str!("quest_callbacks.rs")),
    ("paced_movement.rs", include_str!("paced_movement.rs")),
    (
        "paced_movement/special_movement.rs",
        include_str!("paced_movement/special_movement.rs"),
    ),
];

/// Untyped holder checkouts must not be used outside durability.
const LEGACY_UNTYPED_CHECKOUTS: &[&str] = &[
    "read_corpse_schedule_page",
    "read_equipment_move_receipt",
    "read_map_item_mint_receipt",
    "read_retired_map_cask_placements",
    "reconcile_map_item_mint",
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
    for (marker, allows_sql_rejection) in [
        ("CheckoutOutcome::Busy", false),
        ("HolderBusy(", false),
        ("ItemMoveStep::RetryPrecommitSql", true),
    ] {
        for (offset, _) in code.match_indices(marker) {
            let tail = &code[offset..];
            let Some(arrow) = tail.find("=>") else {
                continue;
            };
            // A constructor in an expression is not a match pattern.
            if tail[..arrow].contains([';', '{', '}', ',']) {
                continue;
            }
            let body = &tail[arrow + 2..];
            let mut depth = 0_i32;
            let end = if body.starts_with('{') {
                closing_delimiter(body, '{', '}').map(|end| end + 1)
            } else {
                body.char_indices().find_map(|(at, token)| match token {
                    '(' | '[' | '{' => {
                        depth += 1;
                        None
                    }
                    ')' | ']' | '}' if depth > 0 => {
                        depth -= 1;
                        None
                    }
                    ',' | '}' if depth == 0 => Some(at),
                    _ => None,
                })
            }
            .unwrap_or(body.len());
            let arm = &body[..end];
            if arm.contains("Disconnect")
                || (!allows_sql_rejection
                    && !arm.contains("park_command(")
                    && (arm.contains("Rejected") || arm.contains("rejected()")))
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
fn holder_fifo_command_nine_and_movement_exhaustion_stays_parked_or_retryable() {
    let violations: Vec<_> = FIFO_CONSUMERS
        .iter()
        .flat_map(|&(name, source)| fifo_source_violations(name, source))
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
            for _ in tail[..end].match_indices("Err(_)=>") {
                violations.push(offset);
            }
        }
    }
    violations
}

#[test]
fn holder_fifo_checkout_refusals_are_not_erased_by_transport_source() -> std::io::Result<()> {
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

mod checkout_sources {
    use super::LEGACY_UNTYPED_CHECKOUTS;
    use std::collections::HashMap;
    use std::path::Path;
    use syn::buffer::{Cursor, TokenBuffer};
    use syn::visit::{self, Visit};
    use syn::{Expr, Pat};

    #[derive(Default)]
    struct CheckoutAudit {
        legacy: Vec<String>,
        erased: Vec<String>,
        bindings: Vec<HashMap<String, bool>>,
    }

    fn checkout_name(name: &str) -> bool {
        (name.starts_with("checkout_") && name != "checkout_outcome")
            || matches!(
                name,
                "try_spell_lane_permit"
                    | "fixture_checkout"
                    | "read_item_loop_move_receipt_with_corpse"
                    | "task_board_lane_after_kills"
                    | "checkpoint_equipment_clock"
                    | "refresh_clock_equipment_effects"
                    | "retry_equipment_checkpoint"
                    | "settle_equipment_move"
                    | "reconcile_cask_collision"
            )
    }

    fn path_name(expr: &Expr) -> Option<String> {
        if let Expr::Path(path) = expr {
            return path.path.segments.last().map(|name| name.ident.to_string());
        }
        None
    }

    fn token_idents(mut cursor: Cursor<'_>, visit: &mut impl FnMut(&syn::Ident)) {
        while !cursor.eof() {
            if let Some((group, _, _, next)) = cursor.any_group() {
                token_idents(group, visit);
                cursor = next;
            } else if let Some((ident, next)) = cursor.ident() {
                visit(&ident);
                cursor = next;
            } else if let Some((_, next)) = cursor.token_tree() {
                cursor = next;
            } else {
                break;
            }
        }
    }

    fn discarded(name: &str, mapper: Option<&Expr>) -> bool {
        match name {
            "ok" | "unwrap_or" | "unwrap_or_default" | "unwrap_or_else" | "map_or"
            | "map_or_else" | "is_ok" | "is_ok_and" | "is_err" => true,
            "map_err" => {
                matches!(mapper, Some(Expr::Closure(closure)) if closure.inputs.iter().any(|pattern| {
                    match pattern {
                        Pat::Wild(_) => true,
                        Pat::Ident(binding) => {
                            struct Reads<'a>(&'a syn::Ident, bool);
                            impl<'ast> Visit<'ast> for Reads<'_> {
                                fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
                                    self.1 |= path.path.is_ident(self.0);
                                    visit::visit_expr_path(self, path);
                                }
                                fn visit_macro(&mut self, mac: &'ast syn::Macro) {
                                    token_idents(TokenBuffer::new2(mac.tokens.clone()).begin(), &mut |ident| {
                                        self.1 |= ident == self.0;
                                    });
                                }
                            }
                            let mut reads = Reads(&binding.ident, false);
                            reads.visit_expr(&closure.body);
                            !reads.1
                        }
                        _ => false,
                    }
                }))
            }
            _ => false,
        }
    }

    impl CheckoutAudit {
        fn checkout(&self, expr: &Expr) -> bool {
            match expr {
                Expr::Await(expr) => self.checkout(&expr.base),
                Expr::Group(expr) => self.checkout(&expr.expr),
                Expr::Paren(expr) => self.checkout(&expr.expr),
                Expr::Reference(expr) => self.checkout(&expr.expr),
                Expr::Block(expr) => self.checkout_block(&expr.block),
                Expr::If(expr) => {
                    self.checkout_block(&expr.then_branch)
                        || expr
                            .else_branch
                            .as_ref()
                            .is_some_and(|(_, branch)| self.checkout(branch))
                }
                Expr::MethodCall(call) => {
                    let name = call.method.to_string();
                    checkout_name(&name) || self.checkout(&call.receiver)
                }
                Expr::Call(call) => path_name(&call.func).is_some_and(|name| {
                    checkout_name(&name)
                        || ((name == "checkout_outcome" || name == "classify")
                            && call.args.first().is_some_and(|arg| self.checkout(arg)))
                }),
                Expr::Path(_) => path_name(expr).is_some_and(|name| {
                    self.bindings
                        .iter()
                        .rev()
                        .find_map(|scope| scope.get(&name))
                        .copied()
                        .unwrap_or(false)
                }),
                _ => false,
            }
        }

        fn checkout_block(&self, block: &syn::Block) -> bool {
            matches!(block.stmts.last(), Some(syn::Stmt::Expr(expr, None)) if self.checkout(expr))
        }
    }

    impl<'ast> Visit<'ast> for CheckoutAudit {
        fn visit_block(&mut self, block: &'ast syn::Block) {
            self.bindings.push(HashMap::new());
            visit::visit_block(self, block);
            self.bindings.pop();
        }

        fn visit_local(&mut self, local: &'ast syn::Local) {
            visit::visit_local(self, local);
            let checkout = local
                .init
                .as_ref()
                .is_some_and(|init| self.checkout(&init.expr));
            if let Pat::Ident(binding) = &local.pat
                && let Some(scope) = self.bindings.last_mut()
            {
                scope.insert(binding.ident.to_string(), checkout);
            }
        }

        fn visit_expr_assign(&mut self, assign: &'ast syn::ExprAssign) {
            visit::visit_expr_assign(self, assign);
            let checkout = self.checkout(&assign.right);
            if let Some(name) = path_name(&assign.left)
                && let Some(binding) = self
                    .bindings
                    .iter_mut()
                    .rev()
                    .find_map(|scope| scope.get_mut(&name))
            {
                *binding |= checkout;
            }
        }

        fn visit_ident(&mut self, ident: &'ast syn::Ident) {
            if let Some(name) = LEGACY_UNTYPED_CHECKOUTS.iter().find(|name| ident == **name) {
                self.legacy.push((*name).to_owned());
            }
        }

        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            visit::visit_macro(self, mac);
            token_idents(
                TokenBuffer::new2(mac.tokens.clone()).begin(),
                &mut |ident| {
                    self.visit_ident(ident);
                },
            );
        }

        fn visit_expr_match(&mut self, expr: &'ast syn::ExprMatch) {
            for arm in &expr.arms {
                if let Pat::TupleStruct(pattern) = &arm.pat
                    && pattern.elems.iter().any(|pat| matches!(pat, Pat::Wild(_)))
                    && (pattern.path.is_ident("Err") && self.checkout(&expr.expr)
                        || pattern
                            .path
                            .segments
                            .iter()
                            .rev()
                            .take(2)
                            .map(|name| &name.ident)
                            .eq(["Failed", "CheckoutOutcome"]))
                {
                    self.erased.push("wildcard checkout failure".to_owned());
                }
            }
            visit::visit_expr_match(self, expr);
        }

        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let name = call.method.to_string();
            if self.checkout(&call.receiver) && discarded(&name, call.args.first()) {
                self.erased.push(name);
            }
            visit::visit_expr_method_call(self, call);
        }

        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            let mut args = call.args.iter();
            if let Some(name) = path_name(&call.func)
                && args.next().is_some_and(|arg| self.checkout(arg))
                && discarded(&name, args.next())
            {
                self.erased.push(name);
            }
            visit::visit_expr_call(self, call);
        }
    }

    fn audit_sources() -> std::io::Result<CheckoutAudit> {
        let dispatch = Path::new(env!("CARGO_MANIFEST_DIR"));
        let server = dispatch.join("../../../apps/game-server");
        let mut pending = vec![
            dispatch.join("src"),
            dispatch.join("tests"),
            server.join("src"),
            server.join("tests"),
        ];
        let mut results = CheckoutAudit::default();
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(directory)? {
                let entry = entry?;
                let path = entry.path();
                if entry.file_type()?.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && path
                        .file_name()
                        .is_some_and(|name| name != "holder_fifo_contract_tests.rs")
                {
                    let source = std::fs::read_to_string(&path)?;
                    let mut audit = CheckoutAudit::default();
                    match syn::parse_file(&source) {
                        Ok(syntax) => audit.visit_file(&syntax),
                        Err(error) => match syn::parse_str::<Expr>(&source) {
                            Ok(expression) => audit.visit_expr(&expression),
                            Err(_) => {
                                return Err(std::io::Error::other(format!(
                                    "{}: {error}",
                                    path.display()
                                )));
                            }
                        },
                    }
                    results.legacy.extend(
                        audit
                            .legacy
                            .into_iter()
                            .map(|name| format!("{}: legacy checkout `{name}`", path.display())),
                    );
                    results.erased.extend(
                        audit
                            .erased
                            .into_iter()
                            .map(|name| format!("{}: checkout erased by `{name}`", path.display())),
                    );
                }
            }
        }
        Ok(results)
    }

    #[test]
    fn holder_fifo_no_legacy_checkouts() -> std::io::Result<()> {
        let audit = audit_sources()?;
        assert!(audit.legacy.is_empty(), "{:#?}", audit.legacy);
        Ok(())
    }

    #[test]
    fn holder_fifo_no_indirect_checkout_erasure() -> std::io::Result<()> {
        let audit = audit_sources()?;
        assert!(audit.erased.is_empty(), "{:#?}", audit.erased);
        Ok(())
    }

    #[test]
    fn holder_fifo_checkout_audit_follows_bindings_and_ufcs() -> syn::Result<()> {
        let source = syn::parse_file(
            r#"
            use DurabilityRoot::try_issue_semantic_pass as old_checkout;
            async fn audit(root: Root) {
                let pending = root.checkout_ready();
                let result = pending.await;
                { let result = unrelated(); result.ok(); }
                result.map_err(|_error| Refused);
                Result::ok(root.checkout_ready());
                let step = root.checkout_ready().await;
                step.unwrap_or(fallback);
                root.checkout_ready().map_err(|error| wrap(error));
                legacy_macro!(root.try_acquire_ready());
                match step { CheckoutOutcome::Failed(_) => Refused, _ => Some(()) };
            }
        "#,
        )?;
        let mut audit = CheckoutAudit::default();
        audit.visit_file(&source);
        assert_eq!(
            audit.legacy,
            ["try_issue_semantic_pass", "try_acquire_ready"]
        );
        assert_eq!(
            audit.erased,
            ["map_err", "ok", "unwrap_or", "wildcard checkout failure"]
        );
        Ok(())
    }
}

#[test]
fn holder_fifo_source_guard_detects_checkout_error_erasures() {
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
fn holder_fifo_source_guard_distinguishes_retry_from_disconnect() {
    let retry =
        "match step { ItemMoveStep::RetryPrecommitSql => { retry() } _ => Dispatch::Disconnect }";
    let fatal =
        "match step { ItemMoveStep::RetryPrecommitSql => { Dispatch::Disconnect } _ => retry() }";
    assert!(fifo_source_violations("retry.rs", retry).is_empty());
    assert_eq!(fifo_source_violations("fatal.rs", fatal).len(), 1);
    let sql_rejected = "match step { ItemMoveStep::RetryPrecommitSql => Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None), _ => retry() }";
    assert!(fifo_source_violations("sql_rejected.rs", sql_rejected).is_empty());
    let distinct = "match step { CheckoutOutcome::Busy(busy) => ItemMoveStep::HolderBusy(busy), CheckoutOutcome::Failed(_) => Dispatch::Disconnect }";
    assert!(fifo_source_violations("distinct.rs", distinct).is_empty());
    let parked = "match checkout { CheckoutOutcome::Busy(busy) => { park_command(busy); return StepOutcome::rejected(); } _ => accept() }";
    assert!(fifo_source_violations("parked.rs", parked).is_empty());
    let rejected = "match checkout { CheckoutOutcome::Busy(_) => { return StepOutcome::rejected(); } _ => accept() }";
    assert_eq!(fifo_source_violations("rejected.rs", rejected).len(), 1);
    assert_eq!(
        fifo_source_violations("legacy.rs", "root.read_equipment_move_receipt(fence)").len(),
        1
    );
}

#[test]
fn holder_fifo_checkout_errors_map_only_through_checkout_outcome() {
    let mut violations = Vec::new();
    for (name, source) in CHECKOUT_ROUTES {
        let code = compact_code(source);
        for (at, word) in code.match_indices("RootNotReady") {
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
                violations.push(format!("{name}: RootNotReady matched at byte {at}"));
            }
        }
        // The Option wrapper hides the checkout error; these routes take
        // `try_spell_lane_permit` or `queued_spell_lane_permit`.
        for (at, _) in code.match_indices(".optional_spell_lane_permit()") {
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
        &DurabilityError::RootNotReady
    ));
    assert!(super::checkout_outcome(&DurabilityError::RootNotReady).is_some());
    assert!(
        super::checkout_outcome(&DurabilityError::HolderBusy(
            crate::durability::HolderBusy::for_test()
        ))
        .is_some()
    );
    assert!(super::checkout_outcome(&DurabilityError::RootPassDeadlineExceeded).is_none());
}

#[test]
fn lane_step_error_classifies_typed_and_root_busy() {
    use crate::durability::{DurabilityError, HolderBusy};
    assert!(matches!(
        super::LaneStepError::classify(&DurabilityError::HolderBusy(HolderBusy::for_test())),
        super::LaneStepError::Busy(_)
    ));
    assert!(matches!(
        super::LaneStepError::classify(&DurabilityError::RootNotReady),
        super::LaneStepError::Busy(_)
    ));
}

#[tokio::test]
async fn post_commit_followup_busy_cannot_replace_a_known_result() {
    use super::{HolderBusy, detect_parked_command, park_command, without_command_parking};
    use std::{cell::Cell, time::Duration};

    let applied = Cell::new(0);
    let budget = Duration::from_millis(1);
    let result = detect_parked_command(async {
        applied.set(applied.get() + 1);
        without_command_parking(async {
            park_command(HolderBusy::for_test());
            tokio::time::sleep(budget).await;
        })
        .await;
        "committed"
    })
    .await;
    assert_eq!(result, Ok("committed"));
    assert_eq!(applied.get(), 1);

    // An actual preflight busy verdict must still reach the socket's parking owner.
    let preflight = detect_parked_command(async {
        park_command(HolderBusy::for_test());
    })
    .await;
    assert!(preflight.is_err());
}

#[test]
fn n8_declining_probes_preserve_the_selected_production_writer()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::foundation::{ChannelId, CommandId, CommandRef, GameSessionId, WorldId};
    use crate::gameplay_transport::connection::{
        AdmittedSession, FirstEntryOutcome, SessionContinuity,
    };
    use crate::gameplay_transport::session_ingress::{
        CommandAction, SessionCommandStream, SessionCommands, UseReceipt,
    };

    let uuid = |tag| {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    };
    let admitted = AdmittedSession {
        game_session_id: GameSessionId::decode(&uuid(1))?,
        world_id: WorldId::decode(&uuid(2))?,
        channel_id: ChannelId::decode(&uuid(3))?,
        runtime_actor: None,
        first_entry: FirstEntryOutcome::NotApplicable,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    let ledger = SessionCommands::default();
    let mut stream = SessionCommandStream::open(Some(&ledger), &admitted).ok_or("open ledger")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
    let wire = [0x51, 0x52];
    assert_eq!(ledger.remember_use_wire(command, &wire), Some(()));
    assert_eq!(
        ledger.bind_use_receipt(command, &wire, UseReceipt::Planting(vec![7])),
        Some(())
    );
    // Drive the same decline operation used by each later production probe. A
    // decline must not erase the writer selected by the planting probe.
    assert_eq!(ledger.remember_use_wire(command, &wire), Some(()));
    assert_eq!(ledger.remember_use_wire(command, &wire), Some(()));

    // Guard the production probe order as well as the ledger primitive: the
    // planting writer is selected before its later declining outcome.
    let production = include_str!("item_craft/planting.rs");
    let selected = production
        .find("UseReceipt::Planting")
        .ok_or("selected planting writer")?;
    let decline = production[selected..]
        .find("self.mark_use_receipt(command, None)")
        .map(|offset| selected + offset)
        .ok_or("declining production probe")?;
    assert!(selected < decline);
    drop(stream);
    assert!(matches!(
        ledger.pending_use_receipt(admitted.game_session_id, admitted.item_fence),
        Some(Some((retained, payload, UseReceipt::Planting(owner))))
            if retained == command && payload == wire && owner == [7]
    ));
    Ok(())
}

#[test]
fn gameplay_fence_uses_one_holder_pass() {
    let source = include_str!("character_gameplay_fence.rs");
    assert!(source.contains(".read_gameplay_fence_matching("));
    assert!(!source.contains(".current_session_at("));
    assert!(!source.contains(".read_current_character("));
}
