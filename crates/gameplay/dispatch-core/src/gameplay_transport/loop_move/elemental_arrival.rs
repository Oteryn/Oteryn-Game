//! Core part of `gameplay_transport::loop_move::elemental_arrival`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::item_loop_move::LoopMoveRequest;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_transfer::ItemDefinitionFacts;
use crate::durability::spell_items_abi::QualifiedItemDefinition;
use crate::foundation::CommandRef;
use oteryn_gameplay_quests::quest::elemental_spheres;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

pub fn corpse_facts(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<ItemDefinitionFacts> {
    if !elemental_spheres::rules()
        .iter()
        .any(|r| r.corpse == definition.production_key)
    {
        return None;
    }
    let q = QualifiedItemDefinition::from_native_policy(
        native.item_policy(&definition.production_key, &definition.revision_ref)?,
    )
    .ok()?;
    (q.materializable
        && q.movable
        && q.ground_destination
        && !q.inventory_destination
        && q.stack_maximum == 1)
        .then_some(ItemDefinitionFacts {
            definition: definition.clone(),
            weight: None,
            stack: crate::durability::item_transfer::ItemStackClass::NonStackable,
            container_capacity: q.container_capacity.map(u32::from),
            container_slot_equip_pattern: false,
        })
}

pub struct PendingElementalArrival {
    pub command: CommandRef,
    pub fence: CurrentCharacterItemFence,
    pub request: LoopMoveRequest,
    pub destination: WorldTilePosition,
    pub _reservation: crate::map::facts::ElementalArrivalReservation,
}

impl std::fmt::Debug for PendingElementalArrival {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingElementalArrival")
            .field("command", &self.command)
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}
