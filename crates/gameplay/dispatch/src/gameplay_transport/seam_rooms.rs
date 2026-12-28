//! BUNDLE-GATES-1: the two rooms of the gameplay seam, readable only through their gates.
//!
//! `node/serve.rs` hands the seam no `qualified` room on a bundle World and, as `combat`, the
//! entry room's bundle view (BUNDLE-COMBAT-ENABLE-1, #2025). Both fields are private to this
//! module, so every read of a room is a call of one of the gate-named accessors below: one that
//! returns `combat` is open on a bundle World, one that returns `qualified` is closed there.
//! `bundle_gates_tests.rs` inventories every accessor, its state and its call sites.

pub use oteryn_gameplay_dispatch_core::gameplay_transport::seam_rooms::SeamRooms;
