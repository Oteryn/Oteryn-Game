//! Core part of `gameplay_transport::hireling`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod pending;

use super::npc_command::host::UseCommand;
use crate::durability::house_hireling::HirelingLampInput;
use crate::durability::house_hireling::HirelingLampPlacement;
use crate::foundation::ExactActorRef;
pub use pending::PendingLampUse;
