//! Capability 802: why Game refused a paid service. The refund appears in the coin history; the
//! texts never say that the coins are already back.
use crate::store::StorePanel;
use oteryn_client_runtime::{
    cui3::store::{StoreRefusalReason, decode_purchase_result_with_reason},
    server_mechanic::ServerMechanicResponse,
};

pub fn notice(reason: StoreRefusalReason) -> &'static str {
    match reason {
        StoreRefusalReason::NameUnavailable => {
            "The name is taken, reserved or not allowed. The refund appears in your coin history."
        }
        StoreRefusalReason::AlreadyOwned => {
            "You already have this service. The refund appears in your coin history."
        }
        StoreRefusalReason::LimitReached => {
            "This purchase does not fit under your limit. The refund appears in your coin history."
        }
        StoreRefusalReason::TargetIneligible => {
            "The chosen character, Hireling or account cannot receive this service. The refund appears in your coin history."
        }
        StoreRefusalReason::Refunded => {
            "This purchase was refunded before it was applied. The refund appears in your coin history."
        }
        StoreRefusalReason::Other => {
            "The service could not be applied. The refund appears in your coin history."
        }
    }
}

/// Settles the purchase when its result carries a reason; any other result is left alone.
pub fn apply(panel: &mut StorePanel, result: &ServerMechanicResponse) -> bool {
    let Ok((_, Some(reason))) = decode_purchase_result_with_reason(
        panel.paid_awaiting_delivery_supported,
        panel.refusal_reason_supported,
        &result.payload,
    ) else {
        return false;
    };
    panel.confirmed_purchase = None;
    panel.balance_refresh = true;
    panel.feedback = Some(notice(reason).into());
    true
}

#[cfg(test)]
#[test]
fn a_refused_paid_service_says_why_and_points_to_the_refund() {
    use oteryn_client_runtime::{cui3::store as wire, server_mechanic::CommandStatus};
    for reason in StoreRefusalReason::ALL {
        for selected in [true, false] {
            let mut panel = StorePanel {
                selected: true,
                refusal_reason_supported: selected,
                pending: true,
                pending_action: wire::COMMAND_TYPE_STORE_PURCHASE,
                confirmed_purchase: Some(vec![1, 2, 3]),
                ..Default::default()
            };
            let result = ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: wire::encode_refused_purchase(reason),
            };
            crate::store::apply_result(&mut panel, &result);
            assert!(!panel.pending);
            assert_eq!(panel.confirmed_purchase.is_none(), selected);
            assert_eq!(panel.balance_refresh, selected);
            assert_eq!(panel.feedback.as_deref() == Some(notice(reason)), selected);
        }
        assert!(notice(reason).ends_with("The refund appears in your coin history."));
    }
}
