//! Quest keys belong in entry files. The production sources that still hold them are listed with
//! their present counts, and the list only shrinks.

use std::{collections::BTreeMap, path::Path};

const LIST: &str = include_str!("../tests/fixtures/quest_key_literals.txt");
const LIST_PATH: &str = "crates/gameplay/quests/tests/fixtures/quest_key_literals.txt";
const DOC: &str = "tools/content-schema/quest-authoring/data-only-quests.md";
const LITERALS: [&str; 3] = [
    "oteryn:quest.",
    "oteryn:quest-progress/",
    "oteryn:quest-transition/",
];
/// Definition hashes that saved Characters hold, by quest key.
const PUBLISHED_PINS: &str = "quest/published_quest_pins.rs";
/// Files that only a `#[cfg(test)]` module mounts, under a name that does not say so.
const TEST_FILES: [&str; 9] = [
    "quest/authored_bindings/collection/r4a4_royal_costume_collection.rs",
    "quest/batch3_a/bigfoot_burden.rs",
    "quest/batch3_a/in_service_of_yalahar.rs",
    "quest/batch3_a/the_cursed_crystal.rs",
    "quest/npc_rules/engnpc_finales.rs",
    "quest/r4a5_claim_sets.rs",
    "quest/reward_callbacks/r4a3_callback_entries.rs",
    "quest/reward_callbacks/receipt_test_base.rs",
    "quest/source_deaths/r4a4_source_deaths.rs",
];

/// A test file by its name (`tests.rs`, `*_tests.rs`) or its `tests` directory.
fn is_test(path: &str) -> bool {
    path == "tests.rs"
        || path.ends_with("/tests.rs")
        || path.ends_with("_tests.rs")
        || path.split('/').any(|directory| directory == "tests")
}

/// The Rust files under `directory` that hold a literal, comments and inline tests included.
fn count(root: &Path, directory: &Path, found: &mut BTreeMap<String, usize>) -> Result<(), String> {
    let read = |error: std::io::Error| format!("{}: {error}", directory.display());
    for entry in std::fs::read_dir(directory).map_err(read)? {
        let path = entry.map_err(read)?.path();
        if path.is_dir() {
            count(root, &path, found)?;
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let name = path
            .strip_prefix(root)
            .map_err(|error| error.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&path).map_err(|error| format!("{name}: {error}"))?;
        let literals: usize = LITERALS
            .iter()
            .map(|literal| text.matches(literal).count())
            .sum();
        if literals > 0 {
            found.insert(name, literals);
        }
    }
    Ok(())
}

fn listed(text: &str) -> Result<BTreeMap<String, usize>, String> {
    let mut rows: BTreeMap<String, usize> = BTreeMap::new();
    for line in text.lines() {
        let (path, count) = line.split_once(' ').ok_or_else(|| format!("row {line}"))?;
        let count = count
            .parse::<usize>()
            .map_err(|error| format!("row {line}: {error}"))?;
        if rows
            .last_key_value()
            .is_some_and(|(last, _)| last.as_str() >= path)
        {
            return Err(format!(
                "row {line}: sort the list by path, one row per file"
            ));
        }
        rows.insert(path.to_owned(), count);
    }
    Ok(rows)
}

fn problems(listed: &BTreeMap<String, usize>, found: &BTreeMap<String, usize>) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, &now) in found {
        let before = listed.get(path).copied().unwrap_or(0);
        if now > before {
            problems.push(format!(
                "{path}: {now} quest key literals, {before} listed. Put quest keys in entry files, \
                 see {DOC}; put the keys of a test in a *_tests.rs file"
            ));
        }
    }
    for (path, &before) in listed {
        let now = found.get(path).copied().unwrap_or(0);
        if now < before {
            problems.push(format!(
                "{path}: {now} quest key literals, {before} listed. Lower the number in \
                 {LIST_PATH}, or remove the row at 0"
            ));
        }
    }
    problems
}

#[test]
fn production_rust_gains_no_quest_key_literal() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeMap::new();
    count(&root, &root, &mut found)?;
    for path in TEST_FILES.iter().chain([&PUBLISHED_PINS]) {
        assert!(found.contains_key(*path), "{path}: stale exemption");
    }
    found.retain(|path, _| {
        !is_test(path) && path != PUBLISHED_PINS && !TEST_FILES.contains(&path.as_str())
    });
    let problems = problems(&listed(LIST)?, &found);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn a_changed_count_fails_in_both_directions() -> Result<(), String> {
    let list = listed("quest/a.rs 2\nquest/b.rs 1\n")?;
    let refused = |rows: &[(&str, usize)], path: &str, reason: &str| {
        let found = rows
            .iter()
            .map(|&(path, count)| (path.to_owned(), count))
            .collect();
        let problems = problems(&list, &found);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].starts_with(path) && problems[0].contains(reason),
            "{problems:?}"
        );
    };
    let same = [("quest/a.rs", 2), ("quest/b.rs", 1)];
    refused(&[same[0], same[1], ("quest/c.rs", 1)], "quest/c.rs", DOC);
    refused(&[("quest/a.rs", 3), same[1]], "quest/a.rs", DOC);
    refused(&[("quest/a.rs", 1), same[1]], "quest/a.rs", LIST_PATH);
    refused(&[same[0]], "quest/b.rs", LIST_PATH);
    assert!(problems(&list, &list).is_empty());
    for text in [
        "quest/b.rs 1\nquest/a.rs 2\n",
        "quest/a.rs 1\nquest/a.rs 2\n",
        "quest/a.rs\n",
    ] {
        assert!(listed(text).is_err(), "{text}");
    }
    Ok(())
}
