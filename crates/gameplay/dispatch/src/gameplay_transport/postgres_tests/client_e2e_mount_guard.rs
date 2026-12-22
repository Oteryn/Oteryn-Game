//! A file in `client_e2e/` runs only when some test module mounts it by hand. This guard fails on
//! a file that no `#[path]` attribute or `include!` names.

use std::path::{Path, PathBuf};

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

#[test]
fn every_client_e2e_file_is_mounted() -> Result<(), Box<dyn std::error::Error>> {
    let transport = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gameplay_transport");
    let mut sources = Vec::new();
    rust_files(&transport, &mut sources)?;
    let mut mounts = Vec::new();
    for source in sources {
        for line in std::fs::read_to_string(source)?.lines() {
            let line = line.trim_start();
            if line.starts_with("#[path = \"") || line.starts_with("include!(\"") {
                mounts.push(line.to_owned());
            }
        }
    }
    let mut cases = Vec::new();
    rust_files(&transport.join("postgres_tests/client_e2e"), &mut cases)?;
    assert!(!cases.is_empty(), "no client_e2e files found");
    let mut unmounted = Vec::new();
    for case in cases {
        let name = case
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("client_e2e file name")?;
        let target = format!("client_e2e/{name}\"");
        if !mounts.iter().any(|mount| mount.contains(&target)) {
            unmounted.push(name.to_owned());
        }
    }
    assert!(
        unmounted.is_empty(),
        "unmounted client_e2e files: {unmounted:?}"
    );
    Ok(())
}
