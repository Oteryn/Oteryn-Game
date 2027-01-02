use super::{StorePage, StorePanel};
use oteryn_client_runtime::cui3::refusal_detail::{RefusalDetail, split_command_refusal_detail};
use oteryn_client_runtime::cui3::store::{self, *};
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
use oteryn_client_runtime::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION;

pub fn command(command_type: u32, payload: Vec<u8>) -> Option<ServerMechanicCommand> {
    if matches!(
        command_type,
        store::cosmetic_tokens::BALANCE | store::cosmetic_tokens::PURCHASE
    ) {
        return Some(ServerMechanicCommand {
            capability: store::cosmetic_tokens::CAPABILITY,
            command_type,
            payload,
        });
    }
    if command_type == oteryn_client_runtime::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION {
        return Some(crate::server_modal::hireling_store(payload));
    }
    ((183..=186).contains(&command_type) || command_type == store::browse::COMMAND_TYPE).then_some(
        ServerMechanicCommand {
            capability: 154,
            command_type,
            payload,
        },
    )
}
fn encoded(
    panel: &mut StorePanel,
    kind: u32,
    payload: Result<Vec<u8>, StoreWireError>,
) -> Option<ServerMechanicCommand> {
    let payload = payload.ok().or_else(|| {
        panel.feedback = Some(tr!("Enter valid store details").into());
        None
    })?;
    request(panel, command(kind, payload)?)
}
// CLIGAP-W09 accepted transport difference: follow Game's opaque catalogue cursor,
// reset it on category changes; Crystal sends category offers without this cursor.
pub fn catalogue(panel: &mut StorePanel) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    panel.page = StorePage::Catalogue;
    if panel.category != panel.catalogue_category {
        panel.catalogue = None;
        panel.selected_offer = 0;
        panel.catalogue_category = panel.category.clone();
    }
    let cursor = panel
        .catalogue
        .as_ref()
        .map_or_else(String::new, |p| p.next_page_cursor.clone());
    encoded(
        panel,
        COMMAND_TYPE_STORE_CATALOGUE_PAGE,
        store::encode_catalogue_request(&StoreCatalogueRequest {
            category: panel.category.clone(),
            page_cursor: cursor,
        }),
    )
}
pub fn history(panel: &mut StorePanel) -> Option<ServerMechanicCommand> {
    panel.page = StorePage::History;
    encoded(
        panel,
        COMMAND_TYPE_STORE_HISTORY_PAGE,
        store::encode_history_request(&StoreHistoryRequest {
            page_cursor: String::new(),
        }),
    )
}
pub fn purchase(panel: &mut StorePanel) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    if !panel.purchase_confirmed {
        panel.feedback = Some(tr!("Confirm this purchase first").into());
        return None;
    }
    if let Some(payload) = panel.confirmed_purchase.clone() {
        panel.purchase_confirmed = false;
        let kind = purchase_kind(&payload);
        return encoded(panel, kind, Ok(payload));
    }
    let offer = panel
        .catalogue
        .as_ref()
        .and_then(|page| page.offers.get(panel.selected_offer))
        .cloned()
        .or_else(|| {
            panel.feedback = Some(tr!("Select an offer from the server catalogue").into());
            None
        })?;
    let revision = panel.catalogue.as_ref()?.catalog_revision.clone();
    panel.purchase_confirmed = false;
    // Crystal 201189f, data/modules/scripts/gamestore/gamestore.lua:6302-6332:
    // hire / rename / sex-change identities. init.lua:1877-1900,1951-1972,1990-2020:
    // hire takes name+sex, rename takes target+name, sex-change toggles target.
    // An omitted identity opens the server's owned-Hireling choice modal.
    // Prices, currency and revision always come from the selected server row.
    let customization = match offer.offer_key.as_str() {
        "store:hireling:25440" => Some(StoreHirelingCustomization {
            hireling_id: None,
            name: Some(panel.hireling_name.clone()),
            sex: Some(panel.hireling_sex),
        }),
        "store:hireling:25438"
            if panel.hireling_id.is_none()
                && panel.hireling_name.is_empty()
                && panel.hireling_modal_input_selected =>
        {
            None
        }
        "store:hireling:25438" | "store:hireling:25437" => (panel.hireling_id.is_some()
            || offer.offer_key == "store:hireling:25438")
            .then(|| StoreHirelingCustomization {
                hireling_id: panel.hireling_id,
                name: (offer.offer_key == "store:hireling:25438")
                    .then(|| panel.hireling_name.clone()),
                sex: None,
            }),
        _ => None,
    };
    let requested_name = super::service_requests::requested_name(panel, &offer.offer_key)?;
    let quote = StorePurchaseRequest {
        purchase_request_id: panel.purchase_request_id,
        offer_key: offer.offer_key,
        catalog_revision: revision,
        price: offer.price,
        currency: offer.currency,
        requested_name,
    };
    let payload = match customization {
        Some(c) => store::encode_hireling_purchase_request(&quote, &c),
        None => store::encode_purchase_request(&quote),
    };
    let payload = payload.ok().or_else(|| {
        panel.feedback = Some(tr!("Enter valid store details").into());
        None
    })?;
    let kind = purchase_kind(&payload);
    let command = encoded(panel, kind, Ok(payload))?;
    panel.confirmed_purchase = Some(command.payload.clone());
    panel.purchase_unsent = true;
    Some(command)
}

fn purchase_kind(payload: &[u8]) -> u32 {
    if store::decode_purchase_request(payload)
        .is_ok_and(|quote| quote.currency == store::cosmetic_tokens::CURRENCY)
    {
        store::cosmetic_tokens::PURCHASE
    } else if store::decode_purchase_request_with_hireling(payload).is_ok_and(|(quote, custom)| {
        matches!(
            quote.offer_key.as_str(),
            "store:hireling:25438" | "store:hireling:25437"
        ) && custom.is_none_or(|c| c.hireling_id.is_none())
    }) {
        oteryn_client_runtime::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION
    } else {
        COMMAND_TYPE_STORE_PURCHASE
    }
}

pub fn claim(panel: &mut StorePanel) -> Option<ServerMechanicCommand> {
    panel.page = StorePage::Inbox;
    encoded(
        panel,
        COMMAND_TYPE_STORE_INBOX_CLAIM,
        store::encode_inbox_claim_request(&StoreInboxClaimRequest {
            fulfilment_unit_id: panel.fulfilment_unit_id.clone(),
        }),
    )
}
pub fn request(
    panel: &mut StorePanel,
    command: ServerMechanicCommand,
) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    if command.capability == oteryn_client_runtime::server_modal::CAPABILITY_SERVER_MODAL_V1
        && !panel.hireling_modal_selected
    {
        panel.feedback = Some(tr!("Enter the Hireling identity").into());
        return None;
    }
    panel.pending = true;
    panel.pending_action = command.command_type;
    panel.background = false;
    if matches!(
        command.command_type,
        COMMAND_TYPE_STORE_PURCHASE
            | store::cosmetic_tokens::PURCHASE
            | COMMAND_TYPE_HIRELING_STORE_SELECTION
    ) {
        panel.purchase = None;
    }
    panel.inbox_query_pending = if command.command_type != COMMAND_TYPE_STORE_INBOX_CLAIM {
        None
    } else if command.payload == STORE_INBOX_QUERY {
        Some(None)
    } else {
        store::decode_inbox_query(&command.payload)
    };
    panel.feedback = None;
    panel.retained_feedback = None;
    Some(command)
}
/// A request the player did not ask for: it keeps the message that is already shown.
pub fn background(
    panel: &mut StorePanel,
    command: ServerMechanicCommand,
) -> Option<ServerMechanicCommand> {
    let feedback = panel.feedback.clone();
    let command = request(panel, command)?;
    panel.background = true;
    panel.feedback.clone_from(&feedback);
    panel.retained_feedback = feedback;
    Some(command)
}
pub(super) fn store_refusal(result: &ServerMechanicResponse) -> Option<RefusalDetail> {
    if !matches!(
        result.status,
        CommandStatus::Rejected | CommandStatus::DuplicateReplay
    ) {
        return None;
    }
    match split_command_refusal_detail(&result.payload).ok()? {
        ([], detail) => detail,
        _ => None,
    }
}

pub fn apply_result(panel: &mut StorePanel, result: &ServerMechanicResponse) {
    apply_result_with_modal_input(panel, result, false);
}

pub fn apply_result_with_modal_input(
    panel: &mut StorePanel,
    result: &ServerMechanicResponse,
    modal_input: bool,
) {
    let retained = panel.retained_feedback.take();
    apply_reply(panel, result, modal_input);
    if let Some(retained) = retained {
        panel.feedback = Some(match panel.feedback.take() {
            Some(notice) if notice != retained => format!("{retained}\n{notice}"),
            _ => retained,
        });
    }
}

fn apply_reply(panel: &mut StorePanel, result: &ServerMechanicResponse, modal_input: bool) {
    if super::extensions::apply(panel, result) {
        if panel.pending_action == store::COMMAND_TYPE_NAME_INPUT
            && store_refusal(result) == Some(RefusalDetail::InvalidRequest)
        {
            panel.feedback = Some("The Store name request was invalid".into());
        }
        return;
    }
    if panel.pending_action == store::browse::COMMAND_TYPE {
        super::browser::apply_browse(panel, result);
        return;
    }

    panel.pending = false;
    let coin_history = std::mem::take(&mut panel.coin_history.pending);
    let inbox_query = std::mem::take(&mut panel.inbox_query_pending);
    if panel.pending_action == store::cosmetic_tokens::BALANCE {
        panel.cosmetic_tokens = None;
    }
    if matches!(
        panel.pending_action,
        COMMAND_TYPE_STORE_PURCHASE | store::cosmetic_tokens::PURCHASE
    ) {
        if crate::store_refusal_reason::apply(panel, result) {
            return;
        }
        let code = store::decode_purchase_result_selected(
            panel.paid_awaiting_delivery_supported,
            &result.payload,
        )
        .map(|purchase| purchase.code);
        match code {
            Ok(StorePurchaseCode::PaidAwaitingDelivery) => {
                panel.balance_refresh = true;
                panel.feedback = Some(
                    super::view::purchase_notice(StorePurchaseCode::PaidAwaitingDelivery).into(),
                );
                return;
            }
            Ok(StorePurchaseCode::OfferUnavailable)
                if panel.paid_awaiting_delivery_supported
                    && result.status == CommandStatus::Rejected =>
            {
                panel.confirmed_purchase = None;
                panel.feedback = Some(
                    "This purchase can no longer be completed. Check your Store purchase history."
                        .into(),
                );
                return;
            }
            _ => {}
        }
    }
    if panel.pending_action
        == oteryn_client_runtime::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION
        && panel.paid_awaiting_delivery_supported
        && result.status == CommandStatus::Rejected
        && store::decode_purchase_result(&result.payload)
            .is_ok_and(|purchase| purchase.code == StorePurchaseCode::OfferUnavailable)
    {
        panel.confirmed_purchase = None;
        panel.feedback = Some("You do not own a Hireling for this purchase.".into());
        return;
    }
    let detail = store_refusal(result);
    let feedback = match (panel.pending_action, detail) {
        (COMMAND_TYPE_STORE_CATALOGUE_PAGE, Some(RefusalDetail::InvalidCursor)) => {
            if let Some(page) = &mut panel.catalogue {
                page.next_page_cursor.clear();
            }
            Some("The Store catalogue changed. Reopen the first page.")
        }
        (COMMAND_TYPE_STORE_CATALOGUE_PAGE, Some(RefusalDetail::CatalogueUnavailable)) => {
            Some("The Store catalogue is currently unavailable")
        }
        (COMMAND_TYPE_STORE_INBOX_CLAIM, Some(RefusalDetail::Unavailable))
            if inbox_query.is_none() =>
        {
            Some(
                "The claim result is unavailable. Check your inventory and refresh the Store Inbox before trying again.",
            )
        }
        (_, Some(RefusalDetail::Unavailable)) => Some(tr!(
            "The Store is temporarily unavailable. Try again shortly."
        )),
        (_, Some(RefusalDetail::InvalidRequest)) => Some("The Store request was invalid"),
        (_, Some(RefusalDetail::AuthorityChanged)) => {
            Some("You no longer have control for this Store action")
        }
        _ => None,
    };
    if let Some(feedback) = feedback {
        panel.feedback = Some(feedback.into());
        return;
    }
    if detail.is_some()
        || !matches!(
            result.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        )
    {
        if let Some(notice) = action_refusal(panel.pending_action, result.status) {
            panel.feedback = Some(notice.into());
            return;
        }
        panel.feedback = Some(match panel.pending_action {
            COMMAND_TYPE_STORE_CATALOGUE_PAGE => "Could not load the Store catalogue. Try refreshing it.".into(),
            COMMAND_TYPE_STORE_HISTORY_PAGE if coin_history => "Could not load coin history. Try refreshing it.".into(),
            COMMAND_TYPE_STORE_HISTORY_PAGE => "Could not load Store purchase history. Try refreshing it.".into(),
            COMMAND_TYPE_STORE_INBOX_CLAIM if inbox_query.is_some() => "Could not load the Store Inbox. Try refreshing it.".into(),
            COMMAND_TYPE_STORE_INBOX_CLAIM if result.status == CommandStatus::DuplicateOutcomeExpired => {
                "The claim result has expired. Check your inventory and refresh the Store Inbox before trying again.".into()
            }
            COMMAND_TYPE_STORE_INBOX_CLAIM => "The server refused the claim. Refresh the Store Inbox before trying again.".into(),
            COMMAND_TYPE_STORE_PURCHASE | store::cosmetic_tokens::PURCHASE if result.status == CommandStatus::DuplicateOutcomeExpired => {
                "The purchase result has expired. Check your purchase history before trying again.".into()
            }
            COMMAND_TYPE_STORE_PURCHASE | store::cosmetic_tokens::PURCHASE => {
                "The server refused the purchase. You can retry the same confirmation.".into()
            }
            _ => lfmt!("Server refused store action: {:?}", result.status),
        });
        return;
    }
    if panel.pending_action
        == oteryn_client_runtime::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION
    {
        if result.status == CommandStatus::DuplicateReplay && result.payload.is_empty() {
            panel.hireling_modal_id = None;
            panel.feedback =
                action_refusal(panel.pending_action, CommandStatus::DuplicateOutcomeExpired)
                    .map(str::to_owned);
            return;
        }
        panel.feedback = Some(
            match crate::server_modal_input::decode_reply(
                modal_input || panel.hireling_modal_input_selected,
                &result.payload,
            ) {
                Ok((oteryn_client_runtime::server_modal::Reply::Dialog(dialog), _)) => {
                    panel.hireling_modal_id = Some(dialog.id);
                    panel.hireling_modal_unsubmitted = panel.paid_awaiting_delivery_supported
                        && dialog.cancel_button == Some(2)
                        && matches!(
                            dialog.buttons.as_slice(),
                            [(oteryn_client_runtime::server_modal::HIRELING_STORE_UNSUBMITTED_SELECT, _), (2, _)]
                        );
                    dialog.message
                }
                _ => tr!("The server returned invalid store data").into(),
            },
        );
        return;
    }
    let decoded = match panel.pending_action {
        store::cosmetic_tokens::BALANCE => store::cosmetic_tokens::decode_balance(&result.payload)
            .map(|balance| panel.cosmetic_tokens = Some(balance)),
        COMMAND_TYPE_STORE_CATALOGUE_PAGE => {
            store::decode_catalogue_page(&result.payload).map(|v| {
                if panel.catalogue_category == super::browser::BLESSINGS_CATEGORY
                    && panel.browser.category == super::browser::BLESSINGS_CATEGORY
                {
                    super::browser::apply_blessings(panel, v);
                } else {
                    panel.selected_offer = 0;
                    panel.catalogue = Some(v);
                }
            })
        }
        COMMAND_TYPE_STORE_HISTORY_PAGE if coin_history => {
            store::decode_coin_history_page(&result.payload).map(|page| {
                panel.coin_history.page_number = panel.coin_history.requested_page;
                panel.coin_history.page = Some(page);
            })
        }
        COMMAND_TYPE_STORE_HISTORY_PAGE => {
            store::decode_history_page(&result.payload).map(|v| panel.history = Some(v))
        }
        COMMAND_TYPE_STORE_INBOX_CLAIM if inbox_query.is_some() => {
            store::decode_inbox_page(&result.payload).map(|page| {
                panel.inbox = page;
                panel.inbox_page_cursor = inbox_query.flatten();
            })
        }
        COMMAND_TYPE_STORE_INBOX_CLAIM => {
            store::decode_claim_receipt(&result.payload).map(|receipt| {
                if matches!(
                    receipt.result,
                    StoreClaimCode::Committed | StoreClaimCode::Revoked
                ) {
                    panel
                        .inbox
                        .entries
                        .retain(|entry| entry.claim_key() != receipt.fulfilment_unit_id);
                }
                panel.claim = Some(receipt);
            })
        }
        _ => store::decode_purchase_result(&result.payload).map(|v| {
            panel.confirmed_purchase = None;
            if v.code == StorePurchaseCode::Accepted {
                if panel.pending_action == store::cosmetic_tokens::PURCHASE {
                    panel.token_balance_refresh = true;
                } else {
                    panel.balance_refresh = true;
                }
            }
            panel.purchase = Some(v);
        }),
    };
    panel.feedback = decoded
        .err()
        .map(|_| tr!("The server returned invalid store data").into());
}

fn action_refusal(action: u32, status: CommandStatus) -> Option<&'static str> {
    Some(match (action, status) {
        (store::cosmetic_tokens::BALANCE, CommandStatus::Rejected) => {
            "The server refused the Cosmetic Token balance request. Use Refresh token balance to try again."
        }
        (store::cosmetic_tokens::BALANCE, CommandStatus::DuplicateOutcomeExpired) => {
            "The Cosmetic Token balance reply expired. Use Refresh token balance to try again."
        }
        (store::cosmetic_tokens::PURCHASE, CommandStatus::Rejected) => {
            "The server refused the Cosmetic Token purchase. Use Retry purchase to try again."
        }
        (store::cosmetic_tokens::PURCHASE, CommandStatus::DuplicateOutcomeExpired) => {
            "The Cosmetic Token purchase receipt expired. Use Retry purchase to check the original purchase."
        }
        (COMMAND_TYPE_HIRELING_STORE_SELECTION, CommandStatus::Rejected) => {
            "The server refused the Hireling selection. Use Retry purchase to request the selection again."
        }
        (COMMAND_TYPE_HIRELING_STORE_SELECTION, CommandStatus::DuplicateOutcomeExpired) => {
            "The Hireling selection reply expired. Use Retry purchase to request the selection again."
        }
        _ => return None,
    })
}

pub fn browse_request(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
    sort: u8,
    step: i8,
) -> Option<ServerMechanicCommand> {
    super::browser::browse(panel, category, search, sort, step)
}

/// Explicit input choice; the selected quote carries the currency through confirmation.
pub fn choose_payment(panel: &mut StorePanel, tokens: bool) -> bool {
    if panel.pending || panel.confirmed_purchase.is_some() {
        return false;
    }
    let Some(page) = &mut panel.catalogue else {
        return false;
    };
    let Some(offer) = page.offers.get_mut(panel.selected_offer) else {
        return false;
    };
    let category = panel
        .browser
        .page
        .as_ref()
        .and_then(|p| p.products.get(panel.browser.selected))
        .filter(|p| p.offer.offer_key == offer.offer_key)
        .map_or(panel.category.as_str(), |p| p.category.as_str());
    if tokens
        && (!panel.token_supported
            || panel.cosmetic_tokens.is_none()
            || !store::cosmetic_tokens::eligible(category))
    {
        return false;
    }
    offer.currency = if tokens {
        store::cosmetic_tokens::CURRENCY
    } else {
        "TIBIA_COIN"
    }
    .into();
    panel.purchase_confirmed = false;
    true
}

/// Retain the server product identity and price while confirming an explicit token choice.
pub fn confirmation_quote(panel: &StorePanel) -> Option<StoreCataloguePage> {
    let quote = panel.catalogue.as_ref()?;
    if panel.confirmed_purchase.is_some() {
        return Some(quote.clone());
    }
    let product = panel
        .browser
        .page
        .as_ref()?
        .products
        .get(panel.browser.selected)?;
    let selected = quote.offers.first()?;
    let mut expected = product.offer.clone();
    if selected.currency == store::cosmetic_tokens::CURRENCY
        && panel.token_supported
        && panel.cosmetic_tokens.is_some()
        && store::cosmetic_tokens::eligible(&product.category)
    {
        expected.currency = store::cosmetic_tokens::CURRENCY.into();
    }
    (quote.catalog_revision == product.revision && quote.offers.len() == 1 && *selected == expected)
        .then(|| quote.clone())
}

#[cfg(test)]
// Direct fixture construction keeps the wire assertions readable.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn store_failed_token_balance_refresh_clears_spendable_balance() -> Result<(), &'static str> {
        for (status, payload) in [
            (CommandStatus::Rejected, Vec::new()),
            (CommandStatus::Accepted, vec![1]),
        ] {
            let mut panel = StorePanel {
                selected: true,
                token_supported: true,
                cosmetic_tokens: Some(870),
                ..Default::default()
            };
            crate::store_cosmetic_tokens::request(
                &mut panel,
                store::cosmetic_tokens::BALANCE,
                Vec::new(),
            )
            .ok_or("token balance request")?;
            apply_result(
                &mut panel,
                &ServerMechanicResponse {
                    command_id: 1,
                    server_sequence: 1,
                    status,
                    payload,
                },
            );
            assert!(!panel.pending);
            assert!(panel.feedback.is_some());
            assert_eq!(panel.cosmetic_tokens, None);
            assert!(!super::super::panel_text(&panel).contains("Cosmetic Tokens (this character)"));
        }
        Ok(())
    }

    #[test]
    fn store_hireling_without_identity_requests_server_choice_before_purchase() {
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        for key in ["store:hireling:25438", "store:hireling:25437"] {
            let mut panel = StorePanel {
                selected: true,
                hireling_modal_selected: true,
                purchase_confirmed: true,
                purchase_request_id: id,
                hireling_name: "Morgan".into(),
                catalogue: Some(StoreCataloguePage {
                    catalog_revision: "revision".into(),
                    offers: vec![StoreOffer {
                        offer_key: key.into(),
                        title: "Hireling".into(),
                        price: 120,
                        currency: "TIBIA_COIN".into(),
                    }],
                    next_page_cursor: String::new(),
                    total_coins: 1000,
                    transferable_coins: 0,
                }),
                ..Default::default()
            };
            let command = purchase(&mut panel).unwrap();
            assert_eq!((command.capability, command.command_type), (450, 6196));
            let (_, custom) =
                store::decode_purchase_request_with_hireling(&command.payload).unwrap();
            assert_eq!(custom.and_then(|c| c.hireling_id), None);
            panel.pending = false;
            panel.purchase_confirmed = true;
            assert_eq!(purchase(&mut panel), Some(command));
            let dialog = oteryn_client_runtime::server_modal::Dialog {
                id: 42,
                title: "Choose a Hireling".into(),
                message: "Select a hireling below".into(),
                choices: vec![(1, "Alex".into())],
                buttons: vec![(1, "Select".into()), (2, "Cancel".into())],
                default_button: None,
                cancel_button: Some(2),
                image: None,
            };
            apply_result(
                &mut panel,
                &ServerMechanicResponse {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Accepted,
                    payload: oteryn_client_runtime::server_modal::Reply::Dialog(dialog)
                        .encode()
                        .unwrap(),
                },
            );
            assert!(panel.confirmed_purchase.is_some());
            panel.pending = false;
            panel.purchase_confirmed = true;
            panel.hireling_modal_selected = false;
            assert!(purchase(&mut panel).is_none());
        }
    }
    #[test]
    fn native_hireling_rename_opens_the_name_prompt() -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_client_runtime::server_modal::{Dialog, input};

        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        let mut panel = StorePanel {
            selected: true,
            hireling_modal_selected: true,
            hireling_modal_input_selected: true,
            purchase_confirmed: true,
            purchase_request_id: id,
            catalogue: Some(StoreCataloguePage {
                catalog_revision: "revision".into(),
                offers: vec![StoreOffer {
                    offer_key: "store:hireling:25438".into(),
                    title: "Rename Hireling".into(),
                    price: 120,
                    currency: "TIBIA_COIN".into(),
                }],
                next_page_cursor: String::new(),
                total_coins: 1000,
                transferable_coins: 0,
            }),
            ..Default::default()
        };
        let dialog = Dialog {
            id: 42,
            title: "Rename a Hireling".into(),
            message: "Enter the new name.".into(),
            choices: Vec::new(),
            buttons: vec![(1, "Continue".into()), (2, "Cancel".into())],
            default_button: None,
            cancel_button: Some(2),
            image: None,
        };
        let payload = input::encode_dialog_with_input(
            &dialog,
            Some(&input::DialogInput {
                kind: input::InputKind::Text,
                minimum: 3,
                maximum: 18,
                initial: None,
            }),
        )
        .map_err(|_| "encode name prompt")?;
        let command = purchase(&mut panel);
        // Feed the reply independently so the regression reports both broken halves.
        panel.pending = true;
        panel.pending_action = COMMAND_TYPE_HIRELING_STORE_SELECTION;
        apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        assert_eq!(
            (
                command.as_ref().map(|c| c.command_type),
                panel.hireling_modal_id
            ),
            (Some(COMMAND_TYPE_HIRELING_STORE_SELECTION), Some(dialog.id)),
        );
        let (_, customization) =
            store::decode_purchase_request_with_hireling(&command.ok_or("rename command")?.payload)
                .map_err(|_| "decode rename request")?;
        assert_eq!(customization, None);
        Ok(())
    }

    #[test]
    fn gap_store_hireling_fields_follow_offer_kind() {
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        for (key, expected) in [
            (
                "store:hireling:25440",
                Some((None, Some("Alex".into()), Some(2))),
            ),
            (
                "store:hireling:25438",
                Some((Some(id), Some("Alex".into()), None)),
            ),
            ("store:hireling:25437", Some((Some(id), None, None))),
            ("store:hireling:1001", None),
            ("mount", None),
        ] {
            let mut p = StorePanel {
                selected: true,
                purchase_confirmed: true,
                purchase_request_id: id,
                hireling_name: "Alex".into(),
                hireling_sex: 2,
                hireling_id: Some(id),
                catalogue: Some(StoreCataloguePage {
                    catalog_revision: "server-revision".into(),
                    offers: vec![StoreOffer {
                        offer_key: key.into(),
                        title: "Server title".into(),
                        price: 73,
                        currency: "coins".into(),
                    }],
                    next_page_cursor: String::new(),
                    total_coins: 100,
                    transferable_coins: 0,
                }),
                ..Default::default()
            };
            let c = purchase(&mut p).unwrap();
            let (quote, custom) = store::decode_purchase_request_with_hireling(&c.payload).unwrap();
            assert_eq!(
                (
                    quote.offer_key.as_str(),
                    quote.catalog_revision.as_str(),
                    quote.price,
                    quote.currency.as_str()
                ),
                (key, "server-revision", 73, "coins")
            );
            assert_eq!(custom.map(|c| (c.hireling_id, c.name, c.sex)), expected);
            p.pending = false;
            p.purchase_confirmed = true;
            p.hireling_name = "Changed".into();
            p.catalogue = None;
            assert_eq!(purchase(&mut p).unwrap().payload, c.payload);
        }
        let mut p = StorePanel {
            selected: true,
            purchase_confirmed: true,
            purchase_request_id: id,
            catalogue: Some(StoreCataloguePage {
                catalog_revision: "rev".into(),
                offers: vec![StoreOffer {
                    offer_key: "store:hireling:25438".into(),
                    title: "Rename".into(),
                    price: 25,
                    currency: "coins".into(),
                }],
                next_page_cursor: String::new(),
                total_coins: 0,
                transferable_coins: 0,
            }),
            ..Default::default()
        };
        assert!(purchase(&mut p).is_none());
        assert!(!p.pending);
        assert!(p.confirmed_purchase.is_none());
    }

    #[test]
    fn gap_store_catalogue_follows_cursor_and_resets_category() {
        let mut p = StorePanel {
            selected: true,
            category: "featured".into(),
            ..Default::default()
        };
        catalogue(&mut p).unwrap();
        apply_result(
            &mut p,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: store::encode_catalogue_page(&StoreCataloguePage {
                    catalog_revision: "rev-1".into(),
                    offers: vec![],
                    next_page_cursor: "server-cursor".into(),
                    total_coins: 0,
                    transferable_coins: 0,
                })
                .unwrap(),
            },
        );
        let next = catalogue(&mut p).unwrap();
        assert_eq!(
            store::decode_catalogue_request(&next.payload)
                .unwrap()
                .page_cursor,
            "server-cursor"
        );
        p.pending = false;
        p.category = "houses.hirelings".into();
        let changed = catalogue(&mut p).unwrap();
        assert!(
            store::decode_catalogue_request(&changed.payload)
                .unwrap()
                .page_cursor
                .is_empty()
        );
        assert!(p.catalogue.is_none());
    }

    #[test]
    fn controls_encode_reply_and_refusal() {
        let mut p = StorePanel {
            selected: true,
            category: "featured".into(),
            ..Default::default()
        };
        let c = catalogue(&mut p).unwrap();
        assert_eq!(
            store::decode_catalogue_request(&c.payload)
                .unwrap()
                .category,
            "featured"
        );
        let wire = store::encode_catalogue_page(&StoreCataloguePage {
            catalog_revision: "rev-1".into(),
            offers: vec![StoreOffer {
                offer_key: "mount".into(),
                title: "Mount".into(),
                price: 25,
                currency: "oteryn-coins".into(),
            }],
            next_page_cursor: String::new(),
            total_coins: 50,
            transferable_coins: 10,
        })
        .unwrap();
        apply_result(
            &mut p,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: wire,
            },
        );
        assert_eq!(p.catalogue.as_ref().unwrap().total_coins, 50);
        apply_result(
            &mut p,
            &ServerMechanicResponse {
                command_id: 2,
                status: CommandStatus::Rejected,
                server_sequence: 2,
                payload: vec![],
            },
        );
        assert_eq!(
            p.feedback.as_deref(),
            Some("Could not load the Store catalogue. Try refreshing it.")
        );
    }
}
