//! Replays of the refused Item uses that the W07, W19b, W19d and W19e client rows capture: the
//! inventory the server served is applied to the production panel and each returned feedback to the
//! production context menu state.
use super::*;
use crate::world_interaction::menu::State as ContextState;
use std::num::{NonZeroU32, NonZeroU64};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn text(hex: &str) -> TestResult<String> {
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|at| {
            let pair = hex.get(at..at + 2).ok_or("odd hex")?;
            Ok(u8::from_str_radix(pair, 16)?)
        })
        .collect::<TestResult<Vec<u8>>>()?;
    Ok(String::from_utf8(bytes)?)
}

fn replay(capture: &str) -> TestResult {
    let mut inventory = CharacterInventory::default();
    let mut presses = Vec::new();
    for line in capture.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        match fields.as_slice() {
            ["item", handle, appearance, definition, count, sub_type] => {
                inventory.entries.push(ItemEntry {
                    handle: handle.parse::<NonZeroU64>()?,
                    appearance_id: appearance.parse()?,
                    item_definition_ref: definition.parse::<NonZeroU32>()?,
                    count: count.parse::<NonZeroU32>()?,
                    sub_type: sub_type.parse()?,
                });
            }
            ["press", definition, feedback, shown] => {
                presses.push((
                    definition.parse::<NonZeroU32>()?,
                    text(feedback)?,
                    text(shown)?,
                ));
            }
            _ => return Err(format!("capture line: {line}").into()),
        }
    }
    assert!(!presses.is_empty(), "the capture holds no press");
    let mut panel = InventoryPanel::default();
    panel.apply(Some(inventory));
    for (definition, feedback, shown) in presses {
        assert!(
            panel
                .rows()
                .iter()
                .all(|item| item.item_definition_ref != definition),
            "a refused use of a held item is not this probe"
        );
        assert!(
            ["Use refused", "Use: refused", "Use: nothing to use here"]
                .contains(&feedback.as_str()),
            "{feedback}"
        );
        assert_eq!(panel.text(), shown);
        let mut context = ContextState::default();
        let now = std::time::Instant::now();
        context.set_feedback(feedback.clone(), now);
        assert_eq!(context.feedback(now), Some(feedback));
    }
    Ok(())
}

fn run(name: &str, definition: u32) -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join(name),
        )?),
        None => {
            // "Use: nothing to use here" and "Backpack empty".
            let feedback = "5573653a206e6f7468696e6720746f207573652068657265";
            let shown = "4261636b7061636b20656d707479";
            replay(&format!("press {definition} {feedback} {shown}\n"))
        }
    }
}

#[test]
fn e2e_w07_missing_soul_items_replay() -> TestResult {
    run("w07-exchanges.txt", 49163)
}

#[test]
fn e2e_w19b_missing_seeds_replay() -> TestResult {
    run("w19b-exchanges.txt", 13844)
}

#[test]
fn e2e_w19d_missing_outfit_items_replay() -> TestResult {
    run("w19d-exchanges.txt", 6579)
}

#[test]
fn e2e_w19e_missing_lottery_items_replay() -> TestResult {
    run("w19e-exchanges.txt", 5957)
}
