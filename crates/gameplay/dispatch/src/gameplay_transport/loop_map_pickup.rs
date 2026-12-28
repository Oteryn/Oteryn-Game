//! The map pickups of `oteryn-gameplay-dispatch-movement`.
use super::*;
use crate::durability::map_item_mint::MapItemMintRequest;
use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::map_pickup as package;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::map_pickup::prepare_map_item_mint;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::map_pickup::{AFTER_MAP_MINT, EXPIRE_MAP_PICKUP_AFTER_MINT, MAP_MINT_ACK_LOST, MAP_MINT_RECEIPT_BUSY, MAP_MINT_ROLLBACK, STEP_DOOR_ITEM_MOVED};

pub(in crate::gameplay_transport) async fn reconcile_ground_origins(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    scope: crate::foundation::RuntimeScopeRefV1,
    bundle_digest: [u8; 32],
) -> Result<Option<()>, super::super::HolderBusy> {
    package::reconcile_ground_origins(&owner.movement(), scope, bundle_digest).await
}

pub(in crate::gameplay_transport) async fn recover_mint_origin(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    mint: &MapItemMintRequest,
) -> Option<()> {
    package::recover_mint_origin(&owner.movement(), fence, mint).await
}
