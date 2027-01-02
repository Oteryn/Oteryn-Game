//! The packages whose sources the open library copies: the one place to edit for a further one.

use std::path::{Path, PathBuf};

/// Directories below `crates/gameplay`. The first one is the root of the library, so the scenario
/// files keep their `crate::` paths; each further one becomes a module of it.
///
/// A package split out of dispatch (`dispatch-core`, `dispatch-store`, ..) normally stays off this
/// list: the open library links it with `test-support`, as the tests of dispatch do. Open one only
/// when a scenario needs a private member that `test-support` cannot offer, and then open every
/// listed or linked package that depends on it too, or its types exist twice. What its own build
/// script writes has to be written by `generate.rs` as well.
pub const OPENED: &[&str] = &["dispatch"];

/// Name and directory of every opened package, seen from the package at `manifest`.
pub fn opened(manifest: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    OPENED
        .iter()
        .map(|name| {
            let directory = manifest.join("..").join(name).canonicalize()?;
            Ok((format!("oteryn-gameplay-{name}"), directory))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dependencies on packages split out of dispatch, with whether `test-support` is on.
    fn split_packages(manifest: &str) -> Vec<(&str, bool)> {
        let mut found: Vec<(&str, bool)> = Vec::new();
        for line in manifest.lines() {
            let Some((name, value)) = line.split_once(" = {") else {
                continue;
            };
            // The scenario package also links the library itself.
            let library = name == "oteryn-gameplay-dispatch-open";
            if library || !name.starts_with("oteryn-gameplay-dispatch-") {
                continue;
            }
            let support = value.contains("\"test-support\"");
            match found.iter_mut().find(|(known, _)| *known == name) {
                Some((_, known)) => *known |= support,
                None => found.push((name, support)),
            }
        }
        found.sort_unstable();
        found
    }

    #[test]
    fn every_split_package_is_opened_or_linked_as_dispatch_links_it() -> std::io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |package: &str| {
            std::fs::read_to_string(root.join("..").join(package).join("Cargo.toml"))
        };
        let packages = opened(root)?;
        let is_opened = |name: &str| packages.iter().any(|(opened, _)| opened == name);
        assert!(is_opened("oteryn-gameplay-dispatch"));
        let dispatch = read("dispatch")?;
        let mut expected = split_packages(&dispatch);
        assert!(expected.contains(&("oteryn-gameplay-dispatch-core", true)));
        expected.retain(|(name, _)| !is_opened(name));
        for package in ["dispatch-open", "dispatch-scenarios"] {
            assert_eq!(split_packages(&read(package)?), expected, "{package}");
        }
        Ok(())
    }
}
