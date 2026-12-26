//! Core part of `gameplay_transport::item_use::drome_cube`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod gate;

use crate::durability::item_use::ItemUseFlaskPlan;
use crate::durability::item_use::ItemUseKind;
use crate::durability::item_use::ItemUseRequest;
pub use gate::PendingCubeUse;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use sha2::Digest;
