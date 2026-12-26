//! Server modal values that outlive their connection.
pub mod owner;
pub mod rules;
pub mod store;
pub use owner::ModalHub;

/// An uncertain rule commit must not become a refusal or a successful answer.
pub enum ServerModalOutcome {
    Reply(Vec<u8>),
    LoggedOut(Vec<u8>),
    Unavailable,
    Receipt(super::ReceiptOutcome<(oteryn_protocol_oteryn::CommandStatus, Vec<u8>)>),
}
