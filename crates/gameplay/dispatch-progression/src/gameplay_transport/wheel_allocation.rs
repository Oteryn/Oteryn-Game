//! WHEEL-LIVE-1 client allocation boundary.

use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_progression::atelier::vessels as gem_vessels;
use oteryn_gameplay_progression::wheel::WheelRefusal;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::wheel as wire;

#[derive(Debug)]
pub enum WheelAllocationReply {
    Rejected,
    Payload(Vec<u8>),
    Unavailable,
}

/// The outcome of one fenced Wheel write: a rule refusal or a commit is a reply; anything
/// else ends the request without one.
pub enum FencedWheelChange {
    Done(Option<WheelRefusal>),
    RecordedRefusal(Vec<u8>, WheelRefusal),
    Rejected(RefusalDetail),
    Unavailable,
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub async fn wheel_allocation_wire(
        &self,
        admitted: AdmittedSession,
        kind: u32,
        payload: &[u8],
    ) -> WheelAllocationReply {
        let Ok(request) = wire::decode_wheel_request(payload) else {
            return WheelAllocationReply::Rejected;
        };
        if kind != wire::COMMAND_TYPE_WHEEL_ALLOCATION
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_WHEEL_ALLOCATION_V1)
        {
            return WheelAllocationReply::Rejected;
        }
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return WheelAllocationReply::Rejected;
        };
        let Ok(item_fence) = self.wheel_change_gate(admitted, request.action != 0).await else {
            return WheelAllocationReply::Rejected;
        };
        let session = admitted.game_session_id;
        let refused = if request.action != 0 {
            let Ok(occurrence) =
                crate::durability::character_wheel::WheelOccurrence::from_bytes(request.occurrence)
            else {
                return WheelAllocationReply::Rejected;
            };
            let Ok(slots) = crate::durability::character_wheel::WheelSlots::new(request.points)
            else {
                return WheelAllocationReply::Rejected;
            };
            // Capability 148 clients still send four cells. The Wheel writer binds them as
            // sent and, after its receipt lookup, places their gems into the ordered Gem
            // Vessel slots; a vector that cannot be placed is a rule refusal.
            match self
                .host
                .wheel_fenced_change(
                    admitted,
                    item_fence,
                    crate::durability::character_wheel::WheelChangeRequest {
                        occurrence,
                        expected_wheel_revision: request.expected_revision,
                        slots,
                        vessels: request.vessels.map(
                            crate::durability::character_wheel::WheelVesselIntent::LegacyCells,
                        ),
                    },
                    permit,
                )
                .await
            {
                FencedWheelChange::Done(refusal) => refusal.is_some(),
                FencedWheelChange::Rejected(_) => return WheelAllocationReply::Rejected,
                FencedWheelChange::Unavailable | FencedWheelChange::RecordedRefusal(..) => {
                    return WheelAllocationReply::Unavailable;
                }
            }
        } else {
            drop(permit);
            false
        };
        let allocation = self
            .states
            .wheel_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.get(&session).cloned().flatten());
        let Some(allocation) = allocation else {
            // Admission defers this projection when progression or the root is not ready.
            // A query has no outcome to reconcile, so refuse it without ending the stream.
            return if request.action == 0 {
                WheelAllocationReply::Rejected
            } else {
                WheelAllocationReply::Unavailable
            };
        };
        if !refused && let Some(actor) = admitted.runtime_actor {
            self.host.refresh_wheel_vitals(actor, session).await;
        }
        // Old allocation clients receive the exact original reply shape. A vessel-aware
        // save returns the current projection reloaded by the same durable Wheel writer.
        let vessels = if request.vessels.is_some() {
            let Ok(sessions) = self.states.atelier_sessions.lock() else {
                return WheelAllocationReply::Unavailable;
            };
            let vessels: wire::WheelVessels = match sessions.get(&session) {
                Some(Some(state)) => gem_vessels::legacy_cells(&gem_vessels::from_state(state)),
                _ => [None; wire::WHEEL_VESSELS],
            };
            Some(vessels)
        } else {
            None
        };
        wire::encode_wheel_reply(&wire::WheelAllocationReply {
            refused,
            revision: allocation.wheel_revision,
            points: *allocation.slots.points(),
            vessels,
        })
        .map_or(
            WheelAllocationReply::Unavailable,
            WheelAllocationReply::Payload,
        )
    }
}
