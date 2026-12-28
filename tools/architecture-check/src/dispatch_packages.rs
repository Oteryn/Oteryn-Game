//! The packages that hold what was one package, `crates/gameplay/dispatch`.
//!
//! A source scan of the gameplay transport walks all of them, so that a file that moves from one
//! to another stays in every check. The tests of the gameplay packages mount this file too.

use std::path::{Path, PathBuf};

/// Test packages: they hold copies or mounts of the same sources, no product code.
const TEST_PACKAGES: [&str; 2] = ["dispatch-open", "dispatch-scenarios"];

/// `dispatch` and every product package `dispatch-<name>` below `crates/gameplay`, sorted.
pub(crate) fn dispatch_packages(gameplay: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut packages = Vec::new();
    for entry in std::fs::read_dir(gameplay)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if (name == "dispatch" || name.starts_with("dispatch-"))
            && !TEST_PACKAGES.contains(&name.as_ref())
            && path.join("src").is_dir()
        {
            packages.push(path);
        }
    }
    packages.sort();
    if packages.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("no dispatch package below {}", gameplay.display()),
        ));
    }
    Ok(packages)
}

/// Where the transport sources of each package begin: `src/gameplay_transport` of `dispatch`,
/// whose other directories hold lifted tests, and all of `src` of the others.
#[allow(dead_code)] // Each scan that mounts this file uses one of the two functions.
pub(crate) fn transport_roots(gameplay: &Path) -> std::io::Result<Vec<PathBuf>> {
    Ok(dispatch_packages(gameplay)?
        .into_iter()
        .map(|package| {
            if package.ends_with("dispatch") {
                package.join("src/gameplay_transport")
            } else {
                package.join("src")
            }
        })
        .collect())
}
