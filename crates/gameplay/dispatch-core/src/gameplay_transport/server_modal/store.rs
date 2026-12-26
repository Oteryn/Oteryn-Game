//! The dialog answer that a Store purchase completes.
use super::owner::Root;
use oteryn_protocol_oteryn::server_modal::Answer;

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
