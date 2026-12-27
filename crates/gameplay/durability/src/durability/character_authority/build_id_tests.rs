//! One build id form in every audit row (`RELEASE-VERSIONING-2026-12-23.md` §6): no production
//! writer names the build itself.

use super::SERVER_BUILD_ID;
use crate::durability::item_mint_audit::check_technical_text;
use std::path::{Path, PathBuf};

#[path = "../../../../../../tools/architecture-check/src/dispatch_packages.rs"]
mod dispatch_packages;

fn collect(directory: &Path, sources: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with("tests") || name.ends_with("tests.rs") || name.contains("test_support") {
            continue;
        }
        if path.is_dir() {
            collect(&path, sources)?;
        } else if name.ends_with(".rs") {
            sources.push(path);
        }
    }
    Ok(())
}

#[test]
fn every_audit_writer_uses_the_one_server_build_id() -> std::io::Result<()> {
    assert!(check_technical_text(SERVER_BUILD_ID).is_ok());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut sources = Vec::new();
    for top in [
        "crates/gameplay/durability/src",
        "crates/gameplay/social/src",
        "apps/game-server/src",
    ] {
        collect(&root.join(top), &mut sources)?;
    }
    for package in dispatch_packages::dispatch_packages(&root.join("crates/gameplay"))? {
        collect(&package.join("src"), &mut sources)?;
    }
    let mut writers = 0;
    let mut offenders = Vec::new();
    for path in sources {
        let text = std::fs::read_to_string(&path)?;
        let production = text.split("mod tests {").next().unwrap_or_default();
        for value in production.split("server_build_id:").skip(1) {
            let value = value.trim_start();
            writers += usize::from(value.contains("SERVER_BUILD_ID"));
            if value.starts_with('"') || value.starts_with("env!") {
                let value: String = value.chars().take(40).collect();
                offenders.push(format!("{}: {value}", path.display()));
            }
        }
    }
    assert!(writers > 50, "the scan found only {writers} writers");
    assert!(offenders.is_empty(), "{}", offenders.join("\n"));
    Ok(())
}
