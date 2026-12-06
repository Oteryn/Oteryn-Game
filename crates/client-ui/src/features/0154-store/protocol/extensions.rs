//! Solicited Store Home projections and Character Name Change syntax validation.
use super::{NameInputStatus, StorePage, StorePanel};
use oteryn_client_runtime::{
    cui3::store::{self, browse},
    server_mechanic::{CommandStatus, ServerMechanicCommand, ServerMechanicResponse},
};

pub fn home(panel: &mut StorePanel) -> Option<[ServerMechanicCommand; 2]> {
    if !panel.home_supported || panel.confirmed_purchase.is_some() {
        return None;
    }
    let recent = super::browser::browse_eager(panel, "featured", "", 0, true)?;
    panel.page = StorePage::Catalogue;
    panel.browse_on_open = false;
    panel.home_banners = None;
    panel.home_banners_pending = true;
    Some([
        recent,
        ServerMechanicCommand {
            capability: browse::CAPABILITY_HOME_V1,
            command_type: browse::COMMAND_TYPE_BANNERS,
            payload: Vec::new(),
        },
    ])
}

/// Identify the personal rename by its stable Store offer key.
pub fn is_name_change(panel: &StorePanel) -> bool {
    panel.name_input_supported
        && panel
            .catalogue
            .as_ref()
            .and_then(|quote| quote.offers.get(panel.selected_offer))
            .is_some_and(|offer| offer.offer_key == store::CHARACTER_NAME_CHANGE_OFFER)
}

pub fn name_input(panel: &mut StorePanel, name: &str) -> Option<ServerMechanicCommand> {
    if !panel.open
        || !panel.name_input_supported
        || panel.pending
        || panel.confirmed_purchase.is_some()
    {
        return None;
    }
    let payload = name.as_bytes();
    if store::decode_name_input(payload).is_err() {
        panel.name_input = Some((name.into(), NameInputStatus::TooLong));
        return None;
    }
    let command = super::request(
        panel,
        ServerMechanicCommand {
            capability: store::CAPABILITY_NAME_INPUT_V1,
            command_type: store::COMMAND_TYPE_NAME_INPUT,
            payload: payload.to_vec(),
        },
    )?;
    panel.name_input = Some((name.into(), NameInputStatus::Checking));
    Some(command)
}

pub(super) fn apply(panel: &mut StorePanel, result: &ServerMechanicResponse) -> bool {
    match panel.pending_action {
        browse::COMMAND_TYPE_RECENT => {
            super::browser::apply_browse(panel, result);
            if panel.home_banners_pending {
                panel.pending = true;
                panel.pending_action = browse::COMMAND_TYPE_BANNERS;
            }
        }
        browse::COMMAND_TYPE_BANNERS => {
            panel.pending = false;
            panel.home_banners_pending = false;
            let banners = match result.status {
                CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
                    browse::Banners::decode(&result.payload)
                        .map_err(|_| "Invalid Store banners reply")
                }
                CommandStatus::Rejected => Err("The server refused the Store banners request"),
                CommandStatus::DuplicateOutcomeExpired => {
                    Err("The Store banners reply expired. Reopen Store Home to try again.")
                }
            };
            match banners {
                Ok(banners) => panel.home_banners = Some(banners),
                Err(message) => {
                    panel.home_banners = None;
                    let feedback = panel.feedback.get_or_insert_default();
                    if !feedback.is_empty() {
                        feedback.push('\n');
                    }
                    feedback.push_str(message);
                }
            }
        }
        store::COMMAND_TYPE_NAME_INPUT => {
            panel.pending = false;
            if let Some((_, status)) = &mut panel.name_input {
                *status = if accepted(result) {
                    match store::decode_name_input_result(&result.payload) {
                        Ok(true) => NameInputStatus::Valid,
                        Ok(false) => NameInputStatus::Invalid,
                        Err(_) => NameInputStatus::Unavailable,
                    }
                } else {
                    NameInputStatus::Unavailable
                };
            }
        }
        _ => return false,
    }
    true
}

fn accepted(result: &ServerMechanicResponse) -> bool {
    matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
}
