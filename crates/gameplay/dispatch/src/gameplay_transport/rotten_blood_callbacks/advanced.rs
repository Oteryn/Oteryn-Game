//! The durable half of the Vemiath/Chagorz/Bakragore callbacks: the portal Items, the footprints, the
//! teleport step and the first think of Bakragore.
use super::*;
use oteryn_gameplay_encounters::bosses::rotten_blood::{
    bakragore_think as bak, chagorz_think as chag, vemiath_think as vem,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::center;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::DueKind;

pub(super) mod bak_preparation;
mod footprints;
mod massive;
mod portals;
pub(super) mod step;
