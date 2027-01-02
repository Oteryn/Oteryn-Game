//! The town of every shipped house. The list a house spell opens names its house only, and the
//! server answers for a house together with its town.
use std::{collections::BTreeMap, fs, path::Path};

pub(crate) fn generate(root: &Path, out: &Path) -> Result<(), String> {
    let folder = root.join("../../content/houses");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut towns = BTreeMap::new();
    for file in fs::read_dir(&folder).map_err(|e| e.to_string())? {
        let path = file.map_err(|e| e.to_string())?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        if !name.is_some_and(|name| name.starts_with("houses-") && name.ends_with(".json")) {
            continue;
        }
        let text = fs::read(&path).map_err(|e| e.to_string())?;
        let shard: serde_json::Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
        for house in shard["houses"].as_array().ok_or("missing houses")? {
            let key = |part: &str| house[part]["key"].as_str().map(str::to_owned);
            towns.insert(
                key("identity").ok_or("missing house key")?,
                key("town").ok_or("missing town of a house")?,
            );
        }
    }
    let towns: Vec<_> = towns.into_iter().collect();
    fs::write(out.join("house_towns.rs"), format!("&{towns:?}")).map_err(|e| e.to_string())
}
