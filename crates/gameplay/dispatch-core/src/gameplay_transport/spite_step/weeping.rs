//! Core part of `gameplay_transport::spite_step::weeping`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::creature_source_items::SourceGroundStep;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_entities::CompanionSnapshot;

#[derive(Debug, Clone)]
pub struct PendingWeeping {
    pub input: SourceGroundStep,
    pub before: Arc<PlayerSpellState>,
    pub after: Arc<PlayerSpellState>,
    pub boss: Option<(CompanionSnapshot, u32)>,
    pub heal: bool,
}
