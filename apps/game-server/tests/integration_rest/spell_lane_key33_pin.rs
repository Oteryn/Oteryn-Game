//! SPELL-LOCK-2 key-33 pin: every PostgreSQL advisory lock on key 33 (the scope item lock)
//! and every production Rust writer of a key-33-triggered table is enumerated here, and
//! each Rust writer holds a lane-derived proof. A new key-33 site fails this test until it
//! is reviewed against the spell lane and added to the pinned inventory.
//! Refresh Rust inventories with `python3 tools/architecture/refresh_spell_lane_key33_pin.py`;
//! add `--reader path::function` only for a reviewed, non-writing lock site.
//! Remove a reader with `--remove-reader path::function` once its direct site is gone.

#![allow(clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const KEY33_TABLES: [&str; 5] = [
    "game_item_ground_locations",
    "game_item_corpse_container_entries",
    "game_native_map_scope_adoptions",
    "game_elemental_energy_field_receipts",
    "game_elemental_energy_field_adoptions",
];

/// SQL functions that take `pg_advisory_xact_lock(..., 33)`, the table their trigger guards
/// and the trigger's timing. The arena reset trigger fires BEFORE DELETE ahead of
/// `game_item_ground_owner_lock` (trigger names sort first) and takes the same Channel key
/// that owner lock takes for the deleted row, so its top-item check runs under that lock; its
/// only caller (`retire_arena_pit_items`, lane permit) already holds that key in the transaction.
const SQL_KEY33_FUNCTIONS: [(&str, &str, &str); 6] = [
    (
        "game_arena_reset_ground_top",
        "game_item_ground_locations",
        "BEFORE DELETE",
    ),
    (
        "game_elemental_energy_adoption_stamp",
        "game_elemental_energy_field_adoptions",
        "BEFORE INSERT",
    ),
    (
        "game_elemental_energy_field_admit",
        "game_elemental_energy_field_receipts",
        "BEFORE INSERT",
    ),
    (
        "game_item_ground_owner_lock",
        "game_item_ground_locations",
        "BEFORE INSERT",
    ),
    (
        "game_spell_corpse_entry_owner_lock",
        "game_item_corpse_container_entries",
        "BEFORE INSERT",
    ),
    (
        "game_native_map_adoption_stamp",
        "game_native_map_scope_adoptions",
        "BEFORE INSERT",
    ),
];

/// Production Rust functions that take the key-33 lock or write a key-33 table.
// Keep each registration on one line so parallel additions remain insert-only.
#[rustfmt::skip]
const RUST_KEY33_SITES: &[(&str, &str)] = &[
    ("crates/gameplay/durability/src/durability/arena_match/pit_reset.rs", "retire_arena_pit_items"),
    ("crates/gameplay/durability/src/durability/consume_transform.rs", "consume_count"),
    ("crates/gameplay/durability/src/durability/consume_transform.rs", "persist_action"),
    ("crates/gameplay/durability/src/durability/consume_transform/dispenser.rs", "prepare"),
    ("crates/gameplay/durability/src/durability/consume_transform_ground.rs", "dispenser_row"),
    ("crates/gameplay/durability/src/durability/consume_transform_ground.rs", "write"),
    ("crates/gameplay/durability/src/durability/field_removal.rs", "remove_field_in_transaction"),
    ("crates/gameplay/durability/src/durability/field_removal.rs", "retire_restarted_fields"),
    ("crates/gameplay/durability/src/durability/item_craft.rs", "write"),
    ("crates/gameplay/durability/src/durability/item_craft/elemental_energy.rs", "create"),
    ("crates/gameplay/durability/src/durability/item_craft/elemental_energy.rs", "has_room"),
    ("crates/gameplay/durability/src/durability/item_craft/event_containers.rs", "place_drop"),
    ("crates/gameplay/durability/src/durability/item_craft/harvest.rs", "write"),
    ("crates/gameplay/durability/src/durability/item_craft/sculpture.rs", "place_ground"),
    ("crates/gameplay/durability/src/durability/item_craft/soulpit.rs", "place_output"),
    ("crates/gameplay/durability/src/durability/item_decay_retire.rs", "apply_retire"),
    ("crates/gameplay/durability/src/durability/item_loop_move.rs", "apply_loop_move_with_source_policy"),
    ("crates/gameplay/durability/src/durability/item_loop_move.rs", "read_item_loop_ground_container"),
    ("crates/gameplay/durability/src/durability/item_loop_move.rs", "write_loop_ground"),
    ("crates/gameplay/durability/src/durability/item_loop_move/altar_arrival.rs", "commit_item_loop_altar_arrival"),
    ("crates/gameplay/durability/src/durability/item_loop_move/dreamer_ring.rs", "commit_item_loop_dreamer_ring"),
    ("crates/gameplay/durability/src/durability/item_loop_move/floor_assembly.rs", "commit_item_loop_floor_assembly"),
    ("crates/gameplay/durability/src/durability/item_loop_move/floor_transform.rs", "apply"),
    ("crates/gameplay/durability/src/durability/item_loop_move/ground_add.rs", "commit_item_loop_ground_add"),
    ("crates/gameplay/durability/src/durability/item_loop_move/seed_drop.rs", "commit_item_loop_seed_drop"),
    ("crates/gameplay/durability/src/durability/item_mint.rs", "insert_corpse_loot_mint"),
    ("crates/gameplay/durability/src/durability/item_mint.rs", "insert_mint_with_corpse_attribution"),
    ("crates/gameplay/durability/src/durability/item_text.rs", "lock_ground_text_item"),
    ("crates/gameplay/durability/src/durability/item_transfer.rs", "apply_transfer"),
    ("crates/gameplay/durability/src/durability/map_item_mint.rs", "apply_mint"),
    ("crates/gameplay/durability/src/durability/native_map_items.rs", "adopt_current_ground"),
    ("crates/gameplay/durability/src/durability/native_map_items.rs", "initialize_placements"),
    ("crates/gameplay/durability/src/durability/native_map_items/elemental_energy.rs", "adopt"),
    ("crates/gameplay/durability/src/durability/player_death_items.rs", "write"),
    ("crates/gameplay/durability/src/durability/quest_world_callback.rs", "apply_input_in_scope"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/definition_target.rs", "require"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/floor_reward.rs", "write"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/ground_read.rs", "matches"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/ground_stack.rs", "matches"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/ground_stack.rs", "read_requirements"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/ground_stack.rs", "require"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/portable_output.rs", "write"),
    ("crates/gameplay/durability/src/durability/reward_claim_mint/quest_corpse.rs", "record"),
    ("crates/gameplay/durability/src/durability/reward_claim_mint/quest_corpse.rs", "transform"),
    ("crates/gameplay/durability/src/durability/spell_item_temporal.rs", "drain_due_items_in_transaction"),
    ("crates/gameplay/durability/src/durability/spell_item_temporal.rs", "drain_field_chains_in_transaction"),
    ("crates/gameplay/durability/src/durability/spell_item_transaction.rs", "apply_consumption_operation"),
    ("crates/gameplay/durability/src/durability/spell_item_transaction.rs", "apply_physical_item_line"),
    ("crates/gameplay/durability/src/durability/spell_item_transaction.rs", "expire_due_spell_items_bounded"),
    ("crates/gameplay/durability/src/durability/spell_item_transaction.rs", "lock_ground_scope"),
    ("crates/gameplay/durability/src/durability/torch_lifecycle.rs", "use_torch"),
];

/// Non-lane readers use key 33 to stabilize custody, never to write a key-33 table.
// WRITE-1: the container view rereads ancestry/placement after item locks; TEXT checks
// Ground custody under its Character fence and writes only text state/receipts.
// Keep each registration on one line so parallel additions remain insert-only.
#[rustfmt::skip]
const NON_LANE_KEY33_READS: &[(&str, &str)] = &[
    ("crates/gameplay/durability/src/durability/consume_transform/dispenser.rs", "prepare"),
    ("crates/gameplay/durability/src/durability/consume_transform_ground.rs", "dispenser_row"),
    ("crates/gameplay/durability/src/durability/item_loop_move.rs", "read_item_loop_ground_container"),
    ("crates/gameplay/durability/src/durability/item_text.rs", "lock_ground_text_item"),
    ("crates/gameplay/durability/src/durability/quest_world_callback/ground_read.rs", "matches"),
    ("crates/gameplay/durability/src/durability/spell_item_transaction.rs", "lock_ground_scope"),
];

/// Lane-derived proofs: a permit or window directly, or a scope/item authority that is only
/// minted by the permit-taking `assert_spell_item_*_with_recovery` functions, or a
/// `PhysicalItemOwner`, whose variants only borrow one of those authorities, or a
/// `StandingTileWrite`, which borrows a live permit for the transaction.
const LANE_PROOFS: [&str; 6] = [
    "SpellLanePermit",
    "SpellCommitWindow",
    "SpellItemScopeAuthority",
    "SpellItemAuthority",
    "PhysicalItemOwner",
    "StandingTileWrite",
];

/// Private helpers without a proof parameter, pinned to the proof-holding caller in the same file.
const DELEGATED: [(&str, &str, &str); 1] = [(
    "crates/gameplay/durability/src/durability/native_map_items.rs",
    "adopt_current_ground",
    "initialize_placements",
)];

/// Returning an authority does not prove that the caller held one. Only inputs
/// to the reviewed writer/minter may establish the lane dependency.
fn has_lane_proof_parameter(signature: &str) -> bool {
    let parameters = signature
        .split_once(") ->")
        .map_or(signature, |(inputs, _)| inputs);
    LANE_PROOFS.iter().any(|proof| parameters.contains(proof))
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repository() -> PathBuf {
    root().join("../..")
}

/// Every crate whose production source can write a key-33 table: game-server and each
/// carved gameplay crate, listed from disk so a newly carved crate is scanned too.
fn source_roots() -> Vec<PathBuf> {
    let mut roots = vec![root()];
    let mut carved: Vec<_> = fs::read_dir(repository().join("crates/gameplay"))
        .expect("gameplay crates")
        .map(|entry| entry.expect("gameplay crate").path())
        .filter(|path| path.join("src").is_dir())
        .collect();
    carved.sort();
    roots.extend(carved);
    roots
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn find_all(text: &str, needle: &str) -> Vec<usize> {
    text.match_indices(needle)
        .map(|(at, _)| at)
        .filter(|at| {
            let end = at + needle.len();
            !needle.ends_with(is_ident_char) || end >= text.len() || !is_ident(text.as_bytes()[end])
        })
        .collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn key33_lock_sites(text: &str) -> Vec<usize> {
    let mut sites = find_all(text, "'hex'),33)");
    sites.extend(find_all(text, "'hex'), 33)"));
    sites
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("source dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            // Test-only module trees (`tests`, `postgres_tests`, `lifted_tests`, ...) hold fixtures.
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name != "tests" && !name.ends_with("_tests"))
            {
                rs_files(&path, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && !path.to_string_lossy().ends_with("_tests.rs")
        {
            out.push(path);
        }
    }
}

/// Production body of a source file: everything before its trailing `#[cfg(test)] mod`.
fn production(text: &str) -> &str {
    let mut search = 0;
    while let Some(found) = text[search..].find("#[cfg(test)]") {
        let at = search + found;
        let rest = text[at + "#[cfg(test)]".len()..].trim_start();
        let rest = rest
            .strip_prefix("#[allow(")
            .and_then(|tail| tail.split_once(")]").map(|(_, after)| after.trim_start()))
            .unwrap_or(rest);
        if rest.starts_with("mod ") || rest.starts_with("pub(crate) mod ") {
            return &text[..at];
        }
        search = at + 1;
    }
    text
}

/// Name and signature (up to the body brace) of the last `fn` before `at`.
fn enclosing_fn(text: &str, at: usize) -> (String, String) {
    let start = find_all(&text[..at], "fn ")
        .into_iter()
        .rev()
        .find(|&fn_at| fn_at == 0 || !is_ident(text.as_bytes()[fn_at - 1]))
        .expect("enclosing fn");
    let name: String = text[start + 3..]
        .chars()
        .take_while(|&c| is_ident_char(c))
        .collect();
    let brace = text[start..].find('{').expect("fn body") + start;
    (name, text[start..brace].to_owned())
}

fn signature_of(text: &str, name: &str) -> String {
    let needle = format!("fn {name}(");
    let at = text.find(&needle).expect("pinned fn present");
    enclosing_fn(text, at + needle.len()).1
}

#[test]
fn sql_key33_lock_functions_and_triggers_are_pinned() {
    let mut found = BTreeSet::new();
    let mut sql = String::new();
    let mut paths: Vec<_> = fs::read_dir(root().join("migrations"))
        .expect("migrations")
        .map(|entry| entry.expect("migration").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .collect();
    paths.sort();
    for path in paths {
        let text = collapse(&fs::read_to_string(&path).expect("migration text"));
        for at in key33_lock_sites(&text) {
            let start = text[..at]
                .rfind("FUNCTION ")
                .expect("key-33 lock outside a function");
            let name: String = text[start + "FUNCTION ".len()..]
                .chars()
                .take_while(|&c| is_ident_char(c))
                .collect();
            found.insert(name);
        }
        sql.push_str(&text);
        sql.push(' ');
    }
    let pinned: BTreeSet<String> = SQL_KEY33_FUNCTIONS
        .iter()
        .map(|(name, _, _)| (*name).to_owned())
        .collect();
    assert_eq!(
        found, pinned,
        "SQL key-33 lock functions changed; review against the spell lane"
    );
    for (function, table, timing) in SQL_KEY33_FUNCTIONS {
        let trigger = format!("CREATE TRIGGER {function} {timing}");
        let at = sql.find(&trigger).expect("key-33 trigger present");
        let statement = &sql[at..at + sql[at..].find(';').expect("trigger end")];
        assert!(
            statement.contains(&format!(" ON {table} ")),
            "{function} guards {table}"
        );
        assert!(statement.contains(&format!("EXECUTE FUNCTION {function}()")));
    }
}

#[test]
fn rust_key33_writers_are_pinned_and_hold_a_lane_proof() {
    let repository = repository().canonicalize().expect("repository root");
    let mut files = Vec::new();
    for crate_root in source_roots() {
        rs_files(&crate_root.join("src"), &mut files);
    }
    let mut found = BTreeSet::new();
    for path in files {
        let relative = path
            .canonicalize()
            .expect("source path")
            .strip_prefix(&repository)
            .expect("under repository")
            .to_string_lossy()
            .replace('\\', "/");
        let raw = fs::read_to_string(&path).expect("source text");
        let text = collapse(production(&raw));
        let locks = key33_lock_sites(&text);
        let mut sites = locks.clone();
        for table in KEY33_TABLES {
            for verb in ["INSERT INTO", "DELETE FROM", "UPDATE"] {
                sites.extend(find_all(&text, &format!("{verb} {table}")));
            }
        }
        for at in sites {
            let (name, signature) = enclosing_fn(&text, at);
            found.insert((relative.clone(), name.clone()));
            let delegated = DELEGATED
                .iter()
                .find(|(file, helper, _)| *file == relative && *helper == name);
            let proof_holder = match delegated {
                Some((_, _, caller)) => {
                    let caller_signature = signature_of(&text, caller);
                    assert!(
                        text.matches(&format!("{name}(")).count() == 2,
                        "{relative}::{name} must have exactly one caller ({caller})"
                    );
                    caller_signature
                }
                None => signature,
            };
            assert!(
                has_lane_proof_parameter(&proof_holder)
                    || (locks.contains(&at)
                        && NON_LANE_KEY33_READS
                            .iter()
                            .any(|(file, reader)| *file == relative && *reader == name)),
                "{relative}::{name} writes a key-33 table without a lane-derived proof"
            );
        }
    }
    let pinned: BTreeSet<(String, String)> = RUST_KEY33_SITES
        .iter()
        .map(|(file, name)| ((*file).to_owned(), (*name).to_owned()))
        .collect();
    assert_eq!(
        found, pinned,
        "Rust key-33 sites changed; review against the spell lane"
    );
}

#[test]
fn lane_proof_authorities_are_minted_only_behind_a_permit() {
    let text = collapse(
        &fs::read_to_string(
            repository()
                .join("crates/gameplay/durability/src/durability/spell_item_transaction.rs"),
        )
        .expect("source"),
    );
    let text = production(&text).to_owned();
    assert!(
        text.contains("pub struct StandingTileRead { authority: SpellItemScopeAuthority,"),
        "StandingTileRead must own a private lane-derived scope authority"
    );
    assert!(
        signature_of(&text, "read_standing_player_tile_with_recovery")
            .contains("permit: &SpellLanePermit,"),
        "StandingTileRead must be minted behind a lane permit"
    );
    assert!(
        text.contains("pub struct StandingTileWrite<'a> { read: &'a StandingTileRead, permit: &'a SpellLanePermit,"),
        "standing-field writers must borrow a live lane permit"
    );
    assert!(
        text.contains("pub(super) async fn assert_creature_event_scope_in_transaction("),
        "the generic Creature scope issuer must stay Durability-private"
    );
    let creature_scope = signature_of(&text, "assert_creature_event_scope_in_transaction");
    assert!(
        creature_scope.contains("permit: &SpellLanePermit,")
            && creature_scope.contains("node: &NodeIncarnationProof,"),
        "Creature scope authority requires the actual lane and Node proofs"
    );
    for (literal, minters) in [
        (
            "SpellItemScopeAuthority {",
            &[
                "assert_spell_item_scope_with_recovery",
                "assert_creature_event_scope_in_transaction",
                "locked_tile_rows",
                "apply_physical_item_line",
            ][..],
        ),
        (
            "SpellItemAuthority {",
            &["assert_spell_item_authority_with_recovery"][..],
        ),
        (
            "StandingTileRead {",
            &["read_standing_player_tile_with_recovery"][..],
        ),
    ] {
        for at in find_all(&text, literal) {
            let before = &text[..at];
            if ["struct ", "impl ", "-> ", "-> &"]
                .iter()
                .any(|prefix| before.ends_with(prefix))
            {
                continue;
            }
            let (name, signature) = enclosing_fn(&text, at);
            assert!(
                minters.contains(&name.as_str()),
                "{literal} minted by {name}"
            );
            assert!(
                has_lane_proof_parameter(&signature),
                "{name} mints {literal} without a lane-derived proof"
            );
        }
    }
}

/// `PhysicalItemOwner` counts as a lane proof only while each variant borrows a lane authority.
#[test]
fn physical_item_owner_only_borrows_lane_authorities() {
    let text = collapse(
        &fs::read_to_string(
            repository()
                .join("crates/gameplay/durability/src/durability/spell_item_transaction.rs"),
        )
        .expect("source"),
    );
    let text = production(&text);
    assert_eq!(
        find_all(text, "enum PhysicalItemOwner").len(),
        1,
        "one PhysicalItemOwner definition"
    );
    assert!(
        text.contains(
            "pub enum PhysicalItemOwner<'a> { Player(&'a SpellItemAuthority), Creature(&'a SpellItemScopeAuthority), RegisteredGlobal(&'a SpellItemScopeAuthority), SourceStep(&'a SpellItemScopeAuthority), }"
        ),
        "PhysicalItemOwner variants must only borrow SpellItemAuthority or SpellItemScopeAuthority"
    );
}

/// Fix round 1 (#1907): every committing cast writer reserves its physical batch inside S and
/// turns a receipt-free verdict rejection into a proven rollback that releases its reservations
/// and keeps the rejection, instead of parking or retrying the attempt as unavailable.
#[test]
fn guarded_cast_writers_reserve_in_s_and_release_a_definite_rejection() {
    for (file, refusal, releases) in [
        (
            "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs",
            "Rejected(NATIVE_NEW_WRITE_REFUSED)|item_tx::SpellItemError::FieldCapabilityRefused)=>{",
            &[
                "release_definitely_uncommitted_spell_batch(&installation.physical)",
                ".release_definitely_uncommitted(presentation)",
            ][..],
        ),
        (
            "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/world_item_cast.rs",
            "Rejected(WORLD_ITEM_NEW_GRANT_REFUSED|\"no equipped main backpack\"|\"backpack capacity exceeded\")|items::SpellItemError::FieldCapabilityRefused)=>{",
            &[
                "release_definitely_uncommitted_spell_batch(&attempt.physical)",
                ".release_definitely_uncommitted(&attempt.presentation)",
            ][..],
        ),
        (
            "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs",
            "Rejected(PARAMETER_NEW_GRANT_REFUSED)|items::SpellItemError::FieldCapabilityRefused)=>{",
            &["release_definitely_uncommitted_spell_batch(&installation.physical)"][..],
        ),
    ] {
        let raw = fs::read_to_string(root().join(file)).expect("source");
        // The whole file: `native_combat_cast.rs` keeps a test module above its writer.
        let text = collapse(&raw).replace(' ', "");
        let refusal = refusal.replace(' ', "");
        let release_guards = text.find("*guards=None;").expect("guards released after S");
        let span = &text[..release_guards];
        assert!(
            span.contains("reserve_spell_batch(") || file.ends_with("native_combat_cast.rs"),
            "{file} reserves its physical batch inside S"
        );
        let at = text
            .find(&refusal)
            .unwrap_or_else(|| panic!("{file} matches its refusal"));
        assert!(at > release_guards, "{file} matches the refusal after S");
        let arm = &text[at..at + text[at..].find("Err(_)=>return").expect("arm end")];
        let rollback = arm
            .find("tx.rollback().await")
            .expect("rollback proves no COMMIT");
        for release in releases {
            let release = release.replace(' ', "");
            let found = arm
                .find(&release)
                .unwrap_or_else(|| panic!("{file} runs {release}"));
            assert!(found > rollback, "{file} releases only after the rollback");
        }
        assert!(arm.contains("*pending=None;"), "{file} drops the attempt");
        assert!(
            arm.contains("SpellCastDisposition::Rejected"),
            "{file} keeps the rejection"
        );
        assert!(
            !arm.contains("open_commit_window"),
            "{file} never parks a rejection"
        );
    }
}

#[test]
fn familiar_history_marks_the_window_before_any_fallible_reconciliation() {
    let raw = fs::read_to_string(
        repository().join("crates/gameplay/durability/src/durability/character_familiar.rs"),
    )
    .expect("source");
    // The whole file: `character_familiar.rs` keeps a test module above its writer.
    let text = collapse(&raw).replace(' ', "");
    let start = text
        .find("asyncfncommit_familiar_spell_inner<")
        .expect("the familiar writer");
    let body = &text[start..];
    let pair = body
        .find("PendingFamiliarStateOutcome::AlreadyCommitted(value),")
        .expect("the historical pair arm");
    let mark = body
        .find("window.mark_already_committed();")
        .expect("history marks the window");
    assert!(
        mark > pair,
        "the mark follows the matched historical receipts"
    );
    for later in [
        "prepare_character_build_with_recovery(",
        "letsame_transaction:bool",
        "historical_outcome()",
        "commit_semantic_transaction(tx,deadline).await?;returnOk(Ok(FamiliarSpellCommit::Reconciled",
    ] {
        let at = body[pair..]
            .find(later)
            .unwrap_or_else(|| panic!("the familiar writer runs {later}"))
            + pair;
        assert!(mark < at, "the window is marked before {later}");
    }
}

/// Fix round 3 (#1907): an item outcome known to be historical opens and marks the commit
/// window before the parameter-result and training follow-ups, so their failure parks the
/// attempt and keeps the lane fenced instead of returning it to the marker.
#[test]
fn guarded_cast_writers_mark_history_before_any_fallible_follow_up() {
    for (file, outcome, follow_ups) in [
        (
            "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs",
            "letitems=matchitem_tx::apply_spell_items_in_transaction_guarded(",
            &[
                "write_parameter_result_in_transaction(",
                "prepare_character_build_in_transaction(",
                "reconcile_spell_owner_commit_in_transaction(",
            ][..],
        ),
        (
            "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/world_item_cast.rs",
            "letoutcome=matchitems::apply_spell_items_in_transaction_guarded(",
            &[
                "prepare_character_build_in_transaction(",
                "reconcile_spell_owner_commit_in_transaction(",
            ][..],
        ),
        (
            "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs",
            "letoutcome=matchitems::apply_spell_items_in_transaction_guarded(",
            &[
                "write_parameter_result_in_transaction(",
                "prepare_character_build_in_transaction(",
                "reconcile_spell_owner_commit_in_transaction(",
            ][..],
        ),
    ] {
        let raw = fs::read_to_string(root().join(file)).expect("source");
        let text = collapse(&raw).replace(' ', "");
        let at = text
            .find(outcome)
            .unwrap_or_else(|| panic!("{file} applies its items"));
        let body = &text[at..];
        let mark = body
            .find("ifhistorical{window.mark_already_committed();}")
            .unwrap_or_else(|| panic!("{file} marks a historical outcome"));
        let open = body
            .find("open_commit_window(")
            .unwrap_or_else(|| panic!("{file} opens its window"));
        assert!(open < mark, "{file} marks the window it opened");
        for later in follow_ups {
            let found = body
                .find(later)
                .unwrap_or_else(|| panic!("{file} runs {later}"));
            assert!(mark < found, "{file} marks history before {later}");
        }
        assert_eq!(
            body.matches("window.mark_already_committed();").count(),
            1,
            "{file} marks history once"
        );
        assert!(
            body.contains("if!historical&&letOk(attempt)=window.reclaim_uncommitted()"),
            "{file} reclaims only a new write's follow-up failure"
        );
    }
}

#[test]
fn every_cast_writer_runs_its_pass_under_a_cancel_safe_guard() {
    for file in [
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs",
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/world_item_cast.rs",
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs",
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/familiar_cast.rs",
    ] {
        let raw = fs::read_to_string(root().join(file)).expect("source");
        let text = collapse(&raw).replace(' ', "");
        let empty = text
            .find("attempt:None,")
            .unwrap_or_else(|| panic!("{file} pushes an empty marker"));
        let guard = text
            .find("SpellWriterPass::new(")
            .unwrap_or_else(|| panic!("{file} guards its writer pass"));
        assert!(
            empty < guard && !text[empty..guard].contains(".await"),
            "{file} guards the pass before any await after the marker"
        );
        let finishes = find_all(&text, "writer.finish();");
        assert!(!finishes.is_empty(), "{file} finishes its pass");
        for at in finishes {
            let rest = &text[at..];
            let settle = rest
                .find("PendingSpellMarker::settle(")
                .unwrap_or_else(|| panic!("{file} settles a finished pass"));
            assert!(
                !rest[..settle].contains(".await"),
                "{file} settles its marker with no await after finishing the pass"
            );
        }
    }
}

#[test]
fn no_cast_writer_awaits_after_its_window_gives_up_the_attempt() {
    for file in [
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs",
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/world_item_cast.rs",
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/parameter_cast.rs",
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/familiar_cast.rs",
    ] {
        let raw = fs::read_to_string(root().join(file)).expect("source");
        let text = collapse(&raw).replace(' ', "");
        let installs = find_all(&text, "window.install();");
        assert!(!installs.is_empty(), "{file} installs its attempt");
        for at in installs {
            let rest = &text[at..];
            let end = ["Ok(", "(SpellCastOutcome{"]
                .iter()
                .filter_map(|done| rest.find(done))
                .min()
                .unwrap_or_else(|| panic!("{file} returns after installing"));
            assert!(
                !rest[..end].contains(".await"),
                "{file} awaits nothing once the window gave up the attempt"
            );
        }
    }
    let raw = fs::read_to_string(
        root().join("../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast.rs"),
    )
    .expect("source");
    let text = collapse(&raw).replace(' ', "");
    let lock = text
        // LOOP-PROGRESS-1: the guard is `mut` because the committed batch also records
        // shared-experience activity under it; the lock order this pins is unchanged.
        // Animate Dead hands in the guard it already holds; otherwise the pass takes it here.
        .find("letmutattack=matchanimate_attack{Some(attack)=>attack,None=>owner.states.attack.lock().await,};")
        .expect("native takes the attack guard");
    let install = text
        .find("letmutattempt=window.install();")
        .expect("native installs");
    let record = text
        .find(
            "owner.record_installed_cast((&mut*runtime,&mut*states,&mut*attack),spell,&attempt.prepared,&batch);",
        )
        .expect("native records the installed cast under the guard");
    // A cast from memory records through the same function, which takes no lock of its own.
    let shared = fs::read_to_string(root().join(
        "../../crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/from_memory.rs",
    ))
    .expect("source");
    let shared = collapse(&shared).replace(' ', "");
    let at = shared
        .find("fnrecord_installed_cast(")
        .expect("the shared record of an installed cast");
    let kills = shared[at..]
        .find("self.host.record_spell_kills_locked(attack,states,runtime,std::iter::once(batch));")
        .expect("an installed cast records its kills under the caller's guards");
    assert!(
        !shared[at..at + kills].contains(".await") && !shared[at..at + kills].contains(".lock("),
        "recording an installed cast neither waits nor locks"
    );
    assert!(
        lock < install && install < record,
        "native takes the attack guard before the window gives up the attempt"
    );
}

#[test]
fn rust_key33_sites_are_sorted_and_unique() {
    assert!(RUST_KEY33_SITES.windows(2).all(|pair| pair[0] < pair[1]));
}
