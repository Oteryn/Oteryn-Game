use super::{icon_cells, spoken_icon_cell};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fmt::Write};

#[test]
fn spell_icon_coverage_matches_shipped_catalogue() -> Result<(), Box<dyn std::error::Error>> {
    let catalogue: Value = serde_json::from_str(include_str!(
        "../../../../content/abilities/definitions/player-spells.json"
    ))?;
    let sheet = include_bytes!(
        "../../../../apps/client/installer/ui-assets/images/game/spells/spell-icons-32x32.png"
    );
    let mut digest = String::new();
    for byte in Sha256::digest(sheet) {
        write!(&mut digest, "{byte:02x}")?;
    }
    assert_eq!(digest, icon_cells::SHEET_SHA256);
    let width = u32::from_be_bytes(sheet[16..20].try_into()?);
    let height = u32::from_be_bytes(sheet[20..24].try_into()?);
    assert_eq!(height, 32);
    assert_eq!(width % 32, 0);

    let mut unmapped: BTreeSet<_> = icon_cells::UNMAPPED.iter().copied().collect();
    assert_eq!(unmapped.len(), icon_cells::UNMAPPED.len());
    for bundle in catalogue["bundles"].as_array().ok_or("spell bundles")? {
        let spell = &bundle["bundle"]["spell"];
        let key = spell["identity"]["key"].as_str().ok_or("spell key")?;
        let carrier = spell["carrier"].as_str().ok_or("spell carrier")?;
        let cell = match carrier {
            "instant" => spoken_icon_cell(
                spell["name"].as_str().ok_or("spell name")?,
                spell["words"].as_str().ok_or("spell words")?,
            ),
            "rune" => {
                let item = spell["rune"]["item"]["key"].as_str().ok_or("rune item")?;
                let item = item
                    .strip_prefix("candidate:item/")
                    .or_else(|| item.strip_prefix("oteryn:item.tibia.i"))
                    .ok_or("item key prefix")?;
                icon_cells::rune_cell(item.parse()?)
            }
            _ => return Err(format!("unexpected catalogue carrier {carrier}").into()),
        };
        let explicitly_unmapped = unmapped.remove(&(key, carrier));
        match cell {
            Some(cell) => {
                assert!(!explicitly_unmapped, "{key} is listed twice");
                assert!(u32::from(cell) < width / 32, "{key} cell {cell}");
            }
            None => assert!(explicitly_unmapped, "missing icon disposition for {key}"),
        }
    }
    assert!(unmapped.is_empty(), "stale unmapped entries: {unmapped:?}");
    Ok(())
}
