//! Replays live Rashid publications through the shipped play mailbox and shop panel.
use crate::play::play_channel;
use oteryn_session::{AppliedDelta, SessionEvent, npc_service};
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn captured<T>(
    root: &Path,
    name: &str,
    decode: impl FnOnce(&[u8]) -> TestResult<T>,
) -> TestResult<AppliedDelta<T>> {
    let (result, server_sequence, base_revision, new_revision) =
        serde_json::from_slice::<(u64, u64, u64, u64)>(&std::fs::read(
            root.join(format!("{name}.json")),
        )?)?;
    assert!(result > 0 && server_sequence > result);
    assert_eq!(base_revision.checked_add(1), Some(new_revision));
    Ok(AppliedDelta {
        server_sequence,
        base_revision,
        new_revision,
        value: decode(&std::fs::read(root.join(name))?)?,
    })
}

#[test]
fn w05c_rashid_payloads_replay_into_service_panel() -> TestResult {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let root = Path::new(&root).join("w05c");
    let root = root.as_path();
    let details: bool = std::fs::read_to_string(root.join("w05c-expected.txt"))?
        .trim()
        .strip_prefix("trade_details=")
        .ok_or("capture has no trade capability")?
        .parse()?;
    let conversation = captured(root, "w05c-conversation.bin", |payload| {
        npc_service::decode_npc_conversation(payload).map_err(|e| format!("{e:?}").into())
    })?;
    let window = captured(root, "w05c-window.bin", |payload| {
        npc_service::decode_npc_trade_window_for(payload, details)
            .map_err(|e| format!("{e:?}").into())
    })?;
    let (actor, revision) = window.value.open.ok_or("captured window is closed")?;
    assert!(revision > 0 && !window.value.offers.is_empty());
    assert!(!conversation.value.lines.is_empty());
    assert_eq!(conversation.value.open.map(|open| open.0), Some(actor));
    assert!(window.server_sequence > conversation.server_sequence);

    let (link, _commands, outbox) = play_channel();
    link.use_shared_frontend();
    {
        let mut mailbox = crate::play::mailbox::lock(&outbox.0);
        mailbox.npc_shop.selected = true;
        mailbox.npc_shop.live.selected = true;
    }
    outbox.push(vec![SessionEvent::NpcConversation(conversation)]);
    assert_eq!(link.npc_shop_panel().live.conversation, Some(actor));

    let expected = window.value.clone();
    outbox.push(vec![SessionEvent::NpcTradeWindow(window)]);
    let panel = link.npc_shop_panel();
    assert!(panel.open);
    assert_eq!(panel.live.window, expected);
    let quotes = panel.live.quotes();
    assert_eq!(quotes.len(), expected.offers.len());
    for (index, (quote, offer)) in quotes.iter().zip(expected.offers.iter()).enumerate() {
        assert_eq!(
            (
                quote.npc,
                quote.revision,
                quote.offer_index,
                quote.item,
                quote.side,
                quote.count,
                quote.price
            ),
            (
                actor,
                revision,
                index,
                offer.item_definition_ref,
                offer.side,
                offer.count,
                offer.unit_price
            )
        );
    }
    Ok(())
}
