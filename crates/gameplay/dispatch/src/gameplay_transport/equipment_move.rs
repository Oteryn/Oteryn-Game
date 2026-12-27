//! The equipment moves of `oteryn-gameplay-dispatch-movement`.
use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use super::item_move::{EquipmentMove, EquipmentMoveResult};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
use oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move as package;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move::{
    BEFORE_EQUIPMENT_CUSTODY, BEFORE_POST_EQUIP_REFRESH, EQUIPMENT_ACK_LOSS,
    EQUIPMENT_PUBLICATION_BUSY, EQUIPMENT_RECEIPT_BUSY, HouseEquipmentFault,
    fail_post_equip_refresh_once,
};
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move::{
    durable_move, equipment_view, observe_character_equipment, observe_house_character_equipment,
    read_current_equipment, read_house_clock_equipment,
};
use oteryn_gameplay_dispatch_movement::gameplay_transport::equipment_move::{
    read_house_equipment_for, require_pinned_equipment,
};

#[path = "equipment_effects_owner.rs"]
pub(super) mod equipment_effects_owner;

pub(super) async fn committed_equipment_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
) -> super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
    package::committed_equipment_move(&owner.movement(), actor, command).await
}

pub(super) async fn probe_equipment_move_receipt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
) -> Result<
    super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>,
    super::HolderBusy,
> {
    package::probe_equipment_move_receipt(&owner.movement(), actor, command).await
}

pub(super) async fn move_equipment(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    request: EquipmentMove,
) -> EquipmentMoveResult {
    package::move_equipment(&owner.movement(), actor, command, request).await
}

pub(super) async fn move_hotkey_equipment(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    request: EquipmentMove,
) -> EquipmentMoveResult {
    package::move_hotkey_equipment(&owner.movement(), actor, command, request).await
}

pub(super) async fn move_hotkey_carried(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    definition: crate::durability::item_mint::TypedDefinitionRef,
    slot: u8,
    upgrade_tier: Option<u8>,
) -> EquipmentMoveResult {
    package::move_hotkey_carried(
        &owner.movement(),
        actor,
        command,
        definition,
        slot,
        upgrade_tier,
    )
    .await
}
