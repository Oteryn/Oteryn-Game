//! Writes the opened copy of the dispatch library and the mirror of its test modules.
//!
//! Only sources that decide the library are watched, so an edited scenario never rebuilds it.

// This crate uses only the shared per-entry generator.
#[allow(dead_code)]
#[path = "../quests/build_authored_bindings.rs"]
mod build_authored_bindings;
#[path = "../dispatch/build_mechanics.rs"]
mod build_mechanics;
#[path = "../../../apps/game-server/build_mounts.rs"]
mod build_mounts;
#[path = "../dispatch/build_reflection.rs"]
mod build_reflection;
#[path = "build/convert.rs"]
mod convert;
#[path = "build/generate.rs"]
mod generate;

use build_mechanics::emit_cargo_directive;
use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

/// Fixture modules with inherent methods for a product type; an `impl` cannot leave its crate.
const EXTENSIONS: &[&str] = &[
    // `NpcConversations`: installs decoded reward offers.
    "gameplay_transport::npc_command::reward_callbacks::fixture_offers",
    // `NpcConversations`: reads and restores the private vocation topic.
    "gameplay_transport::npc_command::first_vocation_vitals_fixture",
    // `ComposedFreshAdmission`: drives the Soulpit owner.
    "gameplay_transport::soulpit::source_owner_compat",
];

const LIBRARY: &str = "oteryn_gameplay_dispatch_open";
/// Nested items recurse through token groups in an unoptimized build script.
const STACK: usize = 64 << 20;

fn main() -> Result<(), Box<dyn Error>> {
    emit_cargo_directive("rerun-if-changed", "build.rs");
    emit_cargo_directive("rerun-if-changed", "build");
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    // An ordinary workspace build must not compile the dispatch library a second time.
    if std::env::var_os("CARGO_FEATURE_SCENARIOS").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || run(&out).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "the dispatch converter stopped")??;
    Ok(())
}

fn run(out: &Path) -> Result<(), Box<dyn Error>> {
    let dispatch = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?)
        .join(generate::DISPATCH)
        .canonicalize()?;
    generate::generate(&dispatch, out)?;
    let copy = out.join("open");
    // `cfg(test)` hooks do not cross crates: a crate split out of dispatch is added here, after the
    // generators its own build script runs. The first package keeps `crate::` for the case files.
    let packages = [convert::Package {
        name: "oteryn-gameplay-dispatch",
        directory: &dispatch,
        generated: out,
    }];
    let conversion = convert::convert(&convert::Layout {
        packages: &packages,
        out: &copy,
        library: LIBRARY,
        extensions: EXTENSIONS,
    })?;
    for input in &conversion.inputs {
        if !input.starts_with(out) {
            emit_cargo_directive("rerun-if-changed", input.display());
        }
    }
    let mut kept = BTreeSet::new();
    for (path, text) in &conversion.files {
        let path = copy.join(path);
        write_changed(&path, text)?;
        kept.insert(path);
    }
    remove_stale(&copy, &kept)?;
    write_changed(&out.join("conversion.txt"), &summary(&conversion))?;
    // Read by the build script of the scenario package as `DEP_<links>_MIRROR`.
    let mirror = copy.join(convert::MIRROR_ROOT);
    emit_cargo_directive("mirror", mirror.display());
    Ok(())
}

/// The decisions of the converter, for a person who follows up a compiler error.
fn summary(conversion: &convert::Conversion) -> String {
    let mut text = format!("{:#?}\n", conversion.counts);
    let sections = [
        (
            "hook modules in the library",
            conversion.hooks.iter().cloned().collect(),
        ),
        (
            "scenario modules in the mirror",
            conversion.scenarios.iter().cloned().collect(),
        ),
        ("test items in the mirror", conversion.moved_items.clone()),
        (
            "globs over sibling modules",
            conversion.foreign_globs.clone(),
        ),
    ];
    for (title, lines) in sections {
        let lines: Vec<String> = lines;
        text.push_str(&format!(
            "\n{title}: {}\n{}\n",
            lines.len(),
            lines.join("\n")
        ));
    }
    text
}

fn write_changed(path: &Path, text: &str) -> Result<(), Box<dyn Error>> {
    if fs::read_to_string(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn remove_stale(directory: &Path, kept: &BTreeSet<PathBuf>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            remove_stale(&path, kept)?;
        } else if !kept.contains(&path) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
