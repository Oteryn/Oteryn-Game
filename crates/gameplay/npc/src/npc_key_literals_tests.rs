//! NPC keys belong in entry files. The production sources that still hold them are listed with
//! their present counts, and the list only shrinks.

use std::{collections::BTreeMap, path::Path};

const LIST: &str = include_str!("../tests/fixtures/npc_key_literals.txt");
const LIST_PATH: &str = "crates/gameplay/npc/tests/fixtures/npc_key_literals.txt";
const DOC: &str = "content/npcs/talk/README.md";
const LITERAL: &str = "oteryn:npc.";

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
        let literals = text.matches(LITERAL).count();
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
                "{path}: {now} NPC key literals, {before} listed. Put NPC talk in entry files, \
                 see {DOC}; put the keys of a test in a *_tests.rs file"
            ));
        }
    }
    for (path, &before) in listed {
        let now = found.get(path).copied().unwrap_or(0);
        if now < before {
            problems.push(format!(
                "{path}: {now} NPC key literals, {before} listed. Lower the number in \
                 {LIST_PATH}, or remove the row at 0"
            ));
        }
    }
    problems
}

#[test]
fn production_rust_gains_no_npc_key_literal() -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeMap::new();
    count(&root, &root, &mut found)?;
    found.retain(|path, _| !is_test(path));
    let problems = problems(&listed(LIST)?, &found);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn a_changed_count_fails_in_both_directions() -> Result<(), String> {
    let list = listed("talk/a.rs 2\ntalk/b.rs 1\n")?;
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
    let same = [("talk/a.rs", 2), ("talk/b.rs", 1)];
    refused(&[same[0], same[1], ("talk/c.rs", 1)], "talk/c.rs", DOC);
    refused(&[("talk/a.rs", 3), same[1]], "talk/a.rs", DOC);
    refused(&[("talk/a.rs", 1), same[1]], "talk/a.rs", LIST_PATH);
    refused(&[same[0]], "talk/b.rs", LIST_PATH);
    assert!(problems(&list, &list).is_empty());
    for text in [
        "talk/b.rs 1\ntalk/a.rs 2\n",
        "talk/a.rs 1\ntalk/a.rs 2\n",
        "talk/a.rs\n",
    ] {
        assert!(listed(text).is_err(), "{text}");
    }
    Ok(())
}
