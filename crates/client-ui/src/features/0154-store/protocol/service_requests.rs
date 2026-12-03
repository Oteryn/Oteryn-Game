//! Character-service customization for Store purchase requests.
use super::{NameInputStatus, StorePanel};
use oteryn_client_runtime::cui3::store::CHARACTER_NAME_CHANGE_OFFER;

pub(super) fn requested_name(panel: &mut StorePanel, offer_key: &str) -> Option<Option<String>> {
    if offer_key != CHARACTER_NAME_CHANGE_OFFER {
        return Some(None);
    }
    match &panel.name_input {
        Some((name, NameInputStatus::Valid)) if panel.name_input_supported => {
            Some(Some(name.clone()))
        }
        _ => {
            panel.feedback = Some(tr!("Enter valid store details").into());
            None
        }
    }
}

#[cfg(test)]
// Direct fixture construction keeps the wire assertions readable.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::store::purchase;
    use oteryn_client_runtime::cui3::store::{
        COMMAND_TYPE_STORE_PURCHASE, StoreCataloguePage, StoreOffer, decode_purchase_request,
    };

    #[test]
    fn personal_rename_purchase_sends_the_validated_name_and_retries_original_bytes() {
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        let mut panel = StorePanel {
            selected: true,
            name_input_supported: true,
            purchase_confirmed: true,
            purchase_request_id: id,
            catalogue: Some(StoreCataloguePage {
                catalog_revision: "revision".into(),
                offers: vec![StoreOffer {
                    offer_key: CHARACTER_NAME_CHANGE_OFFER.into(),
                    title: "Character Name Change".into(),
                    price: 250,
                    currency: "TIBIA_COIN".into(),
                }],
                next_page_cursor: String::new(),
                total_coins: 1000,
                transferable_coins: 1000,
            }),
            ..Default::default()
        };
        assert!(purchase(&mut panel).is_none());
        panel.name_input = Some(("Al Dric".into(), NameInputStatus::Valid));
        panel.purchase_confirmed = true;
        let command = purchase(&mut panel).unwrap();
        assert_eq!(command.command_type, COMMAND_TYPE_STORE_PURCHASE);
        let request = decode_purchase_request(&command.payload).unwrap();
        assert_eq!(request.requested_name.as_deref(), Some("Al Dric"));
        panel.name_input = Some(("Another Name".into(), NameInputStatus::Valid));
        panel.pending = false;
        panel.purchase_confirmed = true;
        assert_eq!(purchase(&mut panel), Some(command));
    }
}
