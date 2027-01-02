//! The dialog answer that a Store purchase completes.
use super::owner::Root;
use oteryn_protocol_oteryn::server_modal::Answer;
use oteryn_protocol_oteryn::server_modal::Dialog;
use oteryn_protocol_oteryn::store::StoreHirelingCustomization;
use oteryn_protocol_oteryn::store::StorePurchaseRequest;

/// The selected identity and answer survive connection teardown for receipt recovery.
#[derive(Clone)]
pub struct Completion {
    pub purchase: Vec<u8>,
    pub root: Root,
    pub answer: Answer,
    pub reply: Vec<u8>,
    pub paid_awaiting_delivery: bool,
    pub refusal_reason: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Selection {
    pub request: StorePurchaseRequest,
    pub customization: Option<StoreHirelingCustomization>,
    pub identities: Vec<[u8; 16]>,
    // The hub compares selections before replaying an existing descriptor.
    pub select_button: u8,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RenamePrompt {
    pub selector: Dialog,
    pub selection: Selection,
}

impl Selection {
    pub(super) fn same_request(&self, other: &Self) -> bool {
        self.request == other.request
            && self.customization == other.customization
            && self.select_button == other.select_button
    }
}

impl RenamePrompt {
    pub(super) fn same_request(&self, other: &Self) -> bool {
        self.selection.same_request(&other.selection)
    }
}
