use oteryn_client_runtime::{
    CommandStatus, coin_transfer as wire, raw_feature::GatedCommandResult,
};
use oteryn_client_ui::store::{StorePanel, gift_control, gift_result, panel_text};

const OPERATION: [u8; 16] = [
    0x01, 0x9a, 0x65, 0xf0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3,
];
const REVIEW: &[u8] = b"\x0a\x8d\x01{\"result\":\"ok\",\"quote\":\"019a65f0-0000-7000-8000-000000000001\",\"recipient\":\"Alice\",\"amount\":\"25\",\"transferable\":\"100\",\"non_transferable\":\"50\"}";
const PENDING: &[u8] = b"\x0a\x60{\"result\":\"ok\",\"operation\":\"019a65f0-0000-7000-8000-000000000003\",\"pending\":true,\"receipt\":null}";
const SETTLED: &[u8] = b"\x0a\xc0\x02{\"result\":\"ok\",\"operation\":\"019a65f0-0000-7000-8000-000000000003\",\"pending\":false,\"receipt\":{\"result\":\"ok\",\"receipt\":{\"operation_id\":\"019a65f0-0000-7000-8000-000000000003\",\"kind\":\"transfer\",\"amount\":\"25\",\"transferable_after\":\"75\",\"non_transferable_after\":\"50\",\"reserved_after\":\"0\",\"occurred_at\":\"2026-11-09T00:00:00Z\"}}}";

fn apply_reply(
    panel: &mut StorePanel,
    request: wire::Request,
    command_id: u64,
    status: CommandStatus,
    response: &[u8],
) {
    panel.gift.pending = Some(request);
    gift_result(
        panel,
        &GatedCommandResult {
            command_id,
            status,
            server_sequence: command_id,
            payload: response.to_vec(),
        },
    );
    panel.gift.pending = None;
}

#[test]
fn pending_gift_poll_and_replay_show_one_receipt_with_the_settled_balance()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = StorePanel {
        selected: true,
        ..StorePanel::default()
    };
    let fields = ["Alice".into(), "25".into()];
    let (review, _) = gift_control(&mut panel, 0, fields.clone(), [0; 16]).ok_or("review")?;
    apply_reply(&mut panel, review, 1, CommandStatus::Accepted, REVIEW);
    assert!(panel_text(&panel).contains("Balance: 150."));

    let (confirm, _) = gift_control(&mut panel, 1, fields.clone(), OPERATION).ok_or("confirm")?;
    panel.gift.confirmed = Some(confirm.clone());
    apply_reply(
        &mut panel,
        confirm.clone(),
        2,
        CommandStatus::Accepted,
        PENDING,
    );
    assert_eq!(panel.gift.confirmed, Some(confirm));
    assert_eq!(panel.gift.last_operation, None);
    assert!(panel.gift.receipt.is_empty());
    assert!(panel_text(&panel).contains("is pending."));

    let (lookup, command) = gift_control(&mut panel, 4, fields.clone(), [0; 16]).ok_or("lookup")?;
    assert_eq!(lookup.action, 3);
    assert_eq!(lookup.operation, OPERATION);
    assert_eq!(
        wire::decode(&command.payload).map_err(|err| format!("{err:?}"))?,
        lookup
    );
    apply_reply(
        &mut panel,
        lookup.clone(),
        3,
        CommandStatus::Accepted,
        SETTLED,
    );
    assert_eq!(panel.gift.last_operation, Some(OPERATION));
    assert_eq!(panel.gift.confirmed, None);
    assert_eq!(panel.gift.quote, None);
    assert!(gift_control(&mut panel, 3, fields, [0; 16]).is_none());

    let visible = panel_text(&panel);
    assert_eq!(visible.matches("Gift receipt:").count(), 1);
    assert!(visible.contains("Amount: 25\r\nBalance after: 125"));
    apply_reply(
        &mut panel,
        lookup,
        3,
        CommandStatus::DuplicateReplay,
        SETTLED,
    );
    assert_eq!(panel_text(&panel), visible);
    Ok(())
}
