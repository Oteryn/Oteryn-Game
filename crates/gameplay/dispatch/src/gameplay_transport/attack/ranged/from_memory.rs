//! A shot without a holder pass (channel memory save design 8.3).
//!
//! The arrow or bolt is a unit of the quiver copy that the weapon was read from, and the Ground
//! under the shot is the copy that monster turns decide from. The shot hits in the turn that
//! rechecked it; its unit is one entry of the list of the Channel, recorded in that same turn.
//!
//! What memory does not hold is read as before, and a unit that the list does not take is paid by
//! its transaction before the shot hits: a throwing weapon, ammunition in the ammunition slot, a
//! shot during a stored command of the shooter, and every shot while the list is off.
use super::*;
use crate::durability::spell_items_abi::DurableInventoryConsumption;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::from_memory::DecidedShot;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn decide_shot_from_memory(
        &self,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        arg3: (ExactActorRef, &SelectedSwing),
        staged: &StagedShot,
        fence: &CurrentCharacterItemFence,
        unit: Option<&DurableInventoryConsumption>,
    ) -> Option<Option<DecidedShot>> {
        self.combat()
            .decide_shot_from_memory(room, content, arg3, staged, fence, unit)
            .await
    }
}
