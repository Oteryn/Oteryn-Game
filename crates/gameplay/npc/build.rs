// This crate uses only the shared per-entry generator.
#[allow(dead_code)]
#[path = "../quests/build_authored_bindings.rs"]
mod build_authored_bindings;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    build_authored_bindings::generate_r4_entries(
        &root,
        &out,
        &[
            "npc-callbacks",
            "../dialogues/quests",
            "../npcs/talk",
            "../npcs/voice-lines",
        ],
    )
}
