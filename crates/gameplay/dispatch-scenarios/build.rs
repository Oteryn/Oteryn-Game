//! Mounts the dispatch scenarios of one PostgreSQL shard, as `../dispatch/build.rs` does.

// This crate uses only the shared per-entry generator.
#[allow(dead_code)]
#[path = "../quests/build_authored_bindings.rs"]
mod build_authored_bindings;
#[path = "../dispatch/build_mechanics.rs"]
mod build_mechanics;
#[path = "../../../apps/game-server/build_mounts.rs"]
mod build_mounts;
#[path = "../dispatch/build_pg_shards.rs"]
mod build_pg_shards;
#[path = "../dispatch-open/build/generate.rs"]
mod generate;

use build_mechanics::emit_cargo_directive;
use generate::DISPATCH;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    emit_cargo_directive("rerun-if-changed", "build.rs");
    emit_cargo_directive(
        "rustc-check-cfg",
        "cfg(oteryn_dispatch_test_archive, values(\"common\", \"dedicated\"))",
    );
    if std::env::var_os("CARGO_FEATURE_SCENARIOS").is_none() {
        return Ok(());
    }
    let dispatch = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?)
        .join(DISPATCH)
        .canonicalize()?;
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    // Two registry tests compare the generated routes with their sources.
    generate::generate(&dispatch, &out)?;
    for (directory, mounts) in [
        ("postgres_tests/support", "postgres_test_support_mounts.rs"),
        ("postgres_tests", "postgres_tests_mounts.rs"),
    ] {
        // The resolved path keeps `Location`s as short as in the original package.
        let directory = dispatch.join("src/gameplay_transport").join(directory);
        let directory = directory.to_str().ok_or("mount path is not UTF-8")?;
        build_mounts::mount_directory(directory, mounts, "")?;
    }
    build_pg_shards::configure(&dispatch, &out)?;

    let mirror = std::env::var("DEP_OTERYN_GAMEPLAY_DISPATCH_OPEN_MIRROR")?;
    emit_cargo_directive("rustc-env", format_args!("OTERYN_DISPATCH_MIRROR={mirror}"));
    // The test files are compiled in place and read their fixtures from the dispatch package.
    emit_cargo_directive(
        "rustc-env",
        format_args!("CARGO_MANIFEST_DIR={}", dispatch.display()),
    );
    emit_cargo_directive("rustc-env", "CARGO_PKG_NAME=oteryn-gameplay-dispatch");
    Ok(())
}
