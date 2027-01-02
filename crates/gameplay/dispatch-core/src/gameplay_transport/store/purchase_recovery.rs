//! The state of a foreground purchase while its journal/outbox owns fulfilment.
use crate::durability::store::PurchaseRequest;
use crate::foundation::CommandRef;
use crate::gameplay_transport::command_write::{ReceiptOutcome, ReceiptReadFailure};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::server_modal::store::Completion;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Recovery(pub Arc<Mutex<State>>);

impl Recovery {
    #[cfg(any(test, feature = "test-support"))]
    pub fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn was_issued(&self) -> bool {
        self.0.lock().is_ok_and(|state| state.issued)
    }

    /// Before the first write a busy holder parks the command, and receipt recovery has its
    /// own turns. Between them this connection repeats an unresolved purchase itself.
    pub fn repeats_while_connected(
        &self,
        outcome: &ReceiptOutcome<(CommandStatus, Vec<u8>)>,
    ) -> bool {
        matches!(
            outcome,
            ReceiptOutcome::IssuedUnknown(_)
                | ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::RetainedOwner)
        ) && self
            .0
            .lock()
            .is_ok_and(|state| state.issued && !state.recovering)
    }

    pub fn matches(
        &self,
        command: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        command_type: u32,
        payload: &[u8],
    ) -> bool {
        self.0.lock().is_ok_and(|state| {
            state
                .original
                .as_ref()
                .is_some_and(|(admitted, original, kind, wire)| {
                    *original == command
                        && admitted.item_fence == Some(fence)
                        && *kind == command_type
                        && wire == payload
                })
        })
    }
}

#[derive(Default)]
pub struct State {
    pub journal: Option<PurchaseRequest>,
    /// The request id and exact bytes of a v2 Prey purchase, which has its own journal.
    pub prey_v2: Option<(String, Vec<u8>)>,
    pub platform: bool,
    pub token: bool,
    pub failure: bool,
    pub definitive: bool,
    pub issued: bool,
    pub attempt_value_issued: bool,
    pub pending_noncommit_probe: bool,
    pub owns_command: bool,
    pub original: Option<(AdmittedSession, CommandRef, u32, Vec<u8>)>,
    pub recovering: bool,
    pub delivery_refused: bool,
    /// Platform has accepted the refusal. The refund appears in the coin history.
    pub refusal: Option<wire::StoreRefusalReason>,
    pub restore_conflict: bool,
    pub modal: Option<Completion>,
}
