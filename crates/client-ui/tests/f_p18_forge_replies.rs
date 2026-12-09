use oteryn_client_runtime::{
    cui3::item_forge::Operation,
    server_mechanic::{CommandStatus, ServerMechanicResponse},
};
use oteryn_client_ui::item_forge::{
    ItemForgePanel, apply_result, control_request, panel_text, reply::Reply,
};

const FUSION_SUCCESS: &str = r#"{"operation":"fusion","applied":true,"succeeded":true,"reason":null,"bonus":0,"result":{"first_item":2,"first_tier":1,"second_item":3,"second_tier":null,"dust":900,"dust_limit":1000,"gold_spent":25000,"cores_spent":0,"slivers_spent":0,"slivers_created":0,"cores_created":0}}"#;
const FUSION_FAILURE: &str = r#"{"operation":"fusion","applied":true,"succeeded":false,"reason":null,"bonus":8,"result":{"first_item":2,"first_tier":1,"second_item":3,"second_tier":1,"dust":800,"dust_limit":1000,"gold_spent":20000000,"cores_spent":1,"slivers_spent":0,"slivers_created":0,"cores_created":0}}"#;
const TRANSFER: &str = r#"{"operation":"transfer","applied":true,"succeeded":true,"reason":null,"bonus":0,"result":{"first_item":2,"first_tier":1,"second_item":3,"second_tier":null,"dust":700,"dust_limit":1000,"gold_spent":8000000,"cores_spent":1,"slivers_spent":0,"slivers_created":0,"cores_created":0}}"#;
const COOLDOWN: &str = r#"{"operation":"transfer","applied":false,"succeeded":false,"reason":"COOLDOWN","bonus":0,"result":null}"#;

#[test]
fn forge_receipts_render_paid_outcomes_and_history_and_release_controls() -> Result<(), &'static str>
{
    let mut panel = ItemForgePanel {
        selected: true,
        first_item: 2,
        second_item: 3,
        ..Default::default()
    };
    for (occurrence, operation, payload, outcome, dust, spent, tiers) in [
        (
            1,
            Operation::Fusion,
            FUSION_SUCCESS,
            "Fusion: succeeded; attempt applied",
            "900",
            "25000 gold, 0 cores",
            "1 / No remaining item",
        ),
        (
            2,
            Operation::Fusion,
            FUSION_FAILURE,
            "Fusion: failed; attempt applied",
            "800",
            "20000000 gold, 1 cores",
            "1 / 1",
        ),
        (
            3,
            Operation::Transfer,
            TRANSFER,
            "Tier transfer: succeeded; attempt applied",
            "700",
            "8000000 gold, 1 cores",
            "1 / No remaining item",
        ),
        (
            4,
            Operation::Transfer,
            COOLDOWN,
            "Tier transfer: failed; no changes applied",
            "",
            "",
            "",
        ),
    ] {
        panel.operation = operation;
        panel.occurrence = [occurrence; 16];
        assert!(control_request(&mut panel).is_some());
        assert!(control_request(&mut panel).is_none());
        receive(&mut panel, u64::from(occurrence), payload);
        assert!(!panel.pending);
        assert!(panel.retry.is_none());
        let text = panel_text(&panel);
        assert!(text.lines().any(|line| line.starts_with(outcome)), "{text}");
        if payload == COOLDOWN {
            let Some(Reply::Result(receipt)) = &panel.decoded else {
                return Err("missing cooldown receipt");
            };
            assert_eq!(receipt.reason.as_deref(), Some("COOLDOWN"));
            assert!(receipt.resources.is_none());
        } else {
            assert!(text.contains(&format!("Dust: {dust} / 1000")), "{text}");
            assert!(
                text.contains(&format!("Spent: {spent}, 0 slivers")),
                "{text}"
            );
            assert!(text.contains(&format!("Tiers: {tiers}")), "{text}");
        }
    }

    panel.operation = Operation::QueryHistory;
    panel.occurrence = [0; 16];
    assert!(control_request(&mut panel).is_some());
    let history = format!(
        r#"[{{"ordinal":3,"receipt":{TRANSFER}}},{{"ordinal":2,"receipt":{FUSION_FAILURE}}},{{"ordinal":1,"receipt":{FUSION_SUCCESS}}}]"#
    );
    receive(&mut panel, 5, &history);
    let text = panel_text(&panel);
    assert!(
        text.contains("History #3\nTier transfer: succeeded"),
        "{text}"
    );
    assert!(text.contains("History #2\nFusion: failed"), "{text}");
    assert!(text.contains("History #1\nFusion: succeeded"), "{text}");
    assert!(
        text.contains("Failed fusion protected against tier loss"),
        "{text}"
    );
    assert!(control_request(&mut panel).is_some());
    Ok(())
}

fn receive(panel: &mut ItemForgePanel, command_id: u64, payload: &str) {
    apply_result(
        panel,
        &ServerMechanicResponse {
            command_id,
            status: CommandStatus::Accepted,
            server_sequence: command_id,
            payload: payload.as_bytes().to_vec(),
        },
    );
}
