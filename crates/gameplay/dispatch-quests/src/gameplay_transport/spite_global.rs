//! The registered source GlobalEvent belongs to the actual scope owner, not a
//! boss or a Player. Deadlines use its monotonic execution clock, never SQL UTC.

pub use oteryn_gameplay_dispatch_core::gameplay_transport::spite_global::source_cutoff;
