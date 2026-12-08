//! Gem Atelier v2 (capability 483): the v1 Atelier writer's replies without the gem domain,
//! plus the ordered Gem Vessel slots and Replace Vessel through the durable Wheel writer, and
//! Mod Reshaping through the same Atelier writer.
use super::{AtelierRefusal, AtelierWireReply, project_atelier_board};
use crate::durability::character_atelier::{AtelierDenial, AtelierRefusalReply};
use crate::durability::character_wheel::{WheelPresentationRead, WheelRuleset};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::wheel_allocation::FencedWheelChange;
use oteryn_gameplay_progression::atelier::vessels;
use oteryn_gameplay_progression::wheel::{WheelIneligibility, WheelRefusal};
use oteryn_protocol_oteryn::atelier as v1;
use oteryn_protocol_oteryn::atelier::v2 as wire;
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, MAX_REFUSAL_DETAIL_BYTES,
    RefusalDetail as Reason, append_command_refusal_detail, command_refusal_detail_selected,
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
                        admitted.continuity.selected_capabilities.as_slice(),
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
            None => self.atelier_v1_wire(admitted, v1_kind, v1_payload).await,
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
            // A query has no outcome to reconcile; a change whose reply cannot be built is
            // indeterminate for the client, as on the allocation route.
            None if kind == wire::COMMAND_TYPE_ATELIER_V2_QUERY => {
                AtelierWireReply::RejectedWithDetail(Reason::Unavailable)
            }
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
            )
            .await;
        drop(permit);
        if let (FencedWheelChange::Done(None), Some(actor)) = (&outcome, admitted.runtime_actor) {
            self.refresh_wheel_vitals(actor, admitted.game_session_id)
                .await;
        }
        outcome
    }

    /// Mod Reshaping: only in a temple and with Premium; a refusal writes nothing. The
    /// modifier draw, gold, fragment BURNs and receipt commit in the one Atelier writer.
    async fn reshape(
        &self,
        admitted: AdmittedSession,
        request: &wire::ReshapeRequest,
        choice: bool,
    ) -> AtelierWireReply {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(v1::CAPABILITY_WHEEL_ALLOCATION_V1)
        {
            return AtelierWireReply::Rejected;
        }
        let (Some(expected), Some(actor)) = (admitted.item_fence, admitted.runtime_actor) else {
            return AtelierWireReply::RejectedWithDetail(Reason::AuthorityChanged);
        };
        if expected.game_session_id != admitted.game_session_id
            || expected.connection_generation.get() != admitted.continuity.connection_generation
        {
            return AtelierWireReply::RejectedWithDetail(Reason::AuthorityChanged);
        }
        let in_temple = crate::gameplay_transport::wheel_allocation::removal_permitted(
            self,
            actor,
            admitted.game_session_id,
        )
        .await;
        // The writer checks Premium after receipt lookup. Only the location rule
        // gates fresh resources here, so replay does not need a live board read.
        let refusal = (!in_temple).then_some(Reason::LocationRestricted);
        let request = Some(crate::durability::character_atelier::AtelierRequest {
            occurrence: request.occurrence,
            expected_atelier_revision: request.expected_revision,
            mutation: if choice {
                crate::durability::character_atelier::AtelierMutation::OfferReshape {
                    gem: request.gem,
                    position: request.position,
                }
            } else {
                crate::durability::character_atelier::AtelierMutation::Reshape {
                    gem: request.gem,
                    position: request.position,
                }
            },
            resources: None,
        });
        self.atelier_v1_apply(
            admitted,
            expected,
            v1::COMMAND_TYPE_ATELIER_MUTATE,
            request,
            refusal,
        )
        .await
    }

    async fn resolve_reshape(&self, admitted: AdmittedSession, payload: &[u8]) -> AtelierWireReply {
        use crate::durability::character_atelier::{AtelierMutation, AtelierRequest};
        let Ok(request) = wire::decode_resolve(payload) else {
            return AtelierWireReply::RejectedWithDetail(Reason::InvalidRequest);
        };
        let Some(expected) = admitted.item_fence else {
            return AtelierWireReply::RejectedWithDetail(Reason::AuthorityChanged);
        };
        if expected.game_session_id != admitted.game_session_id
            || expected.connection_generation.get() != admitted.continuity.connection_generation
        {
            return AtelierWireReply::RejectedWithDetail(Reason::AuthorityChanged);
        }
        match self
            .atelier_v1_apply(
                admitted,
                expected,
                wire::COMMAND_TYPE_RESOLVE_RESHAPE,
                Some(AtelierRequest {
                    occurrence: request.offer,
                    expected_atelier_revision: 0,
                    mutation: AtelierMutation::ResolveReshape { take: request.take },
                    resources: None,
                }),
                None,
            )
            .await
        {
            AtelierWireReply::RefusedPayload(mut bytes, reason) => {
                append_command_refusal_detail(
                    &mut bytes,
                    admitted.continuity.selected_capabilities.as_slice(),
                    reason,
                );
                AtelierWireReply::Payload(bytes)
            }
            reply => reply,
        }
    }

    async fn atelier_wheel_read(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Option<crate::durability::character_wheel::WheelPresentationRead> {
        self.root
            .read_wheel_presentation(
                self.character,
                self.holder,
                fence,
                std::sync::Arc::clone(self.wheel_ruleset.as_ref()?),
                self.premium_coordinator?,
            )
            .await
            .ok()
    }

    async fn atelier_v2_reply(
        &self,
        admitted: AdmittedSession,
        reply: v1::AtelierReply,
        refusal: Option<Reason>,
        quotes: bool,
        offer: Option<&wire::ReshapeOffer>,
    ) -> Option<Vec<u8>> {
        let fence = admitted.item_fence?;
        let actor = admitted.runtime_actor?;
        let rules = self.wheel_ruleset.as_ref()?;
        let read = self.atelier_wheel_read(fence).await?;
        let in_temple = crate::gameplay_transport::wheel_allocation::removal_permitted(
            self,
            actor,
            admitted.game_session_id,
        )
        .await;
        let mut bytes = encode_board(
            reply,
            &read,
            rules,
            in_temple,
            refusal.is_some(),
            quotes,
            offer,
        )?;
        if let Some(reason) = refusal {
            append_command_refusal_detail(
                &mut bytes,
                admitted.continuity.selected_capabilities.as_slice(),
                reason,
            );
        }
        (bytes.len() <= wire::MAX_REPLY_BYTES).then_some(bytes)
    }
}

fn board_wire_reply(bytes: Vec<u8>) -> AtelierWireReply {
    if bytes.len() <= wire::MAX_REPLY_BYTES {
        AtelierWireReply::Payload(bytes)
    } else {
        AtelierWireReply::Unavailable
    }
}

fn recorded_atelier_board(mut bytes: Vec<u8>, admitted: AdmittedSession) -> AtelierWireReply {
    // The strict parser distinguishes a real terminal detail from matching
    // bytes inside a board field. Receipts written before capability 744 can
    // lack the field.
    let Ok((_, _, detail)) = wire::decode_board_result(&bytes, false, true) else {
        return AtelierWireReply::Unavailable;
    };
    if detail.is_some()
        && !command_refusal_detail_selected(admitted.continuity.selected_capabilities.as_slice())
    {
        bytes.truncate(bytes.len() - MAX_REFUSAL_DETAIL_BYTES);
    }
    AtelierWireReply::Payload(bytes)
}

pub(super) fn encode_atelier_refusal(
    read: WheelPresentationRead,
    rules: &WheelRuleset,
    in_temple: bool,
    reason: Reason,
) -> Option<AtelierRefusalReply> {
    let reply = project_atelier_board(read.atelier.as_ref(), true, false)?;
    let legacy = v1::encode_reply(&reply).ok()?;
    let mut board = encode_board(reply, &read, rules, in_temple, false, false, None)?;
    // Keep the decision's detail with its immutable board, independent of the
    // connection that first requested it. The v1 receipt remains byte-exact.
    append_command_refusal_detail(
        &mut board,
        &[
            CAPABILITY_REFUSAL_DETAIL_V1,
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
        ],
        reason,
    );
    (board.len() <= wire::MAX_REPLY_BYTES).then_some(AtelierRefusalReply { legacy, board })
}

pub(super) fn encode_vessel_refusal(
    read: WheelPresentationRead,
    rules: &WheelRuleset,
    in_temple: bool,
) -> Option<Vec<u8>> {
    let reply = project_atelier_board(read.atelier.as_ref(), false, true)?;
    encode_board(reply, &read, rules, in_temple, true, false, None)
}

fn encode_board(
    reply: v1::AtelierReply,
    read: &WheelPresentationRead,
    rules: &WheelRuleset,
    in_temple: bool,
    replace_refused: bool,
    quotes: bool,
    offer: Option<&wire::ReshapeOffer>,
) -> Option<Vec<u8>> {
    let open = if read.allocation.current {
        vessels::open_slots_for(
            rules,
            &read.allocation.slots,
            &read.vocation,
            read.level,
            read.promoted,
        )
    } else {
        0
    };
    let slots = if reply.refused && reply.revision == 0 {
        Vec::new()
    } else {
        read.vessels
            .iter()
            .zip(vessels::GEM_VESSEL_SLOT_QUALITIES)
            .enumerate()
            .map(|(slot, (gem, quality))| wire::VesselSlotView {
                quality: quality_code(quality),
                open: slot < open,
                gem: *gem,
            })
            // Capability 483 has a fixed twelve-row envelope. Old clients decode it;
            // current clients hide these permanently locked, unoccupied reserved rows.
            .chain(
                (vessels::GEM_VESSEL_SLOTS..wire::GEM_VESSEL_SLOTS).map(|_| wire::VesselSlotView {
                    quality: 0,
                    open: false,
                    gem: None,
                }),
            )
            .collect()
    };
    let reply = wire::AtelierReply {
        refused: reply.refused || replace_refused,
        revision: reply.revision,
        wheel_revision: read.allocation.wheel_revision,
        in_temple,
        premium: read.premium_permitted,
        gems: reply
            .gems
            .into_iter()
            .map(|gem| wire::GemView {
                slot: read
                    .vessels
                    .iter()
                    .position(|cell| *cell == Some(gem.id))
                    .and_then(|slot| u8::try_from(slot).ok()),
                id: gem.id,
                quality: gem.quality,
                locked: gem.locked,
                modifiers: gem.modifiers,
            })
            .collect(),
        grades: reply.grades,
        quality_quotes: reply
            .quality_quotes
            .into_iter()
            .filter(|_| quotes)
            .map(|quote| wire::QualityQuote {
                quality: quote.quality,
                reveal_gold: quote.reveal_gold,
                fragment_kind: quote.fragment_kind,
                fragment_min: quote.fragment_min,
                fragment_max: quote.fragment_max,
            })
            .collect(),
        grade_quotes: if quotes {
            reply.grade_quotes
        } else {
            Vec::new()
        },
        vessels: slots,
        vessel_nodes: vessels::node_slots(rules, &read.vocation),
        vessel_node_bonus: vessels::GEM_VESSEL_FLAT_DAMAGE_HEALING,
        resistance_capped: resistance_capped(rules, read),
    };
    wire::encode_choice_reply(&reply, offer).ok()
}

/// The cap warning from the same projection the Wheel applies: gems contribute only to a
/// current, eligible Wheel.
fn resistance_capped(
    rules: &oteryn_gameplay_progression::wheel::WheelRuleset,
    read: &crate::durability::character_wheel::WheelPresentationRead,
) -> bool {
    let Some(atelier) = read.atelier.as_ref() else {
        return false;
    };
    if !read.allocation.current
        || oteryn_gameplay_progression::wheel::eligibility(
            rules,
            &read.vocation,
            read.level,
            read.promoted,
            read.premium_permitted,
        )
        .is_err()
    {
        return false;
    }
    let Ok(data) = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded() else {
        return false;
    };
    let Some(mut effects) = oteryn_gameplay_progression::wheel_effects::derive_runtime_effects(
        data.wheel(),
        &read.allocation,
        &read.vocation,
        read.level,
        read.promoted,
        read.premium_permitted,
    ) else {
        return false;
    };
    effects
        .contribute_gems(atelier, &data, &read.allocation)
        .is_some()
        && effects.gem_resistance_over_cap()
}

pub(super) fn atelier_refusal(reason: AtelierDenial) -> Reason {
    match reason {
        AtelierDenial::Exhausted => Reason::Exhausted,
        AtelierDenial::Ineligible(reason) => ineligible(reason),
        AtelierDenial::Uninitialized => Reason::AtelierIneligible,
        AtelierDenial::ContentChanged
        | AtelierDenial::Rule(AtelierRefusal::RulesetMigrationPending) => Reason::ContentChanged,
        AtelierDenial::ResolvePendingChoice => Reason::ResolvePendingChoice,
        AtelierDenial::ChoiceChanged | AtelierDenial::Rule(AtelierRefusal::StaleRevision) => {
            Reason::StaleRevision
        }
        AtelierDenial::InvalidChoice
        | AtelierDenial::Rule(AtelierRefusal::InvalidDraw | AtelierRefusal::NotSocketed) => {
            Reason::InvalidRequest
        }
        AtelierDenial::Rule(AtelierRefusal::NoGem) => Reason::GemUnavailable,
        AtelierDenial::Rule(AtelierRefusal::Locked) => Reason::GemLocked,
        AtelierDenial::Rule(AtelierRefusal::InVessel | AtelierRefusal::AlreadySocketed) => {
            Reason::GemInVessel
        }
        AtelierDenial::Rule(AtelierRefusal::Full) => Reason::AtelierFull,
        AtelierDenial::Rule(AtelierRefusal::MaxGrade) => Reason::MaxGrade,
        AtelierDenial::MaterialsUnavailable
        | AtelierDenial::Rule(AtelierRefusal::InsufficientFragments) => {
            Reason::RequiredItemsUnavailable
        }
        AtelierDenial::InsufficientFunds => Reason::InsufficientFunds,
        AtelierDenial::Rule(AtelierRefusal::InsufficientGold) => Reason::Unavailable,
    }
}

fn ineligible(reason: WheelIneligibility) -> Reason {
    match reason {
        WheelIneligibility::NotPremium => Reason::PremiumRequired,
        _ => Reason::AtelierIneligible,
    }
}

fn wheel_refusal(reason: WheelRefusal) -> Reason {
    match reason {
        WheelRefusal::Exhausted => Reason::Exhausted,
        WheelRefusal::NotEligible(reason) => ineligible(reason),
        WheelRefusal::StaleRevision => Reason::StaleRevision,
        WheelRefusal::RemovalNotAtTemple => Reason::LocationRestricted,
        // The Wheel also uses RulesetNotCurrent for a denied vessel placement.
        WheelRefusal::RulesetNotCurrent
        | WheelRefusal::OverCapacity
        | WheelRefusal::OverPoints
        | WheelRefusal::NotAdjacent
        | WheelRefusal::NoChange => Reason::NotPossible,
    }
}

/// The cap warning from the same projection the Wheel applies: gems contribute only to a
/// current, eligible Wheel.
fn resistance_capped(
    rules: &oteryn_gameplay_progression::wheel::WheelRuleset,
    read: &crate::durability::character_wheel::WheelPresentationRead,
) -> bool {
    let Some(atelier) = read.atelier.as_ref() else {
        return false;
    };
    if !read.allocation.current
        || oteryn_gameplay_progression::wheel::eligibility(
            rules,
            &read.vocation,
            read.level,
            read.promoted,
            read.premium_permitted,
        )
        .is_err()
    {
        return false;
    }
    let Ok(data) = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded() else {
        return false;
    };
    let Some(mut effects) = oteryn_gameplay_progression::wheel_effects::derive_runtime_effects(
        data.wheel(),
        &read.allocation,
        &read.vocation,
        read.level,
        read.promoted,
        read.premium_permitted,
    ) else {
        return false;
    };
    effects
        .contribute_gems(atelier, &data, &read.allocation)
        .is_some()
        && effects.gem_resistance_over_cap()
}

fn quality_code(quality: oteryn_gameplay_progression::atelier::GemQuality) -> u8 {
    match quality {
        oteryn_gameplay_progression::atelier::GemQuality::Lesser => 0,
        oteryn_gameplay_progression::atelier::GemQuality::Regular => 1,
        oteryn_gameplay_progression::atelier::GemQuality::Greater => 2,
    }
}
