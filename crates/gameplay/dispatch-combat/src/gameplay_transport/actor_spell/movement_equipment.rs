//! The worn equipment of `oteryn-gameplay-dispatch-movement` and its speed term.

use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::MovementEquipmentSnapshot;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::{
    WornEquipmentSpeed, speed_term_with_imbuements,
};

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub fn equipment_delta(
        &self,
        read: &MovementEquipmentSnapshot,
        source: &NativeGameplayState,
    ) -> Option<WornEquipmentSpeed> {
        speed_term_with_imbuements(
            read.equipment(),
            source,
            read.imbuements(),
            self.host
                .imbuement_availability(Some(read.fence().game_session_id)),
        )
    }
}
