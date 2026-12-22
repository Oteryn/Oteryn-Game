//! Why Game refused a paid service. Platform refunds it: the client says that the
//! refund appears in the coin history, never that the coins are already back.
use super::{
    StorePurchaseCode, StorePurchaseResult, StoreWireError, decode_purchase_result_selected,
};

pub const CAPABILITY_STORE_REFUSAL_REASON_V1: u32 = 802;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StoreRefusalReason {
    NameUnavailable = 1,
    AlreadyOwned = 2,
    LimitReached = 3,
    TargetIneligible = 4,
    /// The purchase was refunded on request before it was applied.
    Refunded = 5,
    Other = 6,
}

impl StoreRefusalReason {
    pub const ALL: [Self; 6] = [
        Self::NameUnavailable,
        Self::AlreadyOwned,
        Self::LimitReached,
        Self::TargetIneligible,
        Self::Refunded,
        Self::Other,
    ];
}

/// `OfferUnavailable` with the reason in field 4.
pub fn encode_refused_purchase(reason: StoreRefusalReason) -> Vec<u8> {
    vec![
        8,
        StorePurchaseCode::OfferUnavailable as u8,
        32,
        reason as u8,
    ]
}

/// Decode a purchase result. Only a selected capability 802 admits the reason.
pub fn decode_purchase_result_with_reason(
    paid_awaiting_delivery: bool,
    refusal_reason: bool,
    input: &[u8],
) -> Result<(StorePurchaseResult, Option<StoreRefusalReason>), StoreWireError> {
    if refusal_reason
        && let Some(reason) = StoreRefusalReason::ALL
            .into_iter()
            .find(|reason| encode_refused_purchase(*reason) == input)
    {
        let refused = StorePurchaseResult {
            code: StorePurchaseCode::OfferUnavailable,
            order_id: None,
            operation_id: None,
        };
        return Ok((refused, Some(reason)));
    }
    decode_purchase_result_selected(paid_awaiting_delivery, input).map(|result| (result, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_needs_its_capability_and_leaves_the_other_results_alone() {
        for (index, reason) in StoreRefusalReason::ALL.into_iter().enumerate() {
            let bytes = encode_refused_purchase(reason);
            assert_eq!(bytes, [8, 3, 32, index as u8 + 1]);
            assert!(decode_purchase_result_with_reason(true, false, &bytes).is_err());
            let decoded = decode_purchase_result_with_reason(false, true, &bytes);
            assert!(decoded.is_ok_and(|(result, decoded)| {
                result.code == StorePurchaseCode::OfferUnavailable && decoded == Some(reason)
            }));
        }
        for invalid in [
            &[8, 3, 32, 0][..],
            &[8, 3, 32, 7],
            &[8, 2, 32, 1],
            &[8, 7, 32, 1],
            &[32, 1],
        ] {
            assert!(decode_purchase_result_with_reason(true, true, invalid).is_err());
        }
        for plain in [&[8, 3][..], &[8, 7]] {
            assert_eq!(
                decode_purchase_result_with_reason(true, true, plain),
                decode_purchase_result_selected(true, plain).map(|result| (result, None))
            );
        }
    }
}
