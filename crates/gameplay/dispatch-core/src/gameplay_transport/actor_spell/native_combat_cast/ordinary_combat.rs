//! Core part of `gameplay_transport::actor_spell::native_combat_cast::ordinary_combat`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::spell::executable_catalog::DefinitionRef;

#[derive(Debug, Clone)]
pub struct OrdinaryItemCreation {
    pub position: TilePosition,
    pub item: DefinitionRef,
}
