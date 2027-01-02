#[path = "build_support/house_towns.rs"]
mod house_towns;

#[path = "build_support/npc_looks.rs"]
mod npc_looks;

#[path = "build_support/play_features.rs"]
mod play_features;

#[path = "build_support/preference_bindings.rs"]
mod preference_bindings;

#[path = "build_support/spell_parameters.rs"]
mod spell_parameters;

/// The same rule as `apps/client/build.rs`: `cfg(bevy_shell)` is on for every Windows build;
/// elsewhere the `bevy-shell` feature, which `oteryn-client` forwards, opts in.
fn emit_bevy_shell_cfg() -> bool {
    println!("cargo:rustc-check-cfg=cfg(bevy_shell)");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let bevy_shell =
        target_os == "windows" || std::env::var_os("CARGO_FEATURE_BEVY_SHELL").is_some();
    if bevy_shell {
        println!("cargo:rustc-cfg=bevy_shell");
    }
    bevy_shell
}

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    let bevy_shell = emit_bevy_shell_cfg();
    let manifest = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let root = std::path::Path::new(&manifest);
    println!("cargo:rerun-if-changed=src/features");
    println!("cargo:rerun-if-changed=build_support/play_features.rs");
    println!("cargo:rerun-if-changed=../../crates/protocol-oteryn/capabilities");
    let (generated, tests) =
        play_features::generate(&root.join("src/features"), &root.join("../.."))?;
    println!("cargo:rerun-if-changed=../../crates/client-ui/src/features");
    let bindings = preference_bindings::generate(&root.join("../.."))?;
    let out = std::env::var("OUT_DIR").map_err(|e| e.to_string())?;
    if bevy_shell {
        println!("cargo:rerun-if-changed=../../content/world/placements");
        let towns = oteryn_client_assets::world::depot_town_ids(&root.join("../.."))?
            .into_iter()
            .collect::<Vec<_>>();
        std::fs::write(
            std::path::Path::new(&out).join("depot_town_ids.rs"),
            format!("{towns:?}"),
        )
        .map_err(|error| error.to_string())?;
    }
    println!("cargo:rerun-if-changed=build_support/house_towns.rs");
    house_towns::generate(root, std::path::Path::new(&out))?;
    npc_looks::emit(&root.join("../.."), std::path::Path::new(&out))?;
    println!("cargo:rerun-if-changed=build_support/spell_parameters.rs");
    spell_parameters::generate(root, std::path::Path::new(&out))?;
    std::fs::write(
        std::path::Path::new(&out).join("preference_bindings.rs"),
        bindings,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        std::path::Path::new(&out).join("play_features.rs"),
        generated,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        std::path::Path::new(&out).join("play_feature_tests.rs"),
        tests,
    )
    .map_err(|e| e.to_string())
}
