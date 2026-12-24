//! Derives the workspace source id (`OTERYN_BUILD_SOURCE`) and the game server's release id
//! (`OTERYN_GAME_SERVER_RELEASE_ID`), `RELEASE-VERSIONING-2026-12-23.md` §2.

#[path = "src/build_source.rs"]
mod build_source;

/// The one place of the server version. Library crates write the server's audit rows, and their
/// own `CARGO_PKG_VERSION` is not the server's.
const SERVER_MANIFEST: &str = "../../apps/game-server/Cargo.toml";

fn main() {
    for directive in [
        "rerun-if-env-changed=OTERYN_BUILD_SHA",
        "rerun-if-env-changed=OTERYN_BUILD_CHANNEL",
        "rerun-if-env-changed=OTERYN_BUILD_ROUTE",
        "rerun-if-changed=build.rs",
        "rerun-if-changed=src/build_source.rs",
        format!("rerun-if-changed={SERVER_MANIFEST}").as_str(),
    ] {
        println!("cargo:{directive}");
    }
    if let Err(reason) = emit() {
        eprintln!("error: {reason}");
        std::process::exit(1);
    }
}

fn emit() -> Result<(), String> {
    let source = build_source::resolve(
        input("OTERYN_BUILD_SHA")?.as_deref(),
        input("OTERYN_BUILD_CHANNEL")?.as_deref(),
        input("OTERYN_BUILD_ROUTE")?.as_deref(),
    )?;
    let manifest = std::fs::read_to_string(SERVER_MANIFEST)
        .map_err(|error| format!("{SERVER_MANIFEST}: {error}"))?;
    let release_id = build_source::server_release_id(&manifest, &source)?;
    println!("cargo:rustc-env=OTERYN_BUILD_SOURCE={source}");
    println!("cargo:rustc-env=OTERYN_GAME_SERVER_RELEASE_ID={release_id}");
    Ok(())
}

fn input(name: &str) -> Result<Option<String>, String> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{name} is not valid UTF-8")),
    }
}
