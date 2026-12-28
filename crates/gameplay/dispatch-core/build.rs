// This crate uses only the shared Cargo directive helper.
#[allow(dead_code)]
#[path = "../dispatch/build_mechanics.rs"]
mod build_mechanics;
mod build_reflection;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    build_reflection::generate(&root, &out)
}
