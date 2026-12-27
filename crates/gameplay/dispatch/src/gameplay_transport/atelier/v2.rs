//! Gem Atelier v2 (capability 483): the v1 Atelier writer's replies without the gem domain,
//! plus the ordered Gem Vessel slots and Replace Vessel through the durable Wheel writer, and
//! Mod Reshaping through the same Atelier writer.
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::wheel_allocation::FencedWheelChange;
use oteryn_protocol_oteryn::atelier::v2 as wire;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail as Reason;

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    /// Replace Vessel: one Wheel write that keeps the allocation and changes one slot.
    pub(in crate::gameplay_transport) async fn replace_vessel(
        &self,
        admitted: AdmittedSession,
        request: wire::ReplaceVesselRequest,
    ) -> FencedWheelChange {
        let Ok(occurrence) =
            crate::durability::character_wheel::WheelOccurrence::from_bytes(request.occurrence)
        else {
            return FencedWheelChange::Rejected(Reason::InvalidRequest);
        };
        let permit = match self.queued_spell_lane().await {
            Ok(permit) => permit,
            Err(error) if error.is_holder_unavailable() => {
                return FencedWheelChange::Rejected(Reason::Busy);
            }
            Err(_) => return FencedWheelChange::Rejected(Reason::Unavailable),
        };
        let item_fence = match self.wheel_change_gate(admitted, true).await {
            Ok(fence) => fence,
            Err(reason) => return FencedWheelChange::Rejected(reason),
        };
        // The wire still decodes retired slots for receipt replay. The Wheel writer binds
        // the request as sent and checks the current slot range only for a fresh placement.
        let outcome = self
            .wheel_fenced_change(
                admitted,
                item_fence,
                crate::durability::character_wheel::WheelChangeRequest {
                    occurrence,
                    expected_wheel_revision: request.expected_wheel_revision,
                    slots: crate::durability::character_wheel::WheelSlots::ZERO,
                    vessels: Some(
                        crate::durability::character_wheel::WheelVesselIntent::Place {
                            slot: request.slot,
                            gem: request.gem,
                        },
                    ),
                },
                permit,
            )
            .await;
        if let (FencedWheelChange::Done(None), Some(actor)) = (&outcome, admitted.runtime_actor) {
            self.refresh_wheel_vitals(actor, admitted.game_session_id)
                .await;
        }
        outcome
    }
}
