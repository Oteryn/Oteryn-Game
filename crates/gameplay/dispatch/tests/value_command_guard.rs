//! Value command inventory guard. The production dispatcher expands every
//! `.mechanic` command list into its route table. Require an explicit row per
//! (mechanic, command ID), including routes reviewed as outside the inventory.
//! Treat a route family as value-capable if any branch can reach an item
//! custody, mint, burn, attribute or balance writer (including through a
//! callback). Classify its entire command list conservatively, since reads in
//! those families can also reconcile a previously interrupted write.
//! A new wire ID or mechanic fails closed until classified. A new payload
//! variant or a changed write path under an existing wire ID needs review.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const REGISTRY: &str = include_str!("value_commands.tsv");

#[test]
fn value_command_guard() -> Result<(), Box<dyn std::error::Error>> {
    // Nextest archives can run in a remapped checkout on a different machine.
    let root = [
        Path::new(env!("CARGO_MANIFEST_DIR")),
        Path::new("."),
        Path::new("crates/gameplay/dispatch"),
    ]
    .into_iter()
    .find(|root| root.join("mechanics").is_dir())
    .ok_or("dispatch mechanic manifests missing from the test checkout")?;
    let mut registered = BTreeMap::new();
    for line in REGISTRY.lines().filter(|line| !line.starts_with('#')) {
        let mut row = line.split('\t');
        let mechanic = row.next().ok_or("registry mechanic")?;
        let id: u32 = row.next().ok_or("registry command ID")?.parse()?;
        let case = row.next().ok_or("registry case")?;
        assert!(row.next().is_none(), "extra registry field: {line}");
        assert!(
            case == "outside" || case == "pending" || case.starts_with("antidup_"),
            "invalid case: {line}"
        );
        assert!(
            registered.insert((mechanic, id), case).is_none(),
            "duplicate row: {line}"
        );
    }

    let mut production = BTreeSet::new();
    for entry in std::fs::read_dir(root.join("mechanics"))? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "mechanic")
        {
            let source = std::fs::read_to_string(path)?;
            let mechanic = source
                .lines()
                .find_map(|line| line.strip_prefix("name="))
                .ok_or("mechanic name")?;
            let commands = source
                .lines()
                .find_map(|line| line.strip_prefix("commands="))
                .ok_or("mechanic commands")?;
            for id in commands.split(',') {
                assert!(production.insert((mechanic.to_owned(), id.parse::<u32>()?)));
            }
        }
    }

    let inventory: BTreeSet<_> = registered
        .keys()
        .map(|&(name, id)| (name.to_owned(), id))
        .collect();
    let missing: Vec<_> = production.difference(&inventory).collect();
    let stale: Vec<_> = inventory.difference(&production).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "unclassified: {missing:?}, stale: {stale:?}"
    );

    let source = root.join("src/gameplay_transport/postgres_tests");
    for ((mechanic, id), case) in registered {
        match case {
            "outside" => {}
            "pending" => eprintln!("ANTIDUP_PENDING mechanic={mechanic} command={id}"),
            case => assert!(
                case_exists(&source, case)?,
                "missing case {case} for {mechanic} {id}"
            ),
        }
    }
    for line in REGISTRY
        .lines()
        .skip_while(|line| *line != "# Pending suboperations on exercised wire IDs")
        .skip(1)
    {
        eprintln!("ANTIDUP_PENDING {}", line.trim_start_matches("# "));
    }
    Ok(())
}

fn case_exists(dir: &Path, case: &str) -> std::io::Result<bool> {
    let test_signature = format!("#[test]fn{case}(");
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            if case_exists(&path, case)? {
                return Ok(true);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && std::fs::read_to_string(path)?
                .split_whitespace()
                .collect::<String>()
                .contains(&test_signature)
        {
            return Ok(true);
        }
    }
    Ok(false)
}
