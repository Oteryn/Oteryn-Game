mod formulas;
mod refusal;
mod sql;
mod ui;

#[cfg(test)]
mod tests;

use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

const PARITY_DIR: &str = "tools/qualification/parity";
const INVENTORY: &str = include_str!("../../../qualification/parity/allowlist-inventory.tsv");
const APPROVED_INVENTORY_SHA256: &str =
    "706e057c6ec65a59323daed3c6b32ab9459d586fc116ce06efba63bcb783f8c0";
const DETECTORS: [&str; 4] = ["formulas", "refusal", "sql_reads", "ui"];

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Site {
    path: String,
    line: usize,
    subject: String,
}

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Exception {
    id: String,
    lane: String,
    site: Site,
}

fn exception(record: &str) -> Result<Exception, String> {
    let fields: Vec<_> = record.split_whitespace().collect();
    let [id, lane, location, subject] = fields.as_slice() else {
        return Err(format!("expected id lane file:line subject: {record}"));
    };
    let (path, number) = location
        .rsplit_once(':')
        .ok_or_else(|| format!("expected file:line: {record}"))?;
    Ok(Exception {
        id: (*id).into(),
        lane: (*lane).into(),
        site: Site {
            path: path.into(),
            line: number
                .parse()
                .map_err(|error| format!("{record}: {error}"))?,
            subject: (*subject).into(),
        },
    })
}

fn records(input: &str) -> impl Iterator<Item = &str> {
    input
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

fn validate_inventory() -> Result<(), String> {
    let digest = Sha256::digest(INVENTORY.replace("\r\n", "\n"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if digest != APPROVED_INVENTORY_SHA256 {
        return Err("the approved exception inventory is fixed; remove resolved entries from the active allowlists".into());
    }
    let mut sites = BTreeSet::new();
    for line in records(INVENTORY) {
        let (detector, record) = line
            .split_once('\t')
            .ok_or_else(|| format!("missing detector in inventory: {line}"))?;
        let entry = exception(record)?;
        if !DETECTORS.contains(&detector) || !sites.insert((detector, entry.site)) {
            return Err(format!(
                "unknown detector or repeated site in inventory: {line}"
            ));
        }
    }
    Ok(())
}

fn allowlist(root: &Path, detector: &str) -> Result<Vec<Exception>, String> {
    let path = root.join(PARITY_DIR).join(format!("{detector}.allowlist"));
    let input =
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let approved = records(INVENTORY)
        .filter_map(|line| line.split_once('\t'))
        .filter(|(owner, _)| *owner == detector)
        .map(|(_, record)| exception(record))
        .collect::<Result<BTreeSet<_>, _>>()?;
    shrink_only(&input, &approved).map_err(|error| format!("{}: {error}", path.display()))
}

fn shrink_only(input: &str, approved: &BTreeSet<Exception>) -> Result<Vec<Exception>, String> {
    let mut seen = BTreeSet::new();
    let mut active = Vec::new();
    for line in records(input) {
        let (record, behaviour) = line
            .split_once(" | ")
            .ok_or_else(|| format!("expected a one-line behaviour: {line}"))?;
        if behaviour.trim().is_empty() {
            return Err(format!("expected a one-line behaviour: {line}"));
        }
        let entry = exception(record)?;
        if !approved.contains(&entry) {
            return Err(format!("entry is outside the approved inventory: {record}"));
        }
        if !seen.insert(Site {
            path: entry.site.path.clone(),
            line: entry.site.line,
            subject: entry.site.subject.clone(),
        }) {
            return Err(format!("duplicate entry: {record}"));
        }
        active.push(entry);
    }
    Ok(active)
}

fn require_no_new(sites: &BTreeSet<Site>, allowed: &[Exception]) -> Result<(), String> {
    let allowed_sites = allowed
        .iter()
        .map(|entry| &entry.site)
        .collect::<BTreeSet<_>>();
    report(sites.iter().filter(|site| !allowed_sites.contains(site)))
}

fn require_live(sites: &BTreeSet<Site>, allowed: &[Exception]) -> Result<(), String> {
    let stale: Vec<_> = allowed
        .iter()
        .filter(|entry| !sites.contains(&entry.site))
        .map(|entry| {
            format!(
                "{} ({}): {}:{} {}",
                entry.id, entry.lane, entry.site.path, entry.site.line, entry.site.subject
            )
        })
        .collect();
    if stale.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "remove stale allowlist entries:\n{}",
            stale.join("\n")
        ))
    }
}

fn report<'a>(sites: impl Iterator<Item = &'a Site>) -> Result<(), String> {
    let lines: Vec<_> = sites
        .map(|site| format!("{}:{} {}", site.path, site.line, site.subject))
        .collect();
    if lines.is_empty() {
        Ok(())
    } else {
        Err(lines.join("\n"))
    }
}

#[cfg(test)]
fn workspace_root() -> Result<PathBuf, String> {
    let current = std::env::current_dir().map_err(|error| error.to_string())?;
    current
        .ancestors()
        .find(|path| Path::new(path).join("workspace-boundaries.toml").is_file())
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot locate the workspace checkout".into())
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    validate_inventory()?;
    ui::validate(root)?;
    sql::validate(root)?;
    refusal::validate(root)?;
    formulas::validate(root)
}
