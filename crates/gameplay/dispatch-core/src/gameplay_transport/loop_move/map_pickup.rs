//! Core part of `gameplay_transport::loop_move::map_pickup`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::map_item_mint::MapItemMintRequest;

/// A ground drop's MINT and move share a transaction. Its exact MINT receipt
/// proves the fate of both, even after the original session has gone away.
#[derive(Debug)]
pub struct UncertainOrigin {
    pub fence: CurrentCharacterItemFence,
    pub mint: MapItemMintRequest,
}
