mod formulas;
mod refusal;
mod sql;
mod ui;

use std::collections::BTreeSet;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Site {
    path: String,
    line: usize,
    subject: String,
}

#[derive(Debug)]
struct Exception {
    id: String,
    lane: String,
    site: Site,
}

fn exceptions(input: &str) -> Result<Vec<Exception>, String> {
    input
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            let [id, lane, location, subject] = fields.as_slice() else {
                return Err(format!("expected id lane file:line subject: {line}"));
            };
            let (path, number) = location
                .rsplit_once(':')
                .ok_or_else(|| format!("expected file:line: {line}"))?;
            Ok(Exception {
                id: (*id).into(),
                lane: (*lane).into(),
                site: Site {
                    path: path.into(),
                    line: number.parse().map_err(|error| format!("{line}: {error}"))?,
                    subject: (*subject).into(),
                },
            })
        })
        .collect()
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
    ui::validate(root)?;
    sql::validate(root)?;
    refusal::validate(root)?;
    formulas::validate(root)
}
