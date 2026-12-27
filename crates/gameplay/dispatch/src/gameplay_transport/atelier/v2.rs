//! Gem Atelier v2 (capability 483): the v1 Atelier writer's replies without the gem domain,
//! plus the ordered Gem Vessel slots and Replace Vessel through the durable Wheel writer, and
//! Mod Reshaping through the same Atelier writer.
use super::AtelierWireReply;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::wheel_allocation::FencedWheelChange;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::atelier::v2::{
    atelier_refusal, encode_atelier_refusal, encode_vessel_refusal,
};
use oteryn_gameplay_dispatch_items::gameplay_transport::atelier::v2::{
    board_wire_reply, recorded_atelier_board, wheel_refusal,
};
use oteryn_gameplay_progression::atelier::vessels;
use oteryn_protocol_oteryn::atelier as v1;
use oteryn_protocol_oteryn::atelier::v2 as wire;
use oteryn_protocol_oteryn::refusal_detail::{
    RefusalDetail as Reason, append_command_refusal_detail,
};

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn atelier_v2_wire(
        &self,
        admitted: AdmittedSession,
        kind: u32,
        payload: &[u8],
    ) -> AtelierWireReply {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_GEM_ATELIER_V2)
        {
            return AtelierWireReply::Rejected;
        }
        let choice = admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_GEM_RESHAPE_CHOICE);
        if kind == wire::COMMAND_TYPE_RESOLVE_RESHAPE {
            return if choice {
                self.resolve_reshape(admitted, payload).await
            } else {
                AtelierWireReply::Rejected
            };
        }
        // Lock and paid requests carry the v1 bytes and run through the one Atelier writer.
        let (v1_kind, replace, reshape) = match kind {
            wire::COMMAND_TYPE_ATELIER_V2_QUERY if wire::decode_query(payload).is_ok() => {
                (v1::COMMAND_TYPE_ATELIER_QUERY, None, None)
            }
            wire::COMMAND_TYPE_ATELIER_V2_SET_LOCK if wire::decode_set_lock(payload).is_ok() => {
                (v1::COMMAND_TYPE_ATELIER_SET_LOCK, None, None)
            }
            wire::COMMAND_TYPE_ATELIER_V2_MUTATE if wire::decode_mutate(payload).is_ok() => {
                (v1::COMMAND_TYPE_ATELIER_MUTATE, None, None)
            }
            wire::COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL => {
                let Ok(request) = wire::decode_replace_vessel(payload) else {
                    return AtelierWireReply::RejectedWithDetail(Reason::InvalidRequest);
                };
                (v1::COMMAND_TYPE_ATELIER_QUERY, Some(request), None)
            }
            wire::COMMAND_TYPE_ATELIER_V2_RESHAPE => {
                let Ok(request) = wire::decode_reshape(payload) else {
                    return AtelierWireReply::RejectedWithDetail(Reason::InvalidRequest);
                };
                (v1::COMMAND_TYPE_ATELIER_MUTATE, None, Some(request))
            }
            _ => return AtelierWireReply::RejectedWithDetail(Reason::InvalidRequest),
        };
        let vessel_refusal = match replace {
            None => None,
            Some(request) => match self.replace_vessel(admitted, request).await {
                FencedWheelChange::Done(refusal) => refusal.map(wheel_refusal),
                FencedWheelChange::RecordedRefusal(mut bytes, reason) => {
                    append_command_refusal_detail(
                        &mut bytes,
                        &admitted.continuity.selected_capabilities.to_vec(),
                        wheel_refusal(reason),
                    );
                    return board_wire_reply(bytes);
                }
                FencedWheelChange::Rejected(reason) => {
                    return AtelierWireReply::RejectedWithDetail(reason);
                }
                FencedWheelChange::Unavailable => return AtelierWireReply::Unavailable,
            },
        };
        let v1_payload: &[u8] = if v1_kind == v1::COMMAND_TYPE_ATELIER_QUERY {
            &[]
        } else {
            payload
        };
        let reply = match &reshape {
            Some(request) => self.reshape(admitted, request, choice).await,
            None => {
                self.atelier_v1_wire(
                    admitted,
                    v1_kind,
                    v1_payload,
                    kind == wire::COMMAND_TYPE_ATELIER_V2_QUERY,
                )
                .await
            }
        };
        let (bytes, refusal) = match reply {
            AtelierWireReply::Payload(bytes) => (bytes, vessel_refusal),
            AtelierWireReply::RefusedPayload(bytes, reason) => {
                (bytes, vessel_refusal.or(Some(reason)))
            }
            AtelierWireReply::RecordedRefusal(reply) => {
                return recorded_atelier_board(reply.board, admitted);
            }
            other => return other,
        };
        let Ok(reply) = v1::decode_reply(&bytes) else {
            return AtelierWireReply::Unavailable;
        };
        // Quotes ride on query replies only (contract); a Replace Vessel reply carries none.
        let quotes = kind == wire::COMMAND_TYPE_ATELIER_V2_QUERY;
        let offer = if choice && (quotes || reshape.is_some() && !reply.refused) {
            let Some(fence) = admitted.item_fence else {
                return AtelierWireReply::RejectedWithDetail(Reason::AuthorityChanged);
            };
            match self
                .root
                .read_reshape_offer(self.character, fence.character_id, None)
                .await
            {
                // A paid receipt can outlive its choice. Send only the unresolved
                // offer, and bind mutation replies to their own occurrence.
                Ok(offer) => offer.filter(|offer| {
                    reshape
                        .as_ref()
                        .is_none_or(|request| offer.id == request.occurrence)
                }),
                Err(_) => return AtelierWireReply::Unavailable,
            }
        } else {
            None
        };
        match self
            .atelier_v2_reply(admitted, reply, refusal, quotes, offer.as_ref())
            .await
        {
            Some(bytes) => AtelierWireReply::Payload(bytes),
            // The refresh may already have committed initialization.
            None => AtelierWireReply::Unavailable,
        }
    }

    /// Replace Vessel: one Wheel write that keeps the allocation and changes one slot.
    async fn replace_vessel(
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

    async fn reshape(
        &self,
        admitted: AdmittedSession,
        request: &wire::ReshapeRequest,
        choice: bool,
    ) -> AtelierWireReply {
        self.items().reshape(admitted, request, choice).await
    }

    async fn resolve_reshape(&self, admitted: AdmittedSession, payload: &[u8]) -> AtelierWireReply {
        self.items().resolve_reshape(admitted, payload).await
    }

    async fn atelier_v2_reply(
        &self,
        admitted: AdmittedSession,
        reply: v1::AtelierReply,
        refusal: Option<Reason>,
        quotes: bool,
        offer: Option<&wire::ReshapeOffer>,
    ) -> Option<Vec<u8>> {
        self.items()
            .atelier_v2_reply(admitted, reply, refusal, quotes, offer)
            .await
    }
}
