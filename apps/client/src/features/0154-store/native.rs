//! Native catalogue and confirmed purchase presentation.
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_client_ui::store::{self, StorePanel};

pub(in crate::play) fn purchase(
    panel: &mut StorePanel,
    selection: usize,
    confirmed: bool,
) -> Option<ServerMechanicCommand> {
    store::confirm_purchase(panel, selection, confirmed)
}

// An optional Game identity bypasses the server's owned-Hireling selection modal.
pub(in crate::play) fn customization(
    panel: &mut StorePanel,
    name: &str,
    sex: &str,
    identity: &str,
) {
    panel.hireling_name = name.into();
    panel.hireling_sex = sex.parse().unwrap_or(0);
    let hex: String = identity.chars().filter(|c| *c != '-').collect();
    panel.hireling_id = (hex.len() == 32 && hex.is_ascii())
        .then(|| {
            let mut id = [0; 16];
            for (i, byte) in id.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
            }
            Some(id)
        })
        .flatten();
}

#[cfg(test)]
pub(in crate::play) fn panel_text(panel: &StorePanel) -> String {
    if !panel.selected {
        return tr!("Store unavailable in this session").into();
    }
    if panel.pending {
        return tr!("Pending store action…").into();
    }
    let mut status = if let Some(feedback) = &panel.feedback {
        feedback.clone()
    } else if let Some(result) = &panel.purchase {
        lfmt!("Purchase: {:?}", result.code)
    } else {
        panel.catalogue.as_ref().map_or_else(
            || tr!("Load the server catalogue").into(),
            |page| lfmt!("Balance: {} coins", page.total_coins),
        )
    };
    if let Some(preview) = store::offer_preview(panel) {
        status.push_str("\r\n");
        status.push_str(&preview);
    }
    status
}

#[cfg(test)]
#[path = "native/assets.rs"]
mod assets;
