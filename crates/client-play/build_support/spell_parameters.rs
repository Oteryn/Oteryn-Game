//! Compile shortcut metadata from shipped spells for captioning and targeting.
use std::{collections::BTreeSet, fs, path::Path};

/// The items the character drinks, by their Tibia number.
fn potions(content: &Path) -> Result<BTreeSet<u32>, String> {
    let read = |path: &Path| -> Result<serde_json::Value, String> {
        println!("cargo:rerun-if-changed={}", path.display());
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())
    };
    let number = |key: &str| key.strip_prefix("oteryn:item.tibia.i")?.parse::<u32>().ok();
    let with_effect = read(&content.join("condition-potions.json"))?;
    let mut found: BTreeSet<u32> = with_effect["potions"]
        .as_object()
        .ok_or("missing condition potions")?
        .keys()
        .filter_map(|key| number(key))
        .collect();
    for file in fs::read_dir(content.join("definitions")).map_err(|e| e.to_string())? {
        let path = file.map_err(|e| e.to_string())?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        if !name.is_some_and(|name| name.starts_with("items-") && name.ends_with(".json")) {
            continue;
        }
        let definitions = read(&path)?;
        let records = definitions["records"].as_array().into_iter().flatten();
        found.extend(records.filter_map(|record| {
            let item = &record["definition"];
            let kind = &item["semantics"]["consumption"]["value"]["kind"];
            (kind == "POTION").then(|| number(item["identity"]["key"].as_str()?))?
        }));
    }
    Ok(found)
}

pub(crate) fn generate(root: &Path, out: &Path) -> Result<(), String> {
    let path = root.join("../../content/abilities/definitions/player-spells.json");
    println!("cargo:rerun-if-changed={}", path.display());
    let catalog: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let mut words = BTreeSet::new();
    let mut rune_items = BTreeSet::new();
    let mut target_or_direction = BTreeSet::new();
    for bundle in catalog["bundles"]
        .as_array()
        .ok_or("missing spell bundles")?
    {
        let spell = &bundle["bundle"]["spell"];
        if spell["carrier"] == "rune" {
            let key = spell["rune"]["item"]["key"]
                .as_str()
                .ok_or("missing rune item")?;
            let id = key
                .strip_prefix("candidate:item/")
                .or_else(|| key.strip_prefix("oteryn:item.tibia.i"))
                .ok_or("unknown rune item key")?
                .parse::<u32>()
                .map_err(|e| e.to_string())?;
            rune_items.insert(id);
        }
        if spell["carrier"] == "instant" {
            let targeting = &spell["targeting"];
            let words_lower = || {
                spell["words"]
                    .as_str()
                    .ok_or("missing incantation")
                    .map(str::to_ascii_lowercase)
            };
            if targeting["parameter"]
                .as_str()
                .ok_or("missing spell parameter kind")?
                != "none"
            {
                words.insert(words_lower()?);
            }
            if targeting["target_or_direction"].as_bool() == Some(true) {
                target_or_direction.insert(words_lower()?);
            }
        }
    }
    let potion_items: Vec<_> = potions(&root.join("../../content/items"))?
        .into_iter()
        .collect();
    fs::write(out.join("potion_items.rs"), format!("&{potion_items:?}"))
        .map_err(|e| e.to_string())?;
    let rune_items: Vec<_> = rune_items.into_iter().collect();
    fs::write(out.join("rune_items.rs"), format!("&{rune_items:?}")).map_err(|e| e.to_string())?;
    let target_or_direction: Vec<_> = target_or_direction.into_iter().collect();
    fs::write(
        out.join("spell_target_or_direction.rs"),
        format!("&{target_or_direction:?}"),
    )
    .map_err(|e| e.to_string())?;
    let words: Vec<_> = words.into_iter().collect();
    fs::write(out.join("spell_parameters.rs"), format!("&{words:?}")).map_err(|e| e.to_string())
}
