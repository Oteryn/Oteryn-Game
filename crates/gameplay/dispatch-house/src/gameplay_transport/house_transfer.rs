//! Same-node House transfers on the composed owner and the existing native carrier.

pub mod admission;
pub mod movement;

use crate::durability::house_transfer::HouseEntranceDoor;
use crate::foundation::LocalPosition;
use crate::gameplay_transport::house_query::host::{HouseHost, HouseOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, SessionContinuity,
};

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct RecoveredHouseTestBarrier {
    pub lose_commit_ack: bool,
    pub deciding: tokio::sync::Notify,
    pub decide: tokio::sync::Notify,
    pub committed: tokio::sync::Notify,
    pub read_current: tokio::sync::Notify,
    pub installing: tokio::sync::Notify,
    pub install: tokio::sync::Notify,
    pub collision_busy: tokio::sync::Notify,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static RECOVERED_HOUSE_TEST_BARRIER: std::sync::Arc<RecoveredHouseTestBarrier>;
}

/// Transport-visible result of the handoff after the source checks.
pub type TransferResult =
    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome<(
        Option<AdmittedSession>,
        Vec<u8>,
    )>;

#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct HouseCheckoutBarrier {
    pub ready: tokio::sync::Notify,
    pub attempt: tokio::sync::Notify,
    pub busy: tokio::sync::Notify,
    pub publication: Option<(tokio::sync::Notify, tokio::sync::Notify)>,
}

#[cfg(any(test, feature = "test-support"))]
pub struct HouseTransferLostResponses {
    pub commit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub source_read: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HOUSE_TRANSFER_LOST_RESPONSES: HouseTransferLostResponses;
    pub static HOUSE_CHECKOUT_BARRIER: std::sync::Arc<HouseCheckoutBarrier>;
    pub static HOUSE_CLOCK_BARRIER: std::sync::Arc<HouseCheckoutBarrier>;
    pub static HOUSE_TRANSFER_COMMIT_UNKNOWN: std::cell::Cell<bool>;
}

/// A new command stream does not make the same physical player active again
/// or replay its already delivered server messages.
pub fn handoff_continuity(
    previous: SessionContinuity,
    selected_capabilities: SelectedCapabilities,
    connection_generation: u64,
) -> SessionContinuity {
    SessionContinuity {
        gameplay_idle: previous.gameplay_idle,
        server_message_revision: previous.server_message_revision,
        server_motd_sent: previous.server_motd_sent,
        selected_capabilities,
        connection_generation,
        house_input_pending: Some(true),
        ..SessionContinuity::FRESH
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub fn house_door_destination(
        &self,
        house: &str,
        origin: crate::foundation::MovementLocalPosition,
    ) -> Option<(LocalPosition, HouseEntranceDoor)> {
        if self.bundle_map().is_some() {
            let entry = crate::gameplay_transport::house_query::entrance(house)?;
            if (origin.x, origin.y, origin.floor) != (entry.x, entry.y, entry.floor) {
                return None;
            }
        }
        for (dx, dy) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            let position = LocalPosition {
                x: origin.x.checked_add(dx)?,
                y: origin.y.checked_add(dy)?,
                floor: origin.floor,
            };
            if let Some(map) = self.bundle_map() {
                let (Ok(x), Ok(y), Ok(floor)) = (
                    u16::try_from(position.x),
                    u16::try_from(position.y),
                    i8::try_from(position.floor),
                ) else {
                    continue;
                };
                let tile = crate::map::overlay::TilePos {
                    x,
                    y,
                    floor: floor.checked_neg()?,
                };
                let house = crate::gameplay_transport::house_query::source_house_id(house)?;
                if map
                    .facts
                    .house_threshold_walkable(map.overlay.base(), tile, house)
                {
                    let entrance = if map.facts.house_door_is_authored_open(tile, house) {
                        HouseEntranceDoor::AuthoredOpen
                    } else {
                        HouseEntranceDoor::RequiresAcl(tile.floor)
                    };
                    return Some((position, entrance));
                }
            } else {
                let cell = crate::content::LogicalCell {
                    x: position.x,
                    y: position.y,
                    z: i32::from(position.floor),
                };
                let Some(placement) = self
                    .movement_cells()
                    .house_tiles()
                    .house_at(self.movement_cells().scope(), cell)
                    .ok()?
                else {
                    continue;
                };
                let entry = placement.entry();
                if placement.house().key == house
                    && placement.door_at(cell).is_some()
                    && (entry.x, entry.y, entry.z) == (origin.x, origin.y, i32::from(origin.floor))
                {
                    return Some((
                        position,
                        HouseEntranceDoor::RequiresAcl(i8::try_from(position.floor).ok()?),
                    ));
                }
            }
        }
        None
    }
}
