//! Every place that is right only because its pass is alone, as numbers that may only go down.
//!
//! An ordinary pass is alone in the node (see `gate`), so none of these is a fault today. A
//! module may run its passes beside others only after its rows here are gone:
//!
//! | List | Why it needs to be alone | What replaces it |
//! |---|---|---|
//! | relation locks | the lock excludes every other writer | a shared pass with its owners (`pass_locks`) |
//! | raw checkouts | no owner is named | a semantic pass with owners |
//! | `REPEATABLE READ` writers | the snapshot is older than the locks | a lock first, facts in the next statement |
//! | item writes without a compare | a second write of the item is not noticed | lifecycle, quantity or revision in `WHERE` |
//! | trigger locks | a statement takes a lock its caller does not see | the caller takes that lock itself, in order |
//! | memory locks in a pass | two passes can wait for each other's memory lock | the lock moves out of the pass |
//!
//! A lower number is progress: put it here in the same change. A higher one needs a reason.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const RELATION_LOCKS: usize = 480;
const RELATION_LOCKS_NOWAIT: usize = 16;
const ITEM_WRITES_WITHOUT_COMPARE: usize = 40;

const RAW_CHECKOUTS: &[(&str, usize)] = &[
    (
        "apps/game-server/src/node/admin_outfit_correction/socket.rs",
        2,
    ),
    (
        "apps/game-server/src/node/admin_socket/character_rescue.rs",
        1,
    ),
    ("apps/game-server/src/node/admin_socket/gpo_3.rs", 1),
    ("apps/game-server/src/node/admin_socket/raid/schedule.rs", 1),
    ("apps/game-server/src/node/admin_socket/spawn.rs", 2),
    ("apps/game-server/src/node/offline_admin.rs", 1),
    (
        "apps/game-server/src/node/serve/qualification_fixture.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/drome_cube_use/kooldown_aid.rs",
        1,
    ),
    ("crates/gameplay/durability/src/durability/db.rs", 1),
];

const REPEATABLE_READ_WRITERS: &[(&str, usize)] = &[
    // `begin_locking_observation_transaction` and its callers.
    ("crates/gameplay/durability/src/durability/db.rs", 1),
    (
        "crates/gameplay/durability/src/durability/highscore_snapshot.rs",
        1,
    ),
];

/// A pass whose closure takes a lock of live memory while its transaction is open.
const MEMORY_LOCKS_IN_A_PASS: &[(&str, usize)] = &[
    (
        "crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/primal_callbacks.rs",
        2,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/primal_callbacks/normal.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/raid_live_world.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/raid_live_world/cake.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/raid_live_world/feroxa_map.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/raid_live_world/feroxa_spectators.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/soul_war_callbacks/entry.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/soul_war_callbacks/megalomania/phases/timer.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/soul_war_world_raid.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/source_death.rs",
        1,
    ),
    (
        "crates/gameplay/dispatch/src/gameplay_transport/world_item_cast.rs",
        1,
    ),
];

/// The triggers of the admission relations that lock rows, keys or tables of their own.
///
/// `game_world_reset_jobs` is locked in a mode that shared passes share. The account guard, the
/// Character root, the party and the handoff belong to the account or Character of the statement.
/// The retired World and the scope assignment are read under a shared row lock.
const TRIGGER_LOCKS: &[(&str, &str)] = &[
    (
        "game_durability_admission_runtime_guards",
        "game_runtime_guard_requires_current_assignment",
    ),
    (
        "game_durability_fresh_admission_receipts",
        "game_channel_placement_admit",
    ),
    (
        "game_durability_fresh_admission_receipts",
        "game_channel_switch_admit",
    ),
    (
        "game_durability_fresh_admission_receipts",
        "game_channel_switch_party_return",
    ),
    (
        "game_durability_reconnect_attempts",
        "game_world_reset_attempt_closed",
    ),
    (
        "game_durability_reconnect_sessions",
        "account_closure_admission_guard",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_activity_handoff_source_ended",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_activity_scope_session_guard",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_admin_disconnect_finish",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_admin_world_session_insert_retired",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_admin_world_session_transition_retired",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_character_service_admission_guard",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_session_end_recorded",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_training_session_clock",
    ),
    (
        "game_durability_reconnect_sessions",
        "game_world_reset_admission_closed",
    ),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("workspace-boundaries.toml").is_file())
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// Product sources by path, without comment lines and without a trailing test module.
fn sources() -> std::io::Result<BTreeMap<String, String>> {
    let root = root();
    let mut files = Vec::new();
    collect(&root.join("crates/gameplay"), &mut files)?;
    collect(&root.join("apps/game-server/src"), &mut files)?;
    let mut sources = BTreeMap::new();
    for file in files {
        let name = file
            .strip_prefix(&root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if name.contains("test") || name.contains("/benches/") || name.contains("/qualification/") {
            continue;
        }
        let text = std::fs::read_to_string(&file)?;
        let product = text
            .split_once("#[cfg(test)]\nmod ")
            .map_or(text.as_str(), |(product, _)| product);
        let code: Vec<&str> = product
            .split('\n')
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect();
        sources.insert(name, code.join("\n"));
    }
    Ok(sources)
}

fn per_file(
    sources: &BTreeMap<String, String>,
    count: impl Fn(&str) -> usize,
) -> BTreeMap<&str, usize> {
    sources
        .iter()
        .map(|(name, text)| (name.as_str(), count(text)))
        .filter(|(_, count)| *count > 0)
        .collect()
}

/// Every file with more of these places than its row allows.
fn grown(counted: &BTreeMap<&str, usize>, allowed: &[(&str, usize)]) -> Vec<String> {
    let allowed: BTreeMap<&str, usize> = allowed.iter().copied().collect();
    counted
        .iter()
        .filter_map(|(file, count)| {
            let known = allowed.get(file).copied().unwrap_or(0);
            (*count > known).then(|| format!("{file}: {count}, allowed {known}"))
        })
        .collect()
}

fn calls(text: &str, name: &str) -> usize {
    text.match_indices(name)
        .filter(|(at, _)| {
            !text[..*at].ends_with("fn ")
                && !text[..*at].ends_with(|before: char| before.is_alphanumeric() || before == '_')
        })
        .count()
}

fn repeatable_read_writers(text: &str) -> usize {
    text.match_indices("REPEATABLE READ")
        .filter(|(at, name)| {
            let rest = &text[at + name.len()..];
            !rest.starts_with(" READ ONLY") && !rest.starts_with(", READ ONLY")
        })
        .count()
}

fn item_writes_without_compare(text: &str) -> usize {
    text.match_indices("UPDATE game_item_instances")
        .filter(|(at, _)| {
            let rest = &text[*at..];
            let statement = rest.split('"').next().unwrap_or(rest);
            let compares = statement.split_once("WHERE").is_some_and(|(_, compare)| {
                let compare = compare.replace(' ', "");
                ["revision=", "quantity=", "lifecycle="]
                    .iter()
                    .any(|column| compare.contains(column))
            });
            !compares
        })
        .count()
}

/// Passes whose closure, up to the bracket that ends it, takes a standard lock.
fn memory_locks_in_a_pass(text: &str) -> usize {
    let text = text.split_whitespace().collect::<String>();
    text.match_indices("|holder,deadline")
        .filter(|(at, opening)| {
            let Some((_, body)) = text[at + opening.len()..].split_once('|') else {
                return false;
            };
            let mut depth = 0_i32;
            let end = body
                .char_indices()
                .find(|(_, character)| {
                    match character {
                        '(' | '{' | '[' => depth += 1,
                        ')' | '}' | ']' => depth -= 1,
                        _ => {}
                    }
                    depth < 0
                })
                .map_or(body.len(), |(end, _)| end);
            body[..end].contains(".lock()")
        })
        .count()
}

#[test]
fn places_that_need_to_be_alone_only_become_fewer() -> std::io::Result<()> {
    let sources = sources()?;
    assert!(sources.len() > 1000, "the scan found no sources");
    let sum = |count: fn(&str) -> usize| sources.values().map(|text| count(text)).sum::<usize>();
    let relations = sum(|text| calls(text, "lock_admission_relations("));
    assert!(relations <= RELATION_LOCKS, "relation locks: {relations}");
    let nowait = sum(|text| calls(text, "try_lock_admission_relations("));
    assert!(nowait <= RELATION_LOCKS_NOWAIT, "relation locks: {nowait}");
    let items = sum(item_writes_without_compare);
    assert!(
        items <= ITEM_WRITES_WITHOUT_COMPARE,
        "item writes without a compare: {items}"
    );
    for (list, count, allowed) in [
        (
            "raw checkouts",
            per_file(&sources, |text| text.matches(".checkout_ready()").count()),
            RAW_CHECKOUTS,
        ),
        (
            "REPEATABLE READ writers",
            per_file(&sources, repeatable_read_writers),
            REPEATABLE_READ_WRITERS,
        ),
        (
            "memory locks in a pass",
            per_file(&sources, memory_locks_in_a_pass),
            MEMORY_LOCKS_IN_A_PASS,
        ),
    ] {
        let grown = grown(&count, allowed);
        assert!(grown.is_empty(), "{list}:\n{}", grown.join("\n"));
    }
    Ok(())
}

fn after<'t>(text: &'t str, marker: &str) -> Option<&'t str> {
    text.split_once(marker).map(|(_, rest)| rest.trim_start())
}

fn word(text: &str) -> &str {
    text.split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .next()
        .unwrap_or_default()
}

#[test]
fn trigger_locks_of_the_admission_relations_are_known() -> std::io::Result<()> {
    let mut migrations: Vec<(u64, PathBuf)> =
        std::fs::read_dir(root().join("apps/game-server/migrations"))?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let number = word(&entry.file_name().to_string_lossy())
                    .split('_')
                    .next()?
                    .parse()
                    .ok()?;
                Some((number, entry.path()))
            })
            .collect();
    migrations.sort();
    let mut locking = BTreeSet::new();
    let mut triggers: BTreeMap<(String, String), String> = BTreeMap::new();
    for (_, path) in migrations {
        let sql: Vec<String> = std::fs::read_to_string(path)?
            .lines()
            .map(|line| line.split("--").next().unwrap_or_default().to_owned())
            .collect();
        let sql = sql
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for (at, _) in sql.match_indices("FUNCTION ") {
            if !sql[..at].ends_with("CREATE ") && !sql[..at].ends_with("OR REPLACE ") {
                continue;
            }
            let rest = &sql[at + "FUNCTION ".len()..];
            let name = word(rest).to_owned();
            // A body stands between two equal dollar quotes.
            let Some(quote) = after(rest, " AS $").and_then(|body| body.split('$').next()) else {
                continue;
            };
            let quote = format!("${quote}$");
            let body = rest.split(quote.as_str()).nth(1).unwrap_or_default();
            let locks = [
                "FOR UPDATE",
                "FOR NO KEY UPDATE",
                "FOR SHARE",
                "FOR KEY SHARE",
                "advisory",
                "LOCK TABLE",
            ];
            if locks.iter().any(|lock| body.contains(lock)) {
                locking.insert(name);
            } else {
                locking.remove(&name);
            }
        }
        for (at, _) in sql.match_indices("TRIGGER ") {
            let rest = &sql[at + "TRIGGER ".len()..];
            let head = &sql[..at];
            if head.ends_with("CREATE ")
                || head.ends_with("OR REPLACE ")
                || head.ends_with("CONSTRAINT ")
            {
                let statement = rest.split(';').next().unwrap_or(rest);
                let Some((when, call)) = statement.split_once(" EXECUTE ") else {
                    continue;
                };
                if let (Some(table), Some(function)) =
                    (after(when, " ON "), after(call, "FUNCTION "))
                {
                    triggers.insert(
                        (word(table).to_owned(), word(rest).to_owned()),
                        word(function).to_owned(),
                    );
                }
            } else if head.ends_with("DROP ") {
                let rest = rest.strip_prefix("IF EXISTS ").unwrap_or(rest);
                if let Some(table) = after(rest, " ON ") {
                    triggers.remove(&(word(table).to_owned(), word(rest).to_owned()));
                }
            }
        }
    }
    let relations: BTreeSet<&str> = super::ADMISSION_RELATIONS_LOCK
        .split([' ', ','])
        .filter(|word| word.starts_with("game_"))
        .collect();
    assert_eq!(relations.len(), 17);
    let found: Vec<(&str, &str)> = triggers
        .iter()
        .filter(|((table, _), function)| {
            relations.contains(table.as_str()) && locking.contains(function.as_str())
        })
        .map(|((table, trigger), _)| (table.as_str(), trigger.as_str()))
        .collect();
    assert_eq!(
        found, TRIGGER_LOCKS,
        "name the lock and the owner it belongs to before a shared pass runs this trigger"
    );
    Ok(())
}

#[test]
fn the_scan_tells_a_compare_from_a_plain_write() {
    assert_eq!(
        item_writes_without_compare(
            "\"UPDATE game_item_instances SET quantity=$2 WHERE item_instance_id=$1\""
        ),
        1
    );
    assert_eq!(
        item_writes_without_compare(
            "\"UPDATE game_item_instances SET quantity=$2 WHERE item_instance_id=$1 AND quantity = $3\""
        ),
        0
    );
    let pass = "pass.run(|holder, deadline| Box::pin(async move { a(holder); }));";
    assert_eq!(memory_locks_in_a_pass(&format!("{pass} runtime.lock()")), 0);
    let pass = "pass.run(|holder, deadline, live| { live.lock(); })";
    assert_eq!(memory_locks_in_a_pass(pass), 1);
}
