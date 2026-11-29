use super::{StorePanel, apply_result};
use oteryn_client_runtime::cui3::store::{
    COMMAND_TYPE_STORE_PURCHASE, StorePurchaseCode, StorePurchaseResult,
};
use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
struct PaidConfirmation {
    request: Vec<u8>,
    result: StorePurchaseResult,
}

/// Paid confirmations live for the client lifetime, scoped to admitted Characters.
#[derive(Debug, Clone, Default)]
pub struct StoreReentry(Arc<Mutex<BTreeMap<[u8; 16], PaidConfirmation>>>);

#[derive(Debug, Clone)]
pub struct StoreRecovery {
    reentry: StoreReentry,
    character: [u8; 16],
}

impl StoreReentry {
    pub fn character(&self, character: [u8; 16]) -> StoreRecovery {
        StoreRecovery {
            reentry: self.clone(),
            character,
        }
    }
}

impl StoreRecovery {
    pub fn restore(&self, panel: &mut StorePanel) {
        if panel.selected
            && panel.confirmed_purchase.is_none()
            && let Ok(confirmations) = self.reentry.0.lock()
            && let Some(paid) = confirmations.get(&self.character)
        {
            panel.confirmed_purchase = Some(paid.request.clone());
            panel.purchase = Some(paid.result.clone());
        }
    }

    pub fn apply(&self, panel: &mut StorePanel, response: &ServerMechanicResponse) {
        let request = (panel.pending_action == COMMAND_TYPE_STORE_PURCHASE)
            .then(|| panel.confirmed_purchase.clone())
            .flatten();
        apply_result(panel, response);
        let (Some(request), Some(result), Ok(mut confirmations)) =
            (request, &panel.purchase, self.reentry.0.lock())
        else {
            return;
        };
        if panel.feedback.is_some() {
            return;
        }
        if result.code == StorePurchaseCode::Pending
            && result.order_id.is_some()
            && result.operation_id.is_some()
        {
            confirmations.insert(
                self.character,
                PaidConfirmation {
                    request,
                    result: result.clone(),
                },
            );
        } else if confirmations
            .get(&self.character)
            .is_some_and(|paid| paid.request == request)
        {
            confirmations.remove(&self.character);
        }
    }
}
