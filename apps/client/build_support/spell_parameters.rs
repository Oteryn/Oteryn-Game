//! Compile shortcut metadata from shipped spells for captioning and targeting.
use std::{collections::BTreeSet, fs, path::Path};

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
