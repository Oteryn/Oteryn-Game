//! Named Forge controls with borrowed callbacks and verified item previews.
#[cfg(any(test, feature = "test-support"))]
#[path = "legacy_native.rs"]
mod legacy;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) use legacy::*;

#[cfg(any(test, feature = "test-support"))]
#[path = "lifecycle.rs"]
mod lifecycle;

#[cfg(any(test, feature = "test-support"))]
#[path = "preview_grid.rs"]
mod preview_grid;
