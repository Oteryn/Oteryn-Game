//! The public catalogue build compiles this crate from a staged copy of the tree that holds
//! only `BUILD_INPUTS` of `tools/game-platform-catalog/build.py`. A file embedded from outside
//! that list compiles in the workspace and fails in the staged copy.

use std::{
    error::Error,
    fs,
    path::{Component, Path, PathBuf},
};

/// This crate and its workspace dependencies, relative to the repository root.
const CRATES: [&str; 5] = [
    "crates/gameplay/content",
    "crates/gameplay/domain",
    "crates/protocol-oteryn",
    "crates/simulation-determinism",
    "crates/world-bundle",
];

fn sources(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        // Test-only files are not part of the staged library build.
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains("test"))
        {
            continue;
        }
        if path.is_dir() {
            sources(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// The library part of a source file: everything before its inline test module.
fn library_part(text: &str) -> &str {
    let mut from = 0;
    while let Some(found) = text[from..].find("#[cfg(test)]") {
        let start = from + found;
        let item = text[start..]
            .lines()
            .find(|line| !line.trim_start().starts_with("#["))
            .unwrap_or_default();
        if item.trim_start().starts_with("mod ") && item.ends_with('{') {
            return &text[..start];
        }
        from = start + 1;
    }
    text
}

fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[test]
fn every_embedded_file_is_staged_for_the_catalogue_build() -> Result<(), Box<dyn Error>> {
    let root = normalized(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
    let script = fs::read_to_string(root.join("tools/game-platform-catalog/build.py"))?;
    let inputs: Vec<PathBuf> = script
        .split_once("BUILD_INPUTS = (")
        .and_then(|(_, rest)| rest.split_once("\n)"))
        .ok_or("BUILD_INPUTS")?
        .0
        .split('"')
        .skip(1)
        .step_by(2)
        .map(|input| root.join(input))
        .collect();

    let mut checked = 0;
    let mut missing = Vec::new();
    for package in CRATES {
        let package = root.join(package);
        let mut files = Vec::new();
        sources(&package.join("src"), &mut files)?;
        for file in files {
            let text = fs::read_to_string(&file)?;
            let parent = file.parent().ok_or("source directory")?;
            for literal in library_part(&text).split('"') {
                let relative = literal.trim_start_matches('/');
                if !relative.starts_with("../") || literal.contains(['\n', '{']) {
                    continue;
                }
                // `include_*!` resolves from the file, `CARGO_MANIFEST_DIR` from the crate.
                let Some(target) = [parent, package.as_path()]
                    .map(|base| normalized(&base.join(relative)))
                    .into_iter()
                    .find(|target| target.exists())
                else {
                    continue;
                };
                checked += 1;
                if !inputs.iter().any(|input| target.starts_with(input)) {
                    missing.push(format!("{} embeds {}", file.display(), target.display()));
                }
            }
        }
    }
    assert!(checked > 100, "only {checked} embedded files were found");
    assert!(
        missing.is_empty(),
        "add these to BUILD_INPUTS in tools/game-platform-catalog/build.py: {missing:#?}"
    );
    Ok(())
}
