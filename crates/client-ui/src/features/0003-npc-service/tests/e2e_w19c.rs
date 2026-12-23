//! Replays the Stan purchase, refusal, use and decay the W19c client row captures through the
//! dialogue and inventory panels.
use super::*;
use crate::inventory::InventoryPanel;
use oteryn_client_runtime::inventory::{CharacterInventory, ItemEntry};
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

/// The panel side of one captured talk: the request, the server's `Ok` and its conversation delta.
fn talk(panel: &mut DialoguePanel, fields: &[&str]) -> TestResult {
    let [text, disposition, conversation, shown] = fields else {
        return Err(format!("talk line: {fields:?}").into());
    };
    assert_eq!(*disposition, "Ok");
    let npc = EntityRef {
        identity: [1; 16],
        generation: 1,
    };
    let text = utf8(text)?;
    request(panel, npc, &text).ok_or("panel built no command")?;
    panel.result(NpcIntentDisposition::Ok);
    if *conversation != "-" {
        let decoded = npc_service::decode_npc_conversation(&unhex(conversation)?)
            .map_err(|error| format!("conversation: {error:?}"))?;
        panel.apply(decoded);
    }
    assert_eq!(panel_text(panel), utf8(shown)?, "{text}");
    Ok(())
}

fn disposition(name: &str) -> TestResult<NpcIntentDisposition> {
    use NpcIntentDisposition as D;
    [
        D::Ok,
        D::NotInRange,
        D::NoConversation,
        D::RateLimited,
        D::Stale,
        D::Rejected,
        D::InsufficientFunds,
        D::InsufficientCapacity,
    ]
    .into_iter()
    .find(|value| format!("{value:?}") == name)
    .ok_or_else(|| format!("disposition {name}").into())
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
    let mut panel = DialoguePanel {
        selected: true,
        ..Default::default()
    };
    let mut bag = InventoryPanel::default();
    let mut refusals = 0;
    let mut lines = 0;
    for line in capture.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        match fields.as_slice() {
            ["talk", rest @ ..] => talk(&mut panel, rest)?,
            ["inv", rows, shown] => {
                bag.apply(Some(inventory(rows)?));
                assert_eq!(bag.text(), utf8(shown)?);
            }
            ["buy", name, feedback] => {
                let value = disposition(name)?;
                assert_eq!(intent_feedback(value), utf8(feedback)?);
                refusals += usize::from(value != NpcIntentDisposition::Ok);
            }
            ["use", feedback] => assert_eq!(utf8(feedback)?, "Use: completed"),
            _ => return Err(format!("capture line: {line}").into()),
        }
        lines += 1;
    }
    assert!(lines > 0, "the capture is empty");
    assert!(refusals > 0, "the capture holds no refusal");
    Ok(())
}

/// A conversation delta built with the production encoder.
fn talk_line(text: &str, reply: &str) -> TestResult<String> {
    let payload = npc_service::encode_npc_conversation(&npc_service::NpcConversation {
        open: None,
        lines: vec![reply.to_owned()],
    })
    .map_err(|error| format!("encode: {error:?}"))?;
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    Ok(format!(
        "talk {} Ok {} {}\n",
        hex(text.as_bytes()),
        hex(&payload),
        hex(reply.as_bytes())
    ))
}

fn fixture() -> TestResult<String> {
    Ok(format!(
        "{}buy Stale 546865204e504320696e746572616374696f6e206368616e6765642e2054727920616761696e\ninv - 4261636b7061636b20656d707479\nuse 5573653a20636f6d706c65746564\n",
        talk_line("hi", "Hello there.")?
    ))
}

#[test]
fn e2e_w19c_replays_the_npc_exchanges() -> TestResult {
    match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(directory) => replay(&std::fs::read_to_string(
            std::path::Path::new(&directory).join("w19c-exchanges.txt"),
        )?),
        None => replay(&fixture()?),
    }
}
