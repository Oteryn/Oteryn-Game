//! Replays live Rashid publications through the shipped play mailbox and shop panel.
use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel};
use oteryn_session::{AppliedDelta, SessionEvent, npc_service};
use oteryn_session::{LogoutResult, SessionError, StepDirection, StepOutcome};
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

// Only the live capability selections are needed to initialize the panel.
struct CapturedSelection(Vec<u32>);

impl Stepper for CapturedSelection {
    fn npc_shop_selected(&self) -> bool {
        self.feature_selected(oteryn_session::npc_shop::CAPABILITY_NPC_SHOP_V1)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        self.0.contains(&capability)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        unreachable!("publications are pushed through the mailbox")
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        unreachable!("NPC panel replay issues no movement")
    }

    async fn serve(&mut self, _: std::time::Duration) -> Result<(), SessionError> {
        unreachable!("NPC panel replay has no network session")
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        unreachable!("NPC panel replay issues no combat")
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        unreachable!("NPC panel replay has no network session")
    }
}

#[test]
fn w05c_rashid_payloads_replay_into_service_panel() -> TestResult {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("W05c replay requires E2E_ALL_CAPTURE_DIR with fresh live captures")?;
    let root = Path::new(&root).join("w05c");
    let root = root.as_path();
    let selection = CapturedSelection(serde_json::from_slice(&std::fs::read(
        root.join("w05c-capabilities.json"),
    )?)?);
    let details = selection
        .feature_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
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
    outbox.npc_shop_initialize(&selection);
    outbox.dialogue_initialize(&selection);
    let initialized = link.npc_shop_panel();
    assert!(initialized.selected, "NPC Shop V1 was not initialized");
    assert!(
        initialized.live.selected,
        "NPC Service V1 was not initialized"
    );
    let greeting = conversation.value.lines.clone();
    outbox.push(vec![SessionEvent::NpcConversation(conversation)]);
    assert!(link.npc_dialogue_is_visible(), "Rashid's dialogue is hidden");
    let dialogue = link.npc_dialogue_panel();
    assert_eq!(dialogue.target, Some(actor));
    assert_eq!(dialogue.lines, greeting);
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
