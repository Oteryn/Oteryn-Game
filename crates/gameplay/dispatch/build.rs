// This crate uses only the shared per-entry generator.
#[allow(dead_code)]
#[path = "../quests/build_authored_bindings.rs"]
mod build_authored_bindings;

mod build_mechanics;
#[path = "../../../apps/game-server/build_mounts.rs"]
mod build_mounts;
mod build_pg_shards;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    build_authored_bindings::generate_r4_entries(&root, &out, &["npc-offers"])?;
    build_mechanics::generate(&root, &out)?;
    generate_monster_reflection(&root, &out)?;
    build_mounts::mount_directory(
        "src/gameplay_transport/connection/routing",
        "mechanic_routing_modules.rs",
        "",
    )?;
    // The shared mount helper emits private test modules; routing bodies are visible to
    // the sibling serve phases, retaining their previous pub(super) module visibility.
    let routing = out.join("mechanic_routing_modules.rs");
    let mounts = std::fs::read_to_string(&routing)?.replace("\nmod ", "\npub(super) mod ");
    std::fs::write(routing, mounts)?;
    // A new mechanic drops its PostgreSQL test file into this directory instead of appending a
    // `#[path] mod` line to `monk_save_postgres_tests.rs`, which every mechanic also edits.
    build_mounts::mount_directory(
        "src/gameplay_transport/postgres_tests/support",
        "postgres_test_support_mounts.rs",
        "",
    )?;
    build_mounts::mount_directory(
        "src/gameplay_transport/postgres_tests",
        "postgres_tests_mounts.rs",
        "",
    )?;
    build_pg_shards::configure(&root, &out)?;

    const ARCHIVE_ENV: &str = "OTERYN_DISPATCH_TEST_ARCHIVE";
    build_mechanics::emit_cargo_directive("rerun-if-env-changed", ARCHIVE_ENV);
    build_mechanics::emit_cargo_directive(
        "rustc-check-cfg",
        "cfg(oteryn_dispatch_test_archive, values(\"common\", \"dedicated\"))",
    );
    match std::env::var(ARCHIVE_ENV) {
        Err(std::env::VarError::NotPresent) => {}
        value => match value?.as_str() {
            mode @ ("common" | "dedicated") => build_mechanics::emit_cargo_directive(
                "rustc-cfg",
                format_args!("oteryn_dispatch_test_archive=\"{mode}\""),
            ),
            mode => {
                return Err(format!("{ARCHIVE_ENV}={mode:?} must be common or dedicated").into());
            }
        },
    }
    Ok(())
}

fn generate_monster_reflection(
    root: &std::path::Path,
    out: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::Value;
    use std::fmt::Write as _;

    let repo = root.join("../../..");
    let read = |path: &str| -> Result<Value, Box<dyn std::error::Error>> {
        let path = repo.join(path);
        build_mechanics::emit_cargo_directive("rerun-if-changed", path.display());
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    };

    let manifest = read("content/spells.manifest.json")?;
    let profiles_path = manifest["creature_profiles"]["path"]
        .as_str()
        .ok_or("missing qualified creature profiles path")?;
    let profiles = read(&format!("content/{profiles_path}"))?;
    let mut lookup = String::from("match (definition, element) {\n");
    for record in profiles["records"]
        .as_array()
        .ok_or("missing creature profiles")?
    {
        let profile = &record["profile"];
        let creature = profile["target"]["key"]
            .as_str()
            .ok_or("missing creature key")?;
        if let Some(rules) = profile["data"]["profile"]["details"]["damage_reflection"].as_array() {
            for rule in rules {
                let element = rule["damage_type"]
                    .as_str()
                    .ok_or("missing reflection element")?;
                let kind = match element {
                    "physical" => "Physical",
                    "fire" => "Fire",
                    "earth" => "Earth",
                    "energy" => "Energy",
                    "ice" => "Ice",
                    "holy" => "Holy",
                    "death" => "Death",
                    "life_drain" => "LifeDrain",
                    "mana_drain" => "ManaDrain",
                    "drowning" => "Drowning",
                    _ => {
                        return Err(
                            format!("unknown reflection element {element} for {creature}").into(),
                        );
                    }
                };
                let ratio = &rule["percent"];
                let percent = ratio["numerator"]
                    .as_u64()
                    .ok_or("invalid reflection percent")?;
                if ratio["denominator"].as_u64() != Some(1) {
                    return Err(format!("non-integral reflection percent for {creature}").into());
                }
                let percent = u32::try_from(percent)?;
                writeln!(
                    lookup,
                    "    (b{creature:?}, PlayerHitKind::{kind}) => {percent},"
                )?;
            }
        }
    }
    lookup.push_str("    _ => 0,\n}\n");
    std::fs::write(out.join("monster_reflection_lookup.rs"), lookup)?;
    Ok(())
}
