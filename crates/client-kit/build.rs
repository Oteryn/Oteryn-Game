//! Generates the sidebar geometry and the prey species of the window code.
#[path = "../../apps/client/build_support/otui.rs"]
mod otui;

#[path = "../../apps/client/build_support/prey_catalogue.rs"]
mod prey_catalogue;

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../apps/client/build_support/otui_tree.rs");
    println!("cargo:rustc-check-cfg=cfg(bevy_shell)");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" && std::env::var_os("CARGO_FEATURE_BEVY_SHELL").is_none() {
        return Ok(());
    }
    // The appearance preview of client-play, which the kit compiles, asks for the window host.
    println!("cargo:rustc-cfg=bevy_shell");
    otui::emit()?;
    let manifest = std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?;
    let out = std::env::var("OUT_DIR").map_err(|e| e.to_string())?;
    prey_catalogue::emit(
        &std::path::Path::new(&manifest).join("../.."),
        std::path::Path::new(&out),
    )
}
