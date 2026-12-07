//! Game-side evidence for the paid World transfer reservation.
pub const WORLD_TRANSFER_COMMAND: &str = "TransferCharacterWorld";

#[derive(Debug, PartialEq, Eq)]
pub enum WorldTransferReceiptEvidence {
    /// Input could not identify an eligible reconciliation read.
    NotIssued,
    /// The authority or its stored evidence could not be verified.
    ReadFailed,
    /// The original move might have been issued. Keep the reservation held.
    IssuedUnknown,
    /// The requested binding contradicts the authoritative operation.
    Conflict,
    /// The original committed receipt in the current recovery generation.
    Committed(Vec<u8>),
    /// The original current-generation receipt that irrevocably decided no effect.
    Rejected {
        receipt: Vec<u8>,
        result_code: String,
    },
}
