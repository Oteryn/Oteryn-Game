//! Core part of `gameplay_transport::item_use::gourmet`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod pending;

use super::*;
use crate::durability::item_use::gourmet::GourmetUseRequest;
pub use pending::PendingUse;
