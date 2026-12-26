//! Core part of `gameplay_transport::wire_position`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::NativeEntryMovementCells;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::foundation::ChannelContentPin;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

#[derive(Clone, Copy)]
pub struct WirePositionFrame {
    signed_floor: bool,
}

impl WirePositionFrame {
    pub fn from_pin(
        room: Option<&QualifiedNativeEntryRoom>,
        cells: &NativeEntryMovementCells,
        pin: &ChannelContentPin,
        map: [u8; 32],
    ) -> Option<Self> {
        let bundle = matches!(cells.index(), NativeMovementCollisionIndex::Bundle(_));
        let native_source_bundle =
            bundle && room.is_some_and(|r| r.pinned_activity_source_room().is_some());
        if native_source_bundle {
            let room = room?;
            if cells.scope() != room.movement_cells().scope()
                || cells.index() != room.movement_cells().index()
                || pin.world_id() != room.movement_cells().scope().world_id
                || pin.server_artifact_digest() != room.compiled().server_digest()
                || pin.client_artifact_digest() != room.compiled().client_digest()
                || pin.frame_binding_digest() != room.frame_binding().digest()
                || map != room.map_revision_digest()
            {
                return None;
            }
        }
        // The bundle collision owner uses Global z. The qualified legacy frame
        // or the runtime's pinned start identifies the signed source convention.
        let signed_floor = match cells.index() {
            NativeMovementCollisionIndex::Bundle(_) => false,
            NativeMovementCollisionIndex::Source(index) => index.entry_start().floor < 0,
            NativeMovementCollisionIndex::Entry(_) => pin.entry_start().floor < 0,
        };
        Some(Self { signed_floor })
    }
    pub fn project(self, physical: MovementLocalPosition) -> Option<ActorPosition> {
        let floor = if self.signed_floor {
            crate::movement::interest::tibia_floor(physical.floor)?
        } else {
            (0..=15)
                .contains(&physical.floor)
                .then_some(physical.floor)?
        };
        Some(ActorPosition {
            x: physical.x,
            y: physical.y,
            floor,
        })
    }
    /// Coordinate DATA only; callers retain the original wire command and
    /// still apply every existing actor, map, cost and gameplay gate.
    pub fn unproject(self, wire: ActorPosition) -> Option<MovementLocalPosition> {
        if !(0..=15).contains(&wire.floor) {
            return None;
        }
        Some(MovementLocalPosition {
            x: wire.x,
            y: wire.y,
            floor: if self.signed_floor {
                -wire.floor
            } else {
                wire.floor
            },
        })
    }
}

impl super::AdmissionOwners<'_, '_, '_> {
    pub fn wire_position_frame(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
    ) -> Option<WirePositionFrame> {
        WirePositionFrame::from_pin(
            self.effective_rooms().gate_wire_position(),
            self.effective_movement_cells(),
            runtime.content_pin(),
            runtime.content_pin().map_revision_digest(),
        )
    }
}
