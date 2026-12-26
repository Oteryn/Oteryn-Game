//! Private per-mechanic command bodies. The connection owns routing order and input gates.

include!(concat!(env!("OUT_DIR"), "/mechanic_routing_modules.rs"));

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::routing::Dispatch;

/// The route a finished receipt read already decided.
pub(super) trait DecidedRoute {
    fn route_if_not_issued(
        self,
        write: &mut crate::gameplay_transport::WriteState,
    ) -> Option<Dispatch>;
}

impl DecidedRoute for crate::gameplay_transport::ReceiptOutcome<Dispatch> {
    fn route_if_not_issued(
        self,
        write: &mut crate::gameplay_transport::WriteState,
    ) -> Option<Dispatch> {
        use crate::gameplay_transport::{ReceiptOutcome, WriteState};
        match self {
            ReceiptOutcome::NotIssued => None,
            ReceiptOutcome::ReceiptReadFailed(error) => {
                Some(Dispatch::Interrupted(WriteState::ReceiptReadFailed(error)))
            }
            ReceiptOutcome::IssuedUnknown(command) => {
                Some(Dispatch::Interrupted(WriteState::IssuedUnknown(command)))
            }
            ReceiptOutcome::Committed(reply) => {
                // Both serve loops carry a saved write state; Channel also keeps
                // the current turn in a task-local scope. A receipt settles both.
                *write = write.observe(WriteState::Committed(()));
                crate::gameplay_transport::record_committed();
                Some(reply)
            }
        }
    }
}
