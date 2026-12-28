//! Core part of `gameplay_transport::task_board`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod bounty_talisman;
pub mod host;
pub mod soulseals;

use crate::durability::task_board::TaskBoardCatalogue;
use std::sync::Arc;

pub struct CachedCatalogue {
    pub native_digest: [u8; 32],
    pub catalogue: Arc<TaskBoardCatalogue>,
}
