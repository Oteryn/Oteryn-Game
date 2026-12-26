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
        &["native-reward-placement-aliases"],
    )?;
    // Shared promotion adapters need this harness's private artifact types in their tests.
    emit_cargo_directive("rustc-check-cfg", "cfg(oteryn_gameplay_content_unit_tests)");
    emit_cargo_directive("rustc-cfg", "oteryn_gameplay_content_unit_tests");
    let quests = Path::new("../../../content/quests");
    emit_cargo_directive("rerun-if-changed", quests.display());
    emit_cargo_directive("rerun-if-changed", "build.rs");
    let mut keys = BTreeSet::new();
    collect_quest_items(quests, &mut keys)?;
    let destination = Path::new(&std::env::var("OUT_DIR")?).join("quest-loot-items.txt");
    std::fs::write(destination, keys.into_iter().collect::<Vec<_>>().join("\n"))?;
    embed_trade_shards()?;
    compile_constants(&out)?;
    Ok(())
}

use std::collections::BTreeSet;
use std::path::Path;

fn emit_cargo_directive(key: &str, value: impl std::fmt::Display) {
    println!("cargo::{key}={value}");
}

fn collect_item_keys(value: &serde_json::Value, keys: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(key) if key.starts_with("oteryn:item.") => {
            keys.insert(key.clone());
        }
        serde_json::Value::Array(values) => {
            for value in values {
                collect_item_keys(value, keys);
            }
        }
        serde_json::Value::Object(values) => {
            for (key, value) in values {
                if key.starts_with("oteryn:item.") {
                    keys.insert(key.clone());
                }
                collect_item_keys(value, keys);
            }
        }
        _ => {}
    }
}

fn collect_quest_items(
    path: &Path,
    keys: &mut BTreeSet<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_quest_items(&path, keys)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let value = serde_json::from_reader(std::fs::File::open(&path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            collect_item_keys(&value, keys);
        }
    }
    Ok(())
}

fn embed_trade_shards() -> Result<(), Box<dyn std::error::Error>> {
    const TRADE_DIRECTORY: &str = "content/services/trade/";
    let repo = Path::new("../../..");
    let index_path = repo.join(TRADE_DIRECTORY).join("index.json");
    emit_cargo_directive("rerun-if-changed", index_path.display());
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(index_path)?)?;
    if index["schema"] != "OTERYN_FAMILY_INDEX/v1" || index["family"] != "Service.Trade" {
        return Err("invalid trade family index".into());
    }
    let shards = index["shards"].as_array().ok_or("trade index shards")?;
    if shards.is_empty() {
        return Err("trade family index has no shards".into());
    }
    let mut documents = Vec::with_capacity(shards.len());
    let mut names = BTreeSet::new();
    for shard in shards {
        let relative_path = shard.as_str().ok_or("trade index shard path")?;
        let range = relative_path
            .strip_prefix(TRADE_DIRECTORY)
            .and_then(|name| name.strip_prefix("trade-"))
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|range| range.split_once('-'));
        if !range.is_some_and(|(start, end)| {
            [start, end]
                .into_iter()
                .all(|bound| bound.len() == 5 && bound.bytes().all(|byte| byte.is_ascii_digit()))
        }) || !names.insert(relative_path)
        {
            return Err(format!("invalid or duplicate trade shard path: {relative_path}").into());
        }
        let path = repo.join(relative_path);
        emit_cargo_directive("rerun-if-changed", path.display());
        let document = std::fs::read_to_string(path)?;
        if document.contains('\0') {
            return Err(format!("unexpected NUL in trade shard: {relative_path}").into());
        }
        documents.push(document);
    }
    let output = Path::new(&std::env::var("OUT_DIR")?).join("trade-shards.txt");
    std::fs::write(output, documents.join("\0"))?;
    Ok(())
}

// NPC key, destination, position and fare; `newhaven_travel` names the same type.
type Departure<'a> = (&'a str, &'a str, (i32, i32, i16), u32);

// Public constants and const functions must remain usable in downstream const
// contexts. Only Rust-declared names and types reach the generated source.
// Debug on the primitive tuples below quotes and escapes borrowed strings.
fn compile_constants(out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    macro_rules! constants {
        ($path:literal, $file:literal, $($name:ident: $ty:ty,)+) => {{
            let path = Path::new("../../../content").join($path);
            emit_cargo_directive("rerun-if-changed", path.display());
            let mut fields: serde_json::Map<String, serde_json::Value> =
                serde_json::from_slice(&std::fs::read(&path)?)?;
            let mut code = String::new();
            $(
                let key = stringify!($name).to_ascii_lowercase();
                let raw = fields.remove(&key).ok_or_else(||format!("{} missing {key}", $path))?.to_string();
                let value: $ty = serde_json::from_str(&raw)?;
                code.push_str(&format!("pub const {}: {} = {value:?};\n", stringify!($name), stringify!($ty)));
            )+
            if !fields.is_empty() {
                return Err(format!("{} has unknown fields", $path).into());
            }
            std::fs::write(out.join($file), code)?;
        }};
    }
    constants!("npcs/newhaven-routes.json", "newhaven_routes.rs",
        DEPARTURES: [Departure<'_>; 2],
    );
    constants!("npcs/weekday-destinations.json", "weekday_destinations.rs",
        RASHID: [(&str, u16, u16, i8); 7],
        RASHID_KEY: &str,
    );
    constants!("encounters/soulpit/layout.json", "soulpit_layout.rs",
        SOULPIT_BOUNDS: [i32; 6],
        STAGING: [i32; 2],
        ENTRY: [i32; 2],
        EXIT: [i32; 2],
        BOSS: [i32; 2],
    );
    constants!("encounters/bosses/library.json", "library_bosses.rs",
        BRAINSTEALER: &str,
        GHULOSH: &str,
        GHULOSH_TEMPLATE: &str,
        DEATHGAZE: &str,
        DEATH_BEAM: &str,
        BONE_JAW: &str,
        BOOK: &str,
        CONCENTRATED_DEATH: &str,
        DEATH_CALLBACK: &str,
        BOOK_POSITION: [i32; 3],
        BRAIN_PARASITE: &str,
        BRAIN_PARASITE_LIMIT: u32,
        BONE_JAW_POSITION: [i32; 3],
        GHULOSH_POSITION: [i32; 3],
    );
    constants!("encounters/bosses/herald.json", "herald_layout.rs",
        INTERVAL_US: u64,
        DELAY_US: u64,
        EFFECT: u16,
        ITEM: &str,
        UNSTEPPED: u16,
        STEPPED: u16,
        HERALD_CREATURE: &str,
        HERALD_PORTAL: u16,
        PLATES: [(u16, u16); 3],
        FIRE_ITEMS: [&str; 3],
        FIELD_X: [i32; 2],
        FIELD_Y: [i32; 2],
        FLOOR: i32,
        SOURCE_EXIT: [i32; 3],
        FORCED_ENTRY: [i32; 3],
    );
    constants!("encounters/bosses/mimar.json", "mimar.rs",
        BOSS: &str,
        FIGHT_LIMIT_MS: u64,
        CRYSTAL: &str,
        CHARGE_PER_CRYSTAL: u8,
        FULL_CHARGE: u8,
        VULNERABILITY_MS: u64,
        CANNONS: [(i32, &str); 2],
        CANNON_Y: i32,
        FLOOR: i16,
        SOUL: &str,
        MAX_SOULS: u8,
        ATTACK_PER_SOUL: u16,
    );
    constants!("encounters/bosses/arbaziloth.json", "arbaziloth.rs",
        THRESHOLDS: [i64; 4],
        FIRE_DELAY_MS: u64,
        LEAVE_DELAY_MS: u64,
        BOSS: &str,
        FORGEMASTER: &str,
        ENRAGED: &str,
        ROD_MIN: u8,
    );
    constants!("encounters/bosses/thalassara-fanatic.json", "thalassara_fanatic.rs",
        ELITE_FANATIC: &str,
        PETRIFIED_FANATIC: &str,
        ELITE_HEALTH: i64,
        STATUE_HEALTH: i64,
    );
    constants!("encounters/arenas/drome-roles.json", "drome_roles.rs",
        DOMESTIKION: (&str, u64, u32),
        HOODINION: (&str, u64, u32),
        MEARIDION: (&str, u64, u32),
        MURMILLION: (&str, u64, u32),
        SCISSORION: (&str, u64, u32),
        PARALYZE_MS: u32,
        PARALYZE_INTERVAL_US: u64,
        INVISIBLE_START_US: u64,
        INVISIBLE_MS: u32,
        INVISIBLE_INTERVAL_US: u64,
    );
    constants!("encounters/rotten-wave-centres.json", "rotten_centres.rs",
        ICHGAHAL: (i32, i32, i16),
        MURCION: (i32, i32, i16),
        VEMIATH: (i32, i32, i16),
        CHAGORZ: (i32, i32, i16),
        BAKRAGORE: (i32, i32, i16),
        RADIUS: u32,
        COMPACT_CREATURES: [&str;2],
        COMPACT_OFFSET: i32,
        DEFAULT_OFFSET: i32,
    );
    constants!("encounters/endgame-policy.json", "endgame_policy.rs",
        MINIMUM_LEVEL: u32,
        RETRY_SECONDS: u32,
        FINAL_RETRY_SECONDS: u32,
        MINIMUM_PLAYERS: u32,
        TIME_LIMIT_SECONDS: u32,
        AFTER_KILL_SECONDS: u32,
        SLOTS: usize,
    );
    constants!("encounters/soul-war-realm.json", "realm.rs",
        GREED: &str,
        MALICE: &str,
        CRUELTY: &str,
        MEGALOMANIA_PURPLE: &str,
        MEGALOMANIA_GREEN: &str,
        MEGALOMANIA_BLUE: &str,
        HATRED: &str,
        BURNING: [&str; 4],
        BRACHIODEMON: &str,
        MANYFACES: &str,
        BONYSEADEVIL: &str,
        CLOAKOFTERROR: &str,
        BRANCHYCRAWLER: &str,
        DREADFULHARVESTER: &str,
        HOME: (i32, i32, i16),
        LESSER: &str,
        GROWTH_US: u64,
        SOUL_SPHERE_MAXIMUM_HEALTH: i64,
        SPHERE: &str,
        RAW_HEALTH: i64,
        FOURTH_TAINT: [&str; 14],
        MIRROR: &str,
        CAGE: &str,
        ASPECT_SPAWN: (i32, i32, i16),
        ASPECT: &str,
        MEGALOMANIA_ROOM: (i32, i32, i32, i32, i16),
        CAGE_REFLECTION: u32,
        MALICE_REFLECTION: u32,
        MALICE_ELEMENTS: [&str; 2],
    );
    constants!("encounters/soulpit/oppressor.json", "oppressor.rs",
        ROOT: [[u8; 15]; 15],
        FEAR: [[u8; 5]; 5],
        ROOTED_KEY: &str,
        FEARED_KEY: &str,
        POWERLESS_KEY: &str,
        INTENSE_HEX_KEY: &str,
        DURATION_MS: u32,
        HEX_PERCENT: u8,
    );
    constants!("encounters/bosses/primal.json", "primal.rs",
        PRIMAL_CREATURE: &str,
        PRIMAL_POD: &str,
        PRIMAL_CORPSE: &str,
        PRIMAL_LOOT: &str,
        FUNGUS_FLOOR: i16,
        FUNGUS_X: [i32; 2],
        FUNGUS_Y: [i32; 2],
        BOSS_KEY: &str,
        TEMPLATE_KEY: &str,
        MINIMUM_LEVEL: u32,
    );
    constants!("npcs/service-bindings.json", "service_bindings.rs",
        DAWNPORT_CHOICE_NPC: &str,
        BASE_VOCATIONS: [&str; 4],
        POSTMAN_TOUR_TRACK: &str,
        TARGUNA_CASH_FARE: u64,
        PHOENIX_PREPARATION: &str,
        PHOENIX_SERVICE: &str,
        PHOENIX_STORAGE: &str,
        NPC: &str,
        PROMOTION_SERVICE: &str,
        TRANSFER_SERVICE: &str,
        TRANSFER_ROUTE: &str,
        SUBSTRING_SERVICE: &str,
    );
    constants!("encounters/bosses/galthen-activity.json", "galthen_activity.rs",
        SAPLING: &str,
        INCANTATION: &str,
        SAPLING_HEALTH: i64,
        PRESSURE: i64,
        TURN_US: u64,
        AHAU: &str,
        MITMAH: &str,
        AHAU_EXIT: [i32; 3],
    );
    constants!("encounters/bosses/first-dragon-binding.json", "dragon_binding.rs",
        QUEST: &str,
        CREATURE: &str,
        STAGE: &str,
    );
    constants!("npcs/blessing-prices.json", "prices.rs",
        REGULAR: [(u64, u64, u64); 2],
        ENHANCED: [(u64, u64, u64); 2],
        TWIST: [(u64, u64, u64); 2],
        HENRICUS_MULTIPLIER: (u64, u64),
        PVP_PROTECTION: &str,
    );
    Ok(())
}
