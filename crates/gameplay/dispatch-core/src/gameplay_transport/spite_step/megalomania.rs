//! Core part of `gameplay_transport::spite_step::megalomania`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::creature_source_items::SourceGroundStep;
use crate::spell::cast::PlayerSpellState;

#[derive(Debug, Clone)]
pub struct PendingMegalomania {
    pub input: SourceGroundStep,
    pub before: Arc<PlayerSpellState>,
    pub after: Arc<PlayerSpellState>,
    pub reset_message: bool,
}
