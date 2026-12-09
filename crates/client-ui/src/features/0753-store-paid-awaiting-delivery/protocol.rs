//! Capability 753 extends the existing Store result consumer.
pub fn apply_result(
    panel: &mut crate::store::StorePanel,
    result: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
) {
    crate::store::apply_result(panel, result);
}

#[cfg(test)]
#[test]
fn paid_pending_preserves_confirmation() {
    use oteryn_client_runtime::{
        cui3::store as wire,
        server_mechanic::{CommandStatus, ServerMechanicResponse},
    };
    let mut panel = crate::store::StorePanel {
        selected: true,
        paid_awaiting_delivery_supported: true,
        pending: true,
        pending_action: wire::COMMAND_TYPE_STORE_PURCHASE,
        confirmed_purchase: Some(vec![1, 2, 3]),
        ..Default::default()
    };
    apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: vec![8, 7],
        },
    );
    assert_eq!(panel.confirmed_purchase, Some(vec![1, 2, 3]));
    assert!(!panel.pending);
    assert!(
        panel
            .feedback
            .as_deref()
            .is_some_and(|text| text.starts_with("Paid, awaiting delivery"))
    );
}
