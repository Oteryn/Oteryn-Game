//! The worn equipment of `oteryn-gameplay-dispatch-movement` and its speed term.
use super::super::ComposedFreshAdmission;
use super::super::equipment_move::equipment_effects_owner::{
    WornEquipmentSpeed, speed_term_with_imbuements,
};
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::MovementEquipmentSnapshot;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_movement::gameplay_transport::movement_equipment::MovementEquipmentRead;
use std::sync::Arc;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn equipment_delta(
        &self,
        read: &MovementEquipmentSnapshot,
        source: &NativeGameplayState,
    ) -> Option<WornEquipmentSpeed> {
        speed_term_with_imbuements(
            read.equipment(),
            source,
            read.imbuements(),
            self.imbuement_availability(Some(read.fence().game_session_id)),
        )
    }

    pub(in crate::gameplay_transport) async fn worn_copy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Arc<MovementEquipmentSnapshot>> {
        self.movement().worn_copy(actor, session).await
    }

    pub(in crate::gameplay_transport) async fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<crate::durability::character_equipment::EquipmentSnapshot> {
        self.movement().worn_equipment(actor, session).await
    }

    pub(in crate::gameplay_transport) async fn read_movement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<MovementEquipmentRead> {
        self.movement()
            .read_movement_equipment(actor, session)
            .await
    }

    pub(in crate::gameplay_transport) async fn observe_movement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<MovementEquipmentRead> {
        self.movement()
            .observe_movement_equipment(actor, session)
            .await
    }
}
