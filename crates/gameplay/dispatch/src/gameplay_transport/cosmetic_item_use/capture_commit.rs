//! A live capture keeps the runtime unavailable until its quest commit is known.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::cosmetic_item_use::capture_commit::{Capture, CaptureCommitGuard};
