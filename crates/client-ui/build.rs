//! Step 1 composition seam: validate additive sources and generate private descriptors.
#[path = "../../tools/architecture-check/src/client_fragments.rs"]
mod client_fragments;
#[path = "src/components/localization/build.rs"]
mod localization_build;

#[path = "build_support/spell_metadata.rs"]
mod spell_metadata;
use std::path::Path;

/// Every supported default key as an id and its upper-case chord.
fn registered_keys(entries: &[serde_json::Value]) -> Result<String, String> {
    let mut source = String::from("static REGISTERED_KEYS: &[(&str, &str)] = &[\n");
    for entry in entries {
        if entry["kind"] == "keybindings" && entry["status"] == "supported" {
            let id = entry["id"].as_str().ok_or("key id")?;
            let chord = entry["chord"].as_str().ok_or("key chord")?.to_uppercase();
            source.push_str(&format!("    ({id:?}, {chord:?}),\n"));
        }
    }
    source.push_str("];\n");
    Ok(source)
}

fn run() -> Result<(), String> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let root = Path::new(&manifest).join("../..");
    let out = std::env::var("OUT_DIR").map_err(|e| e.to_string())?;
    spell_metadata::generate(&root, Path::new(&out))?;
    localization_build::generate(Path::new(&manifest), Path::new(&out))?;
    for path in [
        "crates/client-ui/src/features",
        "crates/protocol-oteryn/capabilities",
        "crates/session/src",
        "docs/contracts/protocol-oteryn/v1/registry/command_types",
        "tools/architecture-check/client-fragment.schema.json",
        "tools/architecture-check/client-unsupported-baseline.json",
        "tools/architecture-check/client-unsupported-baseline.d",
        "tools/architecture-check/src/client_fragments.rs",
        "tools/architecture-check/src/client_fragments",
    ] {
        let path = root.join(path);
        // Cargo reruns the script on every build for a watched path that does not exist.
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let (entries, coverage) = client_fragments::scan(&root)?;
    for entry in entries
        .iter()
        .filter(|entry| entry["entry_owner"] == "native")
    {
        for field in ["entry", "reducer", "test"] {
            if let Some((file, _)) = entry[field]
                .as_str()
                .and_then(|symbol| symbol.split_once("::"))
            {
                for native in [
                    "crates/client-play/src",
                    "crates/client-kit/src",
                    "crates/client-character/src",
                    "crates/client-cyclopedia/src",
                    "crates/client-hud/src",
                    "crates/client-items/src",
                    "crates/client-options/src",
                    "crates/client-trade/src",
                    "apps/client/src",
                ] {
                    let source = root.join(native).join(file);
                    if source.is_file() {
                        println!("cargo:rerun-if-changed={}", source.display());
                    }
                }
            }
        }
    }
    let (rust, report) = client_fragments::render(&entries, &coverage)?;
    std::fs::write(Path::new(&out).join("client_registrations.rs"), rust)
        .map_err(|e| e.to_string())?;
    std::fs::write(
        Path::new(&out).join("registered_keys.rs"),
        registered_keys(&entries)?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        Path::new(&out).join("client-mechanic-coverage.json"),
        report,
    )
    .map_err(|e| e.to_string())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("client registrations: {error}");
        std::process::exit(1);
    }
}
