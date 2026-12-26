//! Runs the dispatch generators for a package beside `crates/gameplay/dispatch`.
//!
//! The including build script mounts the generator modules by `#[path]`; this file only repeats
//! the calls of `crates/gameplay/dispatch/build.rs` with the dispatch directory as their root.

use super::{build_authored_bindings, build_mechanics, build_mounts, build_reflection};
use std::path::Path;

/// The dispatch package, seen from a sibling package directory.
pub const DISPATCH: &str = "../dispatch";

pub fn generate(dispatch: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    build_authored_bindings::generate_r4_entries(dispatch, out, &["npc-offers"])?;
    build_mechanics::generate(dispatch, out)?;
    build_reflection::generate(dispatch, out)?;
    build_mounts::mount_directory(
        &format!("{DISPATCH}/src/gameplay_transport/connection/routing"),
        "mechanic_routing_modules.rs",
        "",
    )?;
    let routing = out.join("mechanic_routing_modules.rs");
    let mounts = std::fs::read_to_string(&routing)?.replace("\nmod ", "\npub(super) mod ");
    std::fs::write(routing, mounts)?;
    Ok(())
}
