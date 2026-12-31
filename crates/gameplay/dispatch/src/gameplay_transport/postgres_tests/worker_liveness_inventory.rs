//! Inventory of worker entry points and their routed liveness cases.
use super::{TestResult, worker_liveness::ALLOWLIST};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use syn::visit::{self, Visit};

struct Worker {
    name: &'static str,
    owner: &'static str,
    source: &'static str,
    line: usize,
    case: Option<(&'static str, &'static str)>,
    finding: &'static str,
}

const INVENTORY: &[Worker] = &[
    Worker {
        name: "Platform stream transport",
        owner: "run",
        source: "crates/gameplay/social/src/platform_streams.rs",
        line: 949,
        case: None,
        finding: "",
    },
    Worker {
        name: "Soulpit room returns",
        owner: "drive_soulpit_locked",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit/handoff_owner.rs",
        line: 268,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soulpit_worker_liveness.rs",
            "soulpit_worker_liveness_parks_unavailable_room_and_returns_successor",
        )),
        finding: "soulpit-return-page",
    },
    Worker {
        name: "Store delivery status",
        owner: "run_store_delivery_status_reconciliation",
        source: "crates/gameplay/dispatch-store/src/gameplay_transport/store/delivery_status.rs",
        line: 9,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/gpo13_store_delivery_status.rs",
            "delivery_status_worker_liveness_parks_refused_intent_and_publishes_successor",
        )),
        finding: "delivery-status-intent",
    },
    Worker {
        name: "Store purchase answer recovery",
        owner: "recover_cosmetic",
        source: "crates/gameplay/dispatch-store/src/gameplay_transport/store/receipt_outbox.rs",
        line: 421,
        case: None,
        finding: "",
    },
    Worker {
        name: "Store receipts",
        owner: "run_v1_receipt_outbox",
        source: "crates/gameplay/dispatch-store/src/gameplay_transport/store/receipt_outbox.rs",
        line: 35,
        case: None,
        finding: "",
    },
    Worker {
        name: "Store restore reconciliation",
        owner: "run_retained_store_reconciliation",
        source: "crates/gameplay/dispatch-store/src/gameplay_transport/store/receipt_outbox.rs",
        line: 127,
        case: None,
        finding: "",
    },
    Worker {
        name: "Store reopened services",
        owner: "reopened_store_services",
        source: "crates/gameplay/dispatch-store/src/gameplay_transport/store/service_worker.rs",
        line: 785,
        case: None,
        finding: "",
    },
    Worker {
        name: "Store service purchases",
        owner: "settle_purchases",
        source: "crates/gameplay/dispatch-store/src/gameplay_transport/store/service_worker.rs",
        line: 556,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/store_service_worker.rs",
            "store_service_worker_liveness_keeps_unsettled_rows_and_settles_successors",
        )),
        finding: "",
    },
    Worker {
        name: "Store service receipts",
        owner: "publish_pending",
        source: "crates/gameplay/dispatch-store/src/gameplay_transport/store/service_worker.rs",
        line: 489,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/store_service_worker.rs",
            "store_service_worker_liveness_keeps_unsettled_rows_and_settles_successors",
        )),
        finding: "",
    },
    Worker {
        name: "boss respawn claims",
        owner: "boss_spawn_pass",
        source: "crates/gameplay/dispatch-quests/src/gameplay_transport/world_respawns.rs",
        line: 181,
        case: None,
        finding: "",
    },
    Worker {
        name: "coin market",
        owner: "reconcile_coin_market",
        source: "crates/gameplay/dispatch/src/gameplay_transport/coin_market.rs",
        line: 15,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_market_worker_liveness.rs",
            "coin_market_worker_liveness_settles_refused_operation_and_finishes_successor",
        )),
        finding: "",
    },
    Worker {
        name: "corpse retirement and projection",
        owner: "drain_corpse_deadline_pass",
        source: "crates/gameplay/dispatch-core/src/gameplay_transport/corpse_decay.rs",
        line: 125,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/corpse_worker_liveness.rs",
            "corpse_decay_worker_liveness_parks_refused_retirement_and_retires_successor",
        )),
        finding: "decay-01",
    },
    Worker {
        name: "daily boost and world respawns",
        owner: "run_world_respawns",
        source: "crates/gameplay/dispatch-quests/src/gameplay_transport/world_respawns.rs",
        line: 58,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_boost.rs",
            "daily_boost_worker_liveness_preserves_respawns_after_refused_enrichment",
        )),
        finding: "",
    },
    Worker {
        name: "departed activity ground",
        owner: "retire_departed_ground_unit",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/activity_departed.rs",
        line: 217,
        case: None,
        finding: "",
    },
    Worker {
        name: "departed activity participants",
        owner: "recover_departed_participant_unit",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/activity_departed.rs",
        line: 62,
        case: None,
        finding: "",
    },
    Worker {
        name: "highscore snapshot",
        owner: "read_source_within",
        source: "crates/gameplay/durability/src/durability/highscore_snapshot.rs",
        line: 547,
        case: Some((
            "apps/game-server/tests/support/authority_cases/highscore_worker_liveness.rs",
            "highscore_snapshot_worker_liveness_parks_refused_row_and_publishes_successor",
        )),
        finding: "highscore-source-cut",
    },
    Worker {
        name: "kill and task rewards",
        owner: "task_board_lane_after_kills",
        source: "crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs",
        line: 239,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_reward_worker_liveness.rs",
            "task_reward_worker_discards_stale_lease_and_settles_current_death",
        )),
        finding: "",
    },
    Worker {
        name: "last position flush",
        owner: "write_due_last_positions",
        source: "crates/gameplay/dispatch-movement/src/gameplay_transport/last_position/periodic.rs",
        line: 55,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/last_position_worker_liveness.rs",
            "last_position_worker_liveness_discards_gone_actor_and_flushes_successor",
        )),
        finding: "",
    },
    Worker {
        name: "quest timers",
        owner: "drain_quest_timers_inner",
        source: "crates/gameplay/dispatch-quests/src/gameplay_transport/quest_timer_cycle.rs",
        line: 14,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quest_timer_worker_liveness.rs",
            "quest_timer_worker_liveness_parks_refused_timer_and_commits_successor",
        )),
        finding: "quest-timer-page",
    },
    Worker {
        name: "retained activity returns",
        owner: "drain_native_return_attempts",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/native_activity_return.rs",
        line: 240,
        case: None,
        finding: "",
    },
    Worker {
        name: "security revocation pages",
        owner: "apply_page",
        source: "crates/gameplay/durability/src/durability/platform_streams/security_revocation.rs",
        line: 94,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/revocation_worker_liveness.rs",
            "security_revocation_worker_liveness_parks_refused_generation_and_advances_cursor",
        )),
        finding: "security-revocation-page",
    },
    Worker {
        name: "timed items",
        owner: "tick_timed_items",
        source: "crates/gameplay/dispatch-items/src/gameplay_transport/timed_item_clock.rs",
        line: 128,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/timed_item_worker_liveness.rs",
            "timed_item_worker_liveness_removes_unbound_clock_and_executes_due_timer",
        )),
        finding: "",
    },
    Worker {
        name: "world event corrections",
        owner: "correct_one",
        source: "crates/gameplay/durability/src/durability/world_event_outcomes/season.rs",
        line: 345,
        case: Some((
            "apps/game-server/tests/support/authority_cases/t94_producer.rs",
            "world_event_correction_worker_receipts_refusal_and_applies_successor",
        )),
        finding: "",
    },
    Worker {
        name: "world event publication",
        owner: "t94_produce",
        source: "crates/gameplay/durability/src/durability/world_event_outcomes.rs",
        line: 297,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/world_event_worker_liveness.rs",
            "world_event_worker_liveness_parks_refused_binding_and_publishes_successor",
        )),
        finding: "world-event-binding",
    },
    Worker {
        name: "run",
        owner: "run",
        source: "apps/game-server/src/node/recovery_locator.rs",
        line: 119,
        case: None,
        finding: "",
    },
    Worker {
        name: "due",
        owner: "due",
        source: "crates/admin/agent/src/store/reconcile.rs",
        line: 77,
        case: None,
        finding: "",
    },
    Worker {
        name: "recover departed activity pass",
        owner: "recover_departed_activity_pass",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/activity_departed.rs",
        line: 31,
        case: None,
        finding: "",
    },
    Worker {
        name: "activity lifecycle pass with",
        owner: "activity_lifecycle_pass_with",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/activity_lifecycle.rs",
        line: 24,
        case: None,
        finding: "",
    },
    Worker {
        name: "activity room lifecycle pass",
        owner: "activity_room_lifecycle_pass",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/activity_lifecycle.rs",
        line: 44,
        case: None,
        finding: "",
    },
    Worker {
        name: "retire registered activity units",
        owner: "retire_registered_activity_units",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/activity_lifecycle.rs",
        line: 180,
        case: None,
        finding: "",
    },
    Worker {
        name: "Premium scroll grants",
        owner: "take_premium_scroll_grant",
        source: "crates/gameplay/durability/src/durability/item_use/premium_scroll.rs",
        line: 140,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/premium_scroll_grants.rs",
            "premium_scroll_grants_postgres_consumes_once_and_returns_a_refused_scroll_once",
        )),
        finding: "",
    },
    Worker {
        name: "Channel save worker",
        owner: "run",
        source: "crates/gameplay/dispatch-core/src/gameplay_transport/channel_journal/saver.rs",
        line: 173,
        case: None,
        finding: "",
    },
    Worker {
        name: "refresh due quest sessions",
        owner: "refresh_due_quest_sessions",
        source: "crates/gameplay/dispatch/src/gameplay_transport/composed_admission/quest.rs",
        line: 24,
        case: None,
        finding: "",
    },
    Worker {
        name: "publish activity raid presence",
        owner: "publish_activity_raid_presence",
        source: "crates/gameplay/dispatch/src/gameplay_transport/gameplay_idle_presence.rs",
        line: 17,
        case: None,
        finding: "",
    },
    Worker {
        name: "grizzly boss pass",
        owner: "grizzly_boss_pass",
        source: "crates/gameplay/dispatch-quests/src/gameplay_transport/grizzly_boss/cleanup.rs",
        line: 16,
        case: None,
        finding: "",
    },
    Worker {
        name: "grizzly entry units",
        owner: "grizzly_entry_units",
        source: "crates/gameplay/dispatch-quests/src/gameplay_transport/grizzly_boss/cleanup.rs",
        line: 87,
        case: None,
        finding: "",
    },
    Worker {
        name: "grizzly return units",
        owner: "grizzly_return_units",
        source: "crates/gameplay/dispatch-quests/src/gameplay_transport/grizzly_boss/cleanup.rs",
        line: 36,
        case: None,
        finding: "",
    },
    Worker {
        name: "recall lost houses",
        owner: "recall_lost_houses",
        source: "crates/gameplay/dispatch-npc/src/gameplay_transport/hireling.rs",
        line: 651,
        case: None,
        finding: "",
    },
    Worker {
        name: "drain source house dispositions",
        owner: "drain_source_house_dispositions",
        source: "crates/gameplay/dispatch-house/src/gameplay_transport/house_move_out.rs",
        line: 120,
        case: None,
        finding: "",
    },
    Worker {
        name: "Channel list saver",
        owner: "run_list_saver",
        source: "crates/gameplay/dispatch/src/gameplay_transport/list_saver.rs",
        line: 33,
        case: None,
        finding: "",
    },
    Worker {
        name: "drain elemental altar boss unit",
        owner: "drain_elemental_altar_boss_unit",
        source: "crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/elemental_arrival.rs",
        line: 19,
        case: None,
        finding: "",
    },
    Worker {
        name: "monster turn facts",
        owner: "run_monster_turn_facts",
        source: "crates/gameplay/dispatch-monsters/src/gameplay_transport/monster_profile_cycle/memory_turn.rs",
        line: 63,
        case: None,
        finding: "",
    },
    Worker {
        name: "drain native activity attempts",
        owner: "drain_native_activity_attempts",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/native_activity.rs",
        line: 231,
        case: None,
        finding: "",
    },
    Worker {
        name: "run raid effects with clock",
        owner: "run_raid_effects_with_clock",
        source: "crates/gameplay/dispatch-quests/src/gameplay_transport/raid_live.rs",
        line: 1046,
        case: None,
        finding: "",
    },
    Worker {
        name: "return shared soulpit",
        owner: "return_shared_soulpit",
        source: "crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit/handoff_owner.rs",
        line: 516,
        case: None,
        finding: "",
    },
    Worker {
        name: "drain source party deadlines bounded",
        owner: "drain_source_party_deadlines_bounded",
        source: "crates/gameplay/dispatch/src/gameplay_transport/source_item_cycle.rs",
        line: 373,
        case: None,
        finding: "",
    },
    Worker {
        name: "run source owner sweeps",
        owner: "run_source_owner_sweeps",
        source: "crates/gameplay/dispatch/src/gameplay_transport/source_item_cycle.rs",
        line: 57,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/c07_fire_deadline.rs",
            "c07_idle_fire_deadline_survives_ordinary_timer_failure_postgres",
        )),
        finding: "",
    },
    Worker {
        name: "unacknowledged lineage",
        owner: "unacknowledged_lineage",
        source: "crates/gameplay/durability/src/durability/activity_handoff/transfer_recovery.rs",
        line: 540,
        case: None,
        finding: "",
    },
    Worker {
        name: "read bazaar audit",
        owner: "read_bazaar_audit",
        source: "crates/gameplay/durability/src/durability/bazaar/audit.rs",
        line: 49,
        case: None,
        finding: "",
    },
    Worker {
        name: "bazaar transport snapshot",
        owner: "bazaar_transport_snapshot",
        source: "crates/gameplay/durability/src/durability/bazaar/publication.rs",
        line: 205,
        case: None,
        finding: "",
    },
    Worker {
        name: "verify all character proficiency histories",
        owner: "verify_all_character_proficiency_histories",
        source: "crates/gameplay/durability/src/durability/character_authority.rs",
        line: 1795,
        case: None,
        finding: "",
    },
    Worker {
        name: "verify character audit payloads",
        owner: "verify_character_audit_payloads",
        source: "crates/gameplay/durability/src/durability/character_authority.rs",
        line: 1757,
        case: None,
        finding: "",
    },
    Worker {
        name: "next account closure publication",
        owner: "next_account_closure_publication",
        source: "crates/gameplay/durability/src/durability/character_command/account_deletion/publish.rs",
        line: 92,
        case: Some((
            "apps/game-server/tests/support/authority_cases/account_closure_worker_liveness.rs",
            "account_closure_worker_preserves_held_audit_and_expires_successor",
        )),
        finding: "",
    },
    Worker {
        name: "verify familiar chain",
        owner: "verify_familiar_chain",
        source: "crates/gameplay/durability/src/durability/character_familiar.rs",
        line: 1090,
        case: None,
        finding: "",
    },
    Worker {
        name: "durability shared group return",
        owner: "drop",
        source: "crates/gameplay/durability/src/durability/db/write_lanes.rs",
        line: 190,
        case: None,
        finding: "",
    },
    Worker {
        name: "durability lost commit",
        owner: "until_ended",
        source: "crates/gameplay/durability/src/durability/db/write_lanes.rs",
        line: 270,
        case: None,
        finding: "",
    },
    Worker {
        name: "transferred loss history locked",
        owner: "transferred_loss_history_locked",
        source: "crates/gameplay/durability/src/durability/fresh_admission/house_lifecycle.rs",
        line: 208,
        case: None,
        finding: "",
    },
    Worker {
        name: "release retired holder sessions",
        owner: "release_retired_holder_sessions",
        source: "crates/gameplay/durability/src/durability/fresh_admission/retired_holder_release.rs",
        line: 75,
        case: None,
        finding: "",
    },
    Worker {
        name: "training login clock locked",
        owner: "training_login_clock_locked",
        source: "crates/gameplay/durability/src/durability/fresh_admission/training_lineage.rs",
        line: 34,
        case: None,
        finding: "",
    },
    Worker {
        name: "edit guest",
        owner: "edit_guest",
        source: "crates/gameplay/durability/src/durability/guild_chat/guests.rs",
        line: 149,
        case: None,
        finding: "",
    },
    Worker {
        name: "read extra sources",
        owner: "read_extra_sources",
        source: "crates/gameplay/durability/src/durability/highscore_snapshot.rs",
        line: 619,
        case: None,
        finding: "",
    },
    Worker {
        name: "read phosphorus",
        owner: "read_phosphorus",
        source: "crates/gameplay/durability/src/durability/highscore_snapshot.rs",
        line: 898,
        case: None,
        finding: "",
    },
    Worker {
        name: "read tibiadrome characters",
        owner: "read_tibiadrome_characters",
        source: "crates/gameplay/durability/src/durability/highscore_snapshot.rs",
        line: 938,
        case: None,
        finding: "",
    },
    Worker {
        name: "read world catalogue",
        owner: "read_world_catalogue",
        source: "crates/gameplay/durability/src/durability/highscores_catalogue.rs",
        line: 29,
        case: None,
        finding: "",
    },
    Worker {
        name: "produce",
        owner: "produce",
        source: "crates/gameplay/durability/src/durability/item_forge_live/inventory.rs",
        line: 559,
        case: None,
        finding: "",
    },
    Worker {
        name: "drain due",
        owner: "drain_due",
        source: "crates/gameplay/durability/src/durability/item_loop_move/floor_transform/expiry.rs",
        line: 8,
        case: None,
        finding: "",
    },
    Worker {
        name: "fluid splash decay",
        owner: "expire_item_fluid_splashes",
        source: "crates/gameplay/durability/src/durability/item_use/fluid.rs",
        line: 194,
        case: Some((
            "apps/game-server/tests/support/item_use_postgres_cases/item_use_fluid_tests.rs",
            "pouring_on_ground_empties_the_container_and_the_splash_decays_in_donor_stages",
        )),
        finding: "",
    },
    Worker {
        name: "try lock job book",
        owner: "try_lock_job_book",
        source: "crates/gameplay/durability/src/durability/market/book.rs",
        line: 22,
        case: None,
        finding: "",
    },
    Worker {
        name: "market projection by",
        owner: "market_projection_by",
        source: "crates/gameplay/durability/src/durability/market/projection.rs",
        line: 35,
        case: None,
        finding: "",
    },
    Worker {
        name: "advance jobs",
        owner: "advance_jobs",
        source: "crates/gameplay/durability/src/durability/market/settlement.rs",
        line: 444,
        case: Some((
            "crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/market_settlement_worker_liveness.rs",
            "market_settlement_worker_parks_unpayable_credit_and_expires_successor",
        )),
        finding: "",
    },
    Worker {
        name: "checkpoint native source publication",
        owner: "checkpoint_native_source_publication",
        source: "crates/gameplay/durability/src/durability/native_admission_source.rs",
        line: 729,
        case: None,
        finding: "",
    },
    Worker {
        name: "verify",
        owner: "verify",
        source: "crates/gameplay/durability/src/durability/offline_training_state.rs",
        line: 109,
        case: None,
        finding: "",
    },
    Worker {
        name: "evaluate stored skull",
        owner: "evaluate_stored_skull",
        source: "crates/gameplay/durability/src/durability/pvp_skull_storage.rs",
        line: 8,
        case: None,
        finding: "",
    },
    Worker {
        name: "read paid scroll scenes",
        owner: "read_paid_scroll_scenes",
        source: "crates/gameplay/durability/src/durability/quest_world_callback/paid_projection.rs",
        line: 147,
        case: None,
        finding: "",
    },
    Worker {
        name: "remaining",
        owner: "remaining",
        source: "crates/gameplay/durability/src/durability/reward_claim_mint/boss_reward/store.rs",
        line: 263,
        case: None,
        finding: "",
    },
    Worker {
        name: "freeze",
        owner: "freeze",
        source: "crates/gameplay/durability/src/durability/server_save_sweep.rs",
        line: 606,
        case: None,
        finding: "",
    },
    Worker {
        name: "verify familiar group",
        owner: "verify_familiar_group",
        source: "crates/gameplay/durability/src/durability/spell_familiar_group.rs",
        line: 255,
        case: None,
        finding: "",
    },
    Worker {
        name: "verify spell item chain",
        owner: "verify_spell_item_chain",
        source: "crates/gameplay/durability/src/durability/spell_item_transaction.rs",
        line: 3442,
        case: None,
        finding: "",
    },
];

fn repository() -> TestResult<PathBuf> {
    let working_directory = std::env::current_dir()?;
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    working_directory
        .ancestors()
        .chain(manifest.ancestors())
        .find(|root| {
            root.join("apps/game-server/migrations").is_dir()
                && root.join("crates/gameplay/dispatch/Cargo.toml").is_file()
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| "worker liveness inventory requires the repository source tree".into())
}

#[derive(Default)]
struct Features {
    loop_found: bool,
    cursor: bool,
    page_read: bool,
    single: bool,
    rotating: bool,
    skip_locked: bool,
}

impl Features {
    fn discovers_worker(&self) -> bool {
        self.single
            || self.rotating
            || (self.loop_found && self.cursor && self.page_read)
            || (self.skip_locked && self.page_read)
    }
}

fn unit_take(call: &syn::ExprMethodCall) -> bool {
    call.method == "take"
        && matches!(call.args.first(),
            Some(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(n), .. }))
                if n.base10_parse::<usize>().is_ok_and(|value| value == 1))
}

impl<'ast> Visit<'ast> for Features {
    fn visit_expr_for_loop(&mut self, node: &'ast syn::ExprForLoop) {
        struct Selection(bool);
        impl<'ast> Visit<'ast> for Selection {
            fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
                self.0 |= unit_take(call);
                visit::visit_expr_method_call(self, call);
            }
        }
        let mut selection = Selection(false);
        selection.visit_expr(&node.expr);
        self.single |= selection.0;
        self.loop_found = true;
        visit::visit_expr_for_loop(self, node);
    }

    fn visit_expr_loop(&mut self, node: &'ast syn::ExprLoop) {
        self.loop_found = true;
        visit::visit_expr_loop(self, node);
    }

    fn visit_expr_while(&mut self, node: &'ast syn::ExprWhile) {
        self.loop_found = true;
        visit::visit_expr_while(self, node);
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        let pattern = match &node.pat {
            syn::Pat::Type(typed) => &*typed.pat,
            pattern => pattern,
        };
        if let syn::Pat::Ident(binding) = pattern
            && binding.mutability.is_some()
        {
            let name = binding.ident.to_string();
            self.cursor |= name == "after" || name.contains("cursor");
        }
        visit::visit_local(self, node);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        self.rotating |= name == "background_start";
        self.page_read |= name.starts_with("fetch_")
            || name.contains("page")
            || name.ends_with("_after")
            || name == "reconcile"
            || name == "list_pending"
            || name == "active_soulpits";
        visit::visit_expr_method_call(self, call);
    }

    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        self.skip_locked |= node.value().to_ascii_uppercase().contains("SKIP LOCKED");
    }
}

#[derive(Default)]
struct Owners(BTreeSet<String>);

impl Owners {
    fn function(
        &mut self,
        signature: &syn::Signature,
        block: &syn::Block,
        attrs: &[syn::Attribute],
    ) {
        if attrs.iter().any(|attr| attr.path().is_ident("test") || attr.path().is_ident("cfg")
            && matches!(&attr.meta, syn::Meta::List(list) if list.tokens.to_string() == "test"))
        {
            return;
        }
        let mut features = Features::default();
        features.visit_block(block);
        if features.discovers_worker() {
            self.0.insert(signature.ident.to_string());
        }
    }
}

impl<'ast> Visit<'ast> for Owners {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        self.function(&node.sig, &node.block, &node.attrs);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        self.function(&node.sig, &node.block, &node.attrs);
    }
}

fn scan(repository: &Path, directory: &Path, unregistered: &mut BTreeSet<String>) -> TestResult {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.contains("test") || name.contains("fixture") || name == "qualification" {
            continue;
        }
        if path.is_dir() {
            scan(repository, &path, unregistered)?;
        } else if name.ends_with(".rs") {
            let source = std::fs::read_to_string(&path)?;
            let syntax =
                syn::parse_file(&source).map_err(|error| format!("{}: {error}", path.display()))?;
            let relative = path
                .strip_prefix(repository)?
                .to_str()
                .ok_or("non-UTF-8 source path")?;
            let mut owners = Owners::default();
            owners.visit_file(&syntax);
            for owner in owners.0 {
                if !INVENTORY
                    .iter()
                    .any(|entry| entry.source == relative && entry.owner == owner)
                {
                    unregistered.insert(format!("{relative}::{owner}"));
                }
            }
        }
    }
    Ok(())
}

// Each exception belongs to one exact inventory entry and must disappear
// when that entry gains a PG case or its source owner is removed.
const COVERAGE_ALLOWLIST: &str = include_str!("support/worker_liveness_coverage_allowlist.tsv");

fn coverage_exceptions() -> TestResult<BTreeMap<&'static str, &'static str>> {
    let mut entries = BTreeMap::new();
    for row in COVERAGE_ALLOWLIST.lines() {
        let fields: Vec<_> = row.split('\t').collect();
        let [worker, location, reason] = fields.as_slice() else {
            return Err(format!("expected worker, file:line and reason in {row}").into());
        };
        assert!(
            !worker.trim().is_empty() && !reason.trim().is_empty(),
            "incomplete row {row}"
        );
        assert!(
            entries.insert(*worker, *location).is_none(),
            "duplicate coverage exception {row}"
        );
    }
    Ok(entries)
}

fn worker_location(worker: &Worker) -> String {
    format!("{}:{}", worker.source, worker.line)
}

fn verify_source_owner(root: &Path, worker: &Worker) -> TestResult {
    let source = std::fs::read_to_string(root.join(worker.source))?;
    let declaration = source
        .lines()
        .nth(worker.line - 1)
        .ok_or("missing worker location")?;
    assert!(
        declaration.split_once("fn ").is_some_and(|(_, signature)| {
            signature.split(['(', '<']).next() == Some(worker.owner)
        }),
        "{} no longer declares {}",
        worker_location(worker),
        worker.owner
    );
    Ok(())
}

#[test]
fn worker_liveness_coverage_allowlist_contains_only_live_uncovered_workers() -> TestResult {
    let root = repository()?;
    for (name, location) in coverage_exceptions()? {
        let worker = INVENTORY
            .iter()
            .find(|worker| worker.name == name && worker_location(worker) == location)
            .ok_or_else(|| {
                format!("remove obsolete coverage exception for {name} at {location}")
            })?;
        assert!(
            worker.case.is_none(),
            "remove coverage exception for {name}: PG case exists"
        );
        verify_source_owner(&root, worker)?;
    }
    Ok(())
}

#[test]
fn worker_liveness_inventory_has_a_case_for_every_discovered_worker() -> TestResult {
    let root = repository()?;
    let exceptions = coverage_exceptions()?;
    let mut missing = BTreeSet::new();
    let mut names = BTreeSet::new();
    for worker in INVENTORY {
        assert!(
            names.insert(worker.name),
            "duplicate worker {}",
            worker.name
        );
        verify_source_owner(&root, worker)?;
        let Some((case_file, case_name)) = worker.case else {
            if !exceptions
                .get(worker.name)
                .is_some_and(|location| *location == worker_location(worker))
            {
                missing.insert(format!(
                    "{} ({}) has no PG case",
                    worker_location(worker),
                    worker.name
                ));
            }
            continue;
        };
        let case = std::fs::read_to_string(root.join(case_file))?;
        let syntax = syn::parse_file(&case)?;
        assert!(syntax.items.iter().any(|item|
            matches!(item, syn::Item::Fn(test)
                if test.sig.ident == case_name && test.attrs.iter().any(|attr| attr.path().is_ident("test")))
        ), "{} is missing #[test] {case_name}", case_file);
    }
    for directory in [
        "apps/game-server/src",
        "crates/gameplay",
        "crates/admin/agent/src",
    ] {
        scan(&root, &root.join(directory), &mut missing)?;
    }
    assert!(
        missing.is_empty(),
        "workers without liveness coverage:\n{missing:#?}"
    );
    Ok(())
}

#[test]
fn worker_liveness_allowlist_has_a_routed_vanishing_entry_assertion_for_each_finding() -> TestResult
{
    let root = repository()?;
    let mut ids = BTreeSet::new();
    for row in ALLOWLIST.lines() {
        let fields: Vec<_> = row.split('\t').collect();
        let [id, location, lane, behavior] = fields.as_slice() else {
            return Err(format!("expected finding, file:line, lane, behavior in {row}").into());
        };
        assert!(ids.insert(*id), "duplicate finding {id}");
        assert!(
            !lane.is_empty() && !behavior.is_empty(),
            "incomplete entry {row}"
        );
        let (source, line) = location.rsplit_once(':').ok_or("missing source line")?;
        let line: usize = line.parse()?;
        assert!(
            line > 0
                && std::fs::read_to_string(root.join(source))?
                    .lines()
                    .nth(line - 1)
                    .is_some(),
            "invalid finding location {location}"
        );
        assert_eq!(
            INVENTORY
                .iter()
                .filter(|worker| worker.finding == *id && worker.case.is_some())
                .count(),
            1,
            "allowlist row must name a finding with a routed test {id}"
        );
    }
    Ok(())
}
