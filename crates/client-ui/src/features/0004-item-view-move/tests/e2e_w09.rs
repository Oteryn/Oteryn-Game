//! Replays the Drome Cube refusal, use and reward of the W09 client row through the inventory
//! panel.
use super::*;
use std::num::{NonZeroU32, NonZeroU64};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn unhex(hex: &str) -> TestResult<Vec<u8>> {
    if hex == "-" {
        return Ok(Vec::new());
    }
    (0..hex.len())
        .step_by(2)
        .map(|at| {
            let pair = hex.get(at..at + 2).ok_or("odd hex")?;
            Ok(u8::from_str_radix(pair, 16)?)
        })
        .collect()
}

fn utf8(hex: &str) -> TestResult<String> {
    Ok(String::from_utf8(unhex(hex)?)?)
}

fn inventory(rows: &str) -> TestResult<CharacterInventory> {
    let mut inventory = CharacterInventory::default();
    for row in rows.split(';').filter(|row| !row.is_empty() && *row != "-") {
        let [handle, appearance, definition, count, sub_type] =
            row.split(':').collect::<Vec<_>>()[..]
        else {
            return Err(format!("inventory row: {row}").into());
        };
        inventory.entries.push(ItemEntry {
            handle: handle.parse::<NonZeroU64>()?,
            appearance_id: appearance.parse()?,
            item_definition_ref: definition.parse::<NonZeroU32>()?,
            count: count.parse::<NonZeroU32>()?,
            sub_type: sub_type.parse()?,
        });
    }
    Ok(inventory)
}

fn replay(capture: &str) -> TestResult {
    let mut panel = InventoryPanel::default();
    let mut uses = Vec::new();
    for line in capture.lines() {
        match line.split(' ').collect::<Vec<_>>()[..] {
            ["inv", rows, shown] => {
                panel.apply(Some(inventory(rows)?));
                assert_eq!(panel.text(), utf8(shown)?);
            }
            ["use", feedback] => uses.push(utf8(feedback)?),
            _ => return Err(format!("capture line: {line}").into()),
        }
    }
    assert_eq!(uses.len(), 2, "the refusal and the use");
    assert!(
        ["Use refused", "Use: refused", "Use: nothing to use here"].contains(&uses[0].as_str())
    );
    assert_eq!(uses[1], "Use: completed");
    Ok(())
}

fn fixture() -> String {
    "inv - 4261636b7061636b20656d707479\nuse 5573653a206e6f7468696e6720746f207573652068657265\nuse 5573653a20636f6d706c65746564\n".to_owned()
}

#[test]
fn e2e_w09_replays_the_client_row() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w09-exchanges.txt"),
        )?),
        None => replay(&fixture()),
    }
}
