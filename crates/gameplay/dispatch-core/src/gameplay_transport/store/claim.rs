//! The retrieval that a Store claim command retains.

/// The original command owns this exact retrieval, including after control loss.
#[derive(Clone)]
pub struct Recovery {
    pub item: [u8; 16],
    pub delivery: [u8; 16],
    pub operation: [u8; 16],
    pub fulfilment: String,
    pub source_only: bool,
}
