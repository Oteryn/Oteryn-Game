//! Only ship public NPC presentation data. No dialogue, services or server rules.
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

pub fn emit(root: &Path, out: &Path) -> Result<(), String> {
    let dir = root.join("content/presentations/definitions");
    println!("cargo:rerun-if-changed=build_support/npc_looks.rs");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut looks = BTreeMap::new();
    for file in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = file.map_err(|e| e.to_string())?.path();
        if !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("presentations-") && n.ends_with(".json"))
        {
            continue;
        }
        let doc: Value = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        for entry in doc["records"]
            .as_array()
            .ok_or("missing presentation records")?
        {
            let def = &entry["definition"];
            if def["client_projection"] != "ClientSafe" {
                continue;
            }
            let Some(name) = def["identity"]["key"]
                .as_str()
                .and_then(|s| s.strip_prefix("oteryn:presentation.npc."))
            else {
                continue;
            };
            let profile = &entry["authoring"]["profile"];
            let Some(id) = profile["asset_binding"]
                .as_str()
                .and_then(|s| s.strip_prefix("canary.appearance:outfit/"))
                .and_then(|id| id.parse::<u32>().ok())
            else {
                continue;
            };
            let mut colours = [0u16; 4];
            for part in profile["palette_bindings"].as_array().into_iter().flatten() {
                if let Some(slot) = ["Head", "Body", "Legs", "Feet"]
                    .iter()
                    .position(|k| part["slot"].as_str() == Some(*k))
                    && let Some(colour) = part["asset_binding"]
                        .as_str()
                        .and_then(|s| s.strip_prefix("canary.appearance:palette/"))
                        .and_then(|s| s.parse::<u16>().ok())
                {
                    colours[slot] = colour;
                }
            }
            let mut addons = 0u8;
            for part in profile["attachment_bindings"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if part["slot"] == "Addon" {
                    addons |= match part["asset_binding"]
                        .as_str()
                        .and_then(|s| s.rsplit('/').next())
                    {
                        Some("addon-1") => 1,
                        Some("addon-2") => 2,
                        _ => 0,
                    };
                }
            }
            looks.insert(name.to_owned(), (id, colours, addons));
        }
    }
    let entries: Vec<_> = looks.into_iter().collect();
    fs::write(out.join("npc_looks.rs"), format!("&{entries:?}")).map_err(|e| e.to_string())
}
