pub use oteryn_gameplay_dispatch_core::capabilities::*;
#[cfg(test)]
pub use oteryn_protocol_oteryn::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT;
#[cfg(test)]
use oteryn_protocol_oteryn::capability_tables::{GATED, SUPERSEDED};

#[cfg(test)]
#[path = "capabilities_tests.rs"]
mod tests;

#[cfg(test)]
pub(super) use tests::{RUNE_USE_OFFERED, command as test_command};
