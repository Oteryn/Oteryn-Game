//! The detached timer read and the settlement of a copied Aspect death.
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::megalomania::phases::Capture;
use oteryn_gameplay_dispatch_monsters::gameplay_transport::soul_war_callbacks::megalomania::phases::{HOME, NAME, PreparedPhaseTimer, PreparedTimer, consume_aspect, publish_timer};

mod death;
mod timer;
pub(in crate::gameplay_transport) use death::{CopiedDeath, CopiedDeathSettlement};
