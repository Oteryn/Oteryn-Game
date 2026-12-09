use oteryn_client_runtime::{
    cui3::item_forge::{Operation, Request},
    server_mechanic::{CommandStatus, ServerMechanicResponse},
};
use oteryn_client_ui::item_forge::{ItemForgePanel, apply_result, control_request, panel_text};

// Native Forge receipts captured from the P18 dispatch PostgreSQL cases.
const FUSION_SUCCESS: &str = r#"{"applied":true,"bonus":0,"operation":"fusion","reason":null,"result":{"cores_created":0,"cores_spent":1,"dust":900,"dust_limit":1000,"first_item":3,"first_tier":1,"gold_spent":25000,"second_item":2,"second_tier":null,"slivers_created":0,"slivers_spent":0},"succeeded":true}"#;
const FUSION_FAILURE: &str = r#"{"applied":true,"bonus":8,"operation":"fusion","reason":null,"result":{"cores_created":0,"cores_spent":1,"dust":800,"dust_limit":1000,"first_item":10,"first_tier":1,"gold_spent":20000000,"second_item":9,"second_tier":1,"slivers_created":0,"slivers_spent":0},"succeeded":false}"#;
const TRANSFER: &str = r#"{"applied":true,"bonus":0,"operation":"transfer","reason":null,"result":{"cores_created":0,"cores_spent":1,"dust":700,"dust_limit":1000,"first_item":20,"first_tier":1,"gold_spent":8000000,"second_item":19,"second_tier":null,"slivers_created":0,"slivers_spent":0},"succeeded":true}"#;
const COOLDOWN: [u8; 2] = [246, 4];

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
            "25000 gold, 1 cores",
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
        assert!(text.contains(&format!("Dust: {dust} / 1000")), "{text}");
        assert!(
            text.contains(&format!("Spent: {spent}, 0 slivers")),
            "{text}"
        );
        assert!(text.contains(&format!("Tiers: {tiers}")), "{text}");
    }

    let last_paid = panel.decoded.clone();
    panel.operation = Operation::DustToSlivers;
    panel.occurrence = [4; 16];
    let cooled_down_attempt = control_request(&mut panel).ok_or("cooldown attempt")?;
    assert!(control_request(&mut panel).is_none());
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 4,
            status: CommandStatus::Rejected,
            server_sequence: 4,
            payload: COOLDOWN.to_vec(),
        },
    );
    assert!(!panel.pending);
    // The typed cooldown shares Busy with uncertain replies. The native control
    // must retain this exact attempt and keep other paid requests blocked.
    assert!(panel.retry_uncertain);
    assert_eq!(panel.retry, Request::decode(&cooled_down_attempt.payload));
    assert_eq!(panel.decoded, last_paid);
    assert_eq!(
        panel.feedback.as_deref(),
        Some("The Forge is busy. Retry the same attempt."),
    );
    panel.occurrence = [5; 16];
    assert!(control_request(&mut panel).is_none());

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
