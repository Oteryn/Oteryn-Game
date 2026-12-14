//! Source inventory for gradual adoption. This is a heuristic report, not a CI gate.
use std::collections::BTreeSet;
use std::path::Path;

const RULES: &[(&str, &[&str], &[&str])] = &[
    (
        "logout",
        &[
            ".logout(",
            "logout_once(",
            "logout_retrying_busy(",
            "encode_logout_intent(",
        ],
        &["harness_support::asserted_logout("],
    ),
    (
        "route",
        &[
            ".step(",
            ".step_retrying(",
            "walk(",
            "route_around_occupant(",
        ],
        &["harness_support::route_occupant("],
    ),
    (
        "damage",
        &[
            "health_percent",
            "damage_delta",
            "damage_taken",
            "hp_delta",
            "expected_damage",
        ],
        &["harness_support::server_damage_oracle("],
    ),
    (
        "capacity",
        &[
            "InventoryCapacity",
            "inventory_capacity(",
            "free_capacity",
            "CapacityAudit",
        ],
        &["CapacityAssertions::new("],
    ),
    (
        "replay",
        &["E2E_ALL_CAPTURE_DIR", "fn e2e_", "replay_capture"],
        &["harness_support::replay_production_path("],
    ),
];

fn collect(root: &Path, dir: &Path, findings: &mut BTreeSet<String>) -> super::TestResult {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect(root, &path, findings)?;
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with(".rs") {
            continue;
        }
        let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        if relative.contains("/harness_support") {
            continue;
        }
        let source = std::fs::read_to_string(&path)?;
        if !name.contains("_row_")
            && !name.contains("e2e")
            && !source.contains("E2E_ALL_CAPTURE_DIR")
        {
            continue;
        }
        for (category, indicators, helpers) in RULES {
            // Report raw indicators even in mixed or partially migrated files. A
            // single helper use elsewhere in the file must not hide a bypass.
            if source.lines().any(|line| {
                let line = line.trim_start();
                !line.starts_with("//")
                    && indicators.iter().any(|indicator| line.contains(indicator))
                    && !helpers.iter().any(|helper| line.contains(helper))
            }) {
                findings.insert(format!("{category}\t{relative}"));
            }
        }
    }
    Ok(())
}

#[test]
fn shared_harness_adoption_inventory_is_report_only() -> super::TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut findings = BTreeSet::new();
    for dir in ["apps", "crates", "tools"] {
        collect(&root, &root.join(dir), &mut findings)?;
    }
    let allowlist: BTreeSet<_> = include_str!("audit_allowlist.tsv")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .collect();
    for finding in &findings {
        let label = if allowlist.contains(finding.as_str()) {
            "ALLOWLISTED"
        } else {
            "NEW"
        };
        println!("SHARED_AUDIT {label}\t{finding}");
    }
    for stale in allowlist.iter().filter(|item| !findings.contains(**item)) {
        println!("SHARED_AUDIT REMOVE\t{stale}");
    }
    Ok(())
}
