use super::*;
use crate::charm_wire::{push_message_field, push_varint_field, read_varint};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorePurchaseRequest {
    pub purchase_request_id: [u8; 16],
    pub offer_key: String,
    pub catalog_revision: String,
    pub price: u64,
    pub currency: String,
    pub requested_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StorePurchaseCode {
    Accepted = 1,
    StaleQuote = 2,
    OfferUnavailable = 3,
    PurchaseDisabled = 4,
    InsufficientBalance = 5,
    AccountRestricted = 6,
    PaidAwaitingDelivery = 7,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorePurchaseResult {
    pub code: StorePurchaseCode,
    pub order_id: Option<[u8; 16]>,
    pub operation_id: Option<[u8; 16]>,
}

pub const CAPABILITY_NAME_INPUT_V1: u32 = 587;
pub const COMMAND_TYPE_NAME_INPUT: u32 = 6337;
pub const CHARACTER_NAME_CHANGE_OFFER: &str = "store:character-name-change";
pub const MAX_NAME_INPUT_BYTES: usize = 128;

/// Syntax validation is owned by Game's CharacterName policy; this checks only framing.
pub fn decode_name_input(bytes: &[u8]) -> Result<&str, StoreWireError> {
    if bytes.len() > MAX_NAME_INPUT_BYTES {
        return Err(StoreWireError::LimitExceeded);
    }
    std::str::from_utf8(bytes).map_err(|_| StoreWireError::Malformed)
}

pub fn decode_name_input_result(bytes: &[u8]) -> Result<bool, StoreWireError> {
    match bytes {
        [0] => Ok(false),
        [1] => Ok(true),
        _ => Err(StoreWireError::Malformed),
    }
}

pub fn encode_purchase_request(value: &StorePurchaseRequest) -> Result<Vec<u8>, StoreWireError> {
    if !valid_uuid_v7(&value.purchase_request_id)
        || !valid_key(&value.offer_key)
        || !valid_key(&value.catalog_revision)
        || value.price == 0
        || !valid_key(&value.currency)
    {
        return Err(StoreWireError::Malformed);
    }
    let mut out = Vec::new();
    push_message_field(&mut out, 1, &value.purchase_request_id);
    push_message_field(&mut out, 2, value.offer_key.as_bytes());
    push_message_field(&mut out, 3, value.catalog_revision.as_bytes());
    push_varint_field(&mut out, 4, value.price);
    push_message_field(&mut out, 5, value.currency.as_bytes());
    if let Some(name) = &value.requested_name {
        if value.offer_key != CHARACTER_NAME_CHANGE_OFFER {
            return Err(StoreWireError::Malformed);
        }
        decode_name_input(name.as_bytes())?;
        push_message_field(&mut out, 7, name.as_bytes());
    }
    if out.len() > MAX_STORE_REQUEST_BYTES {
        return Err(StoreWireError::LimitExceeded);
    }
    Ok(out)
}

pub fn decode_purchase_request(input: &[u8]) -> Result<StorePurchaseRequest, StoreWireError> {
    decode_purchase_request_with_hireling(input).map(|(request, _)| request)
}

pub fn decode_purchase_request_with_hireling(
    input: &[u8],
) -> Result<(StorePurchaseRequest, Option<StoreHirelingCustomization>), StoreWireError> {
    if input.len() > MAX_STORE_REQUEST_BYTES {
        return Err(StoreWireError::LimitExceeded);
    }
    let mut id = None;
    let mut offer = None;
    let mut revision = None;
    let mut price = None;
    let mut currency = None;
    let mut hireling = None;
    let mut requested_name = None;
    let mut at = 0;
    while at < input.len() {
        let tag = read_varint(input, &mut at)?;
        match tag {
            10 => crate::charm_wire::set_once(
                &mut id,
                crate::charm_wire::read_bytes(input, &mut at)?,
            )?,
            18 => crate::charm_wire::set_once(
                &mut offer,
                crate::charm_wire::read_bytes(input, &mut at)?,
            )?,
            26 => crate::charm_wire::set_once(
                &mut revision,
                crate::charm_wire::read_bytes(input, &mut at)?,
            )?,
            32 => crate::charm_wire::set_once(&mut price, read_varint(input, &mut at)?)?,
            42 => crate::charm_wire::set_once(
                &mut currency,
                crate::charm_wire::read_bytes(input, &mut at)?,
            )?,
            50 => crate::charm_wire::set_once(
                &mut hireling,
                StoreHirelingCustomization::decode(crate::charm_wire::read_bytes(input, &mut at)?)?,
            )?,
            58 => crate::charm_wire::set_once(
                &mut requested_name,
                decode_name_input(crate::charm_wire::read_bytes(input, &mut at)?)?,
            )?,
            _ => return Err(StoreWireError::Malformed),
        }
    }
    let offer = as_text(offer.ok_or(StoreWireError::Malformed)?, MAX_STORE_KEY_BYTES)?;
    let revision = as_text(
        revision.ok_or(StoreWireError::Malformed)?,
        MAX_STORE_KEY_BYTES,
    )?;
    let currency = as_text(
        currency.ok_or(StoreWireError::Malformed)?,
        MAX_STORE_KEY_BYTES,
    )?;
    let price = price.ok_or(StoreWireError::Malformed)?;
    if !valid_key(offer) || !valid_key(revision) || !valid_key(currency) || price == 0 {
        return Err(StoreWireError::Malformed);
    }
    if requested_name.is_some() && (offer != CHARACTER_NAME_CHANGE_OFFER || hireling.is_some()) {
        return Err(StoreWireError::Malformed);
    }
    Ok((
        StorePurchaseRequest {
            purchase_request_id: as_uuid(id.ok_or(StoreWireError::Malformed)?)?,
            offer_key: offer.into(),
            catalog_revision: revision.into(),
            price,
            currency: currency.into(),
            requested_name: requested_name.map(str::to_owned),
        },
        hireling,
    ))
}

pub const CAPABILITY_STORE_PAID_AWAITING_DELIVERY_V1: u32 = 753;

pub fn encode_purchase_result(value: &StorePurchaseResult) -> Result<Vec<u8>, StoreWireError> {
    encode_purchase_result_selected(false, value)
}

pub fn encode_purchase_result_selected(
    selected: bool,
    value: &StorePurchaseResult,
) -> Result<Vec<u8>, StoreWireError> {
    if value.code == StorePurchaseCode::PaidAwaitingDelivery && !selected {
        return Err(StoreWireError::Malformed);
    }
    let has_ids = value.order_id.is_some() && value.operation_id.is_some();
    let allows_ids = matches!(
        value.code,
        StorePurchaseCode::Accepted | StorePurchaseCode::PaidAwaitingDelivery
    );
    if value.order_id.is_some() != value.operation_id.is_some()
        || (value.code == StorePurchaseCode::Accepted && !has_ids)
        || (has_ids && !allows_ids)
    {
        return Err(StoreWireError::Malformed);
    }
    let mut out = Vec::new();
    push_varint_field(&mut out, 1, value.code as u64);
    if let Some(id) = value.order_id {
        if !valid_uuid_v7(&id) {
            return Err(StoreWireError::Malformed);
        }
        push_message_field(&mut out, 2, &id)
    }
    if let Some(id) = value.operation_id {
        if !valid_uuid_v7(&id) {
            return Err(StoreWireError::Malformed);
        }
        push_message_field(&mut out, 3, &id)
    }
    Ok(out)
}

pub fn decode_purchase_result(input: &[u8]) -> Result<StorePurchaseResult, StoreWireError> {
    decode_purchase_result_selected(false, input)
}

pub fn decode_purchase_result_selected(
    selected: bool,
    input: &[u8],
) -> Result<StorePurchaseResult, StoreWireError> {
    if input.len() > 64 {
        return Err(StoreWireError::LimitExceeded);
    }
    let mut code = None;
    let mut order = None;
    let mut operation = None;
    let mut at = 0;
    while at < input.len() {
        let tag = read_varint(input, &mut at)?;
        match tag {
            8 => crate::charm_wire::set_once(&mut code, read_varint(input, &mut at)?)?,
            18 => crate::charm_wire::set_once(
                &mut order,
                as_uuid(crate::charm_wire::read_bytes(input, &mut at)?)?,
            )?,
            26 => crate::charm_wire::set_once(
                &mut operation,
                as_uuid(crate::charm_wire::read_bytes(input, &mut at)?)?,
            )?,
            _ => return Err(StoreWireError::Malformed),
        }
    }
    let code = match code {
        Some(1) => StorePurchaseCode::Accepted,
        Some(2) => StorePurchaseCode::StaleQuote,
        Some(3) => StorePurchaseCode::OfferUnavailable,
        Some(4) => StorePurchaseCode::PurchaseDisabled,
        Some(5) => StorePurchaseCode::InsufficientBalance,
        Some(6) => StorePurchaseCode::AccountRestricted,
        Some(7) if selected => StorePurchaseCode::PaidAwaitingDelivery,
        _ => return Err(StoreWireError::Malformed),
    };
    let result = StorePurchaseResult {
        code,
        order_id: order,
        operation_id: operation,
    };
    encode_purchase_result_selected(selected, &result)?;
    Ok(result)
}

#[cfg(test)]
mod name_input_tests {
    use super::*;

    #[test]
    fn store_name_input_leaves_character_policy_to_the_server() {
        assert_eq!(decode_name_input(b"Al Dric"), Ok("Al Dric"));
        assert_eq!(decode_name_input(b" Al  Dric "), Ok(" Al  Dric "));
        assert_eq!(decode_name_input(&[0xff]), Err(StoreWireError::Malformed));
        assert_eq!(
            decode_name_input(&[b'a'; MAX_NAME_INPUT_BYTES + 1]),
            Err(StoreWireError::LimitExceeded)
        );
        assert_eq!(decode_name_input_result(&[0]), Ok(false));
        assert_eq!(decode_name_input_result(&[1]), Ok(true));
        assert_eq!(
            decode_name_input_result(&[1, 0]),
            Err(StoreWireError::Malformed)
        );
    }
}

#[cfg(test)]
mod paid_pending_tests {
    use super::*;
    #[test]
    fn paid_pending_is_selected_and_legacy_purchase_bytes_are_unchanged() {
        for code in [
            StorePurchaseCode::StaleQuote,
            StorePurchaseCode::OfferUnavailable,
            StorePurchaseCode::PurchaseDisabled,
            StorePurchaseCode::InsufficientBalance,
            StorePurchaseCode::AccountRestricted,
        ] {
            let result = StorePurchaseResult {
                code,
                order_id: None,
                operation_id: None,
            };
            assert_eq!(
                encode_purchase_result_selected(false, &result),
                Ok(vec![8, code as u8])
            );
            assert_eq!(
                encode_purchase_result_selected(true, &result),
                encode_purchase_result(&result)
            );
        }
        let pending = StorePurchaseResult {
            code: StorePurchaseCode::PaidAwaitingDelivery,
            order_id: None,
            operation_id: None,
        };
        assert!(encode_purchase_result(&pending).is_err());
        assert!(decode_purchase_result(&[8, 7]).is_err());
        assert_eq!(
            encode_purchase_result_selected(true, &pending),
            Ok(vec![8, 7])
        );
        assert_eq!(decode_purchase_result_selected(true, &[8, 7]), Ok(pending));
        let id = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
        let identified = StorePurchaseResult {
            code: StorePurchaseCode::PaidAwaitingDelivery,
            order_id: Some(id),
            operation_id: Some(id),
        };
        assert!(encode_purchase_result(&identified).is_err());
        assert_eq!(
            encode_purchase_result_selected(true, &identified)
                .and_then(|bytes| decode_purchase_result_selected(true, &bytes)),
            Ok(identified.clone())
        );
        assert!(
            encode_purchase_result_selected(
                true,
                &StorePurchaseResult {
                    operation_id: None,
                    ..identified
                }
            )
            .is_err()
        );
    }
}
