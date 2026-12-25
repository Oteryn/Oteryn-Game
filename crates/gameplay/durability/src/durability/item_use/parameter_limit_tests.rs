//! The WP3 first-slice runtime pool refuses a statement with more than 32 bind parameters
//! (`vendor/sqlx-postgres-0.9.1/src/connection/executor.rs`, contract
//! `DFR-PG-PARAMETER-DESCRIPTION-PARAMETERS`). Literal positional placeholders above that ceiling
//! fail only at run time, on the production pool, so these checks keep them out at build time.

use std::path::{Path, PathBuf};

use super::ITEM_USE_RECORD_INSERT;

const PARAMETER_CEILING: u32 = 32;
const CONTRACT: &str =
    "docs/contracts/resource-limits/entries/0167-DFR-PG-PARAMETER-DESCRIPTION-PARAMETERS.json";

/// Every positional placeholder (`$N`) in `text` that is not part of a longer identifier.
fn placeholders(text: &str) -> Vec<u32> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'$' {
            continue;
        }
        let joined = index
            .checked_sub(1)
            .and_then(|previous| bytes.get(previous))
            .is_some_and(|previous| previous.is_ascii_alphanumeric() || *previous == b'_');
        if joined {
            continue;
        }
        let digits: String = bytes
            .iter()
            .skip(index + 1)
            .take_while(|digit| digit.is_ascii_digit())
            .map(|digit| char::from(*digit))
            .collect();
        if let Ok(number) = digits.parse() {
            found.push(number);
        }
    }
    found
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Test targets, test modules and test support: their pools are not the runtime pool.
fn is_test_source(path: &Path) -> bool {
    path.components().any(|part| {
        let part = part.as_os_str().to_string_lossy();
        part.ends_with("tests")
            || part.ends_with("tests.rs")
            || part.ends_with("_test.rs")
            || part.starts_with("test_")
            || part.contains("test_support")
    })
}

fn collect_sources(directory: &Path, sources: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            collect_sources(&path, sources);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            sources.push(path);
        }
    }
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn the_contract_still_names_the_ceiling() -> TestResult {
    let contract = std::fs::read_to_string(repository_root().join(CONTRACT))?;
    assert!(
        contract.contains(&format!("\"hard_maximum\": {PARAMETER_CEILING}")),
        "{CONTRACT} no longer names {PARAMETER_CEILING}"
    );
    Ok(())
}

#[test]
fn the_item_use_record_insert_stays_within_the_runtime_ceiling() {
    let highest = placeholders(ITEM_USE_RECORD_INSERT).into_iter().max();
    assert!(
        highest.is_some_and(|highest| highest <= PARAMETER_CEILING),
        "the item USE record insert binds up to {highest:?}, above ${PARAMETER_CEILING}"
    );
}

#[test]
fn no_runtime_query_names_a_placeholder_above_the_ceiling() {
    let root = repository_root();
    let mut sources = Vec::new();
    for top in ["crates", "apps"] {
        collect_sources(&root.join(top), &mut sources);
    }
    assert!(
        !sources.is_empty(),
        "no Rust sources under {}",
        root.display()
    );
    let mut offenders = Vec::new();
    for path in sources {
        let relative = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
        if is_test_source(&relative) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (line, content) in text.lines().enumerate() {
            if let Some(highest) = placeholders(content)
                .into_iter()
                .filter(|number| *number > PARAMETER_CEILING)
                .max()
            {
                offenders.push(format!("{}:{} ${highest}", relative.display(), line + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "runtime SQL above the {PARAMETER_CEILING}-parameter WP3 ceiling:\n{}",
        offenders.join("\n")
    );
}
