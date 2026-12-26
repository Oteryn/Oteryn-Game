//! WHEEL-LIVE-1 client allocation boundary.
use super::task_board::host::{AdmittedSession, ComposedFreshAdmission};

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
pub(super) enum FencedWheelChange {
    Done(Option<WheelRefusal>),
    RecordedRefusal(Vec<u8>, WheelRefusal),
    Rejected(RefusalDetail),
    Unavailable,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The admitted Character's current item fence when the actor may use the Wheel now: the
    /// session generation, runtime binding, lease and (for a change) the spell lane and vitals.
    pub(super) async fn wheel_change_gate(
        &self,
        admitted: AdmittedSession,
        change: bool,
    ) -> Result<crate::durability::item_transfer::CurrentCharacterItemFence, RefusalDetail> {
        let item_fence = admitted.item_fence.ok_or(RefusalDetail::AuthorityChanged)?;
        let actor = admitted
            .runtime_actor
            .ok_or(RefusalDetail::AuthorityChanged)?;
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if item_fence.game_session_id != admitted.game_session_id
            || item_fence.connection_generation.get() != admitted.continuity.connection_generation
            || admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || item_fence.runtime_scope != binding.runtime_scope()
            || item_fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !runtime
                .bound_attacker_lease(actor, admitted.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == item_fence.character_id.as_bytes()
                        && lease.generation() == item_fence.character_lease_generation
                })
        {
            return Err(RefusalDetail::AuthorityChanged);
        }
        let states = self.states.spell_states.lock().await;
        if change {
            if runtime.assert_actor_spell_unreserved(actor).is_err()
                || states.has_pending_spell_commit(actor, admitted.game_session_id)
            {
                return Err(RefusalDetail::Busy);
            }
            if states
                .get(&runtime, actor, admitted.game_session_id)
                .is_none_or(|state| state.health == 0)
            {
                return Err(RefusalDetail::AuthorityChanged);
            }
        }
        Ok(item_fence)
    }

    /// Commits one Wheel change through the durable Wheel writer under the gate's fence.
    pub(super) async fn wheel_fenced_change(
        &self,
        admitted: AdmittedSession,
        item_fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        request: crate::durability::character_wheel::WheelChangeRequest,
        permit: crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> FencedWheelChange {
        use crate::durability::character_progression::CharacterProgressionError as Error;
        use crate::durability::character_wheel::WheelCommitOutcome;
        let Some(actor) = admitted.runtime_actor else {
            return FencedWheelChange::Rejected(RefusalDetail::AuthorityChanged);
        };
        // Oteryn owner decision (2026-11-05), diverging from Crystal
        // player_wheel.cpp:2151: removal/reset is allowed anywhere logout's combat
        // lock does not hold the actor, including a current protection-zone tile.
        let removal_permitted = removal_permitted(self, actor, admitted.game_session_id).await;
        let change = self
            .commit_gem_build_at(
                admitted.game_session_id,
                super::task_board::host::GemBuildCommand::Wheel(Box::new(request)),
                removal_permitted,
                Some(item_fence),
                None,
            )
            .await;
        drop(permit);
        let change = self
            .finish_gem_build(admitted.game_session_id, change)
            .await;
        match change {
            Ok(super::task_board::host::GemBuildOutcome::Wheel(outcome)) => match *outcome {
                WheelCommitOutcome::Refused(reason) => FencedWheelChange::Done(Some(reason)),
                WheelCommitOutcome::RecordedVesselRefusal { reason, reply } => reply.map_or(
                    FencedWheelChange::Rejected(RefusalDetail::Unavailable),
                    |bytes| FencedWheelChange::RecordedRefusal(bytes, reason),
                ),
                _ => FencedWheelChange::Done(None),
            },
            Err(Error::InvalidInput | Error::ConflictingOccurrence) => {
                FencedWheelChange::Rejected(RefusalDetail::InvalidRequest)
            }
            Err(Error::AuthorityRejected) => {
                FencedWheelChange::Rejected(RefusalDetail::AuthorityChanged)
            }
            Err(Error::MissingProgressionState) => {
                FencedWheelChange::Rejected(RefusalDetail::Unavailable)
            }
            Err(Error::Unavailable(error)) if error.is_holder_unavailable() => {
                FencedWheelChange::Rejected(RefusalDetail::Busy)
            }
            _ => FencedWheelChange::Unavailable,
        }
    }

    pub(super) async fn wheel_allocation_wire(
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
        let Some(permit) = self.optional_spell_lane_permit().await else {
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
            self.refresh_wheel_vitals(actor, session).await;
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

macro_rules! authority_methods {
    () => {
        fn wheel_allocation_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<
            Output = $crate::gameplay_transport::wheel_allocation::WheelAllocationReply,
        > {
            async { $crate::gameplay_transport::wheel_allocation::WheelAllocationReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn wheel_allocation_command(
            &self,
            admitted: connection::AdmittedSession,
            kind: u32,
            payload: &[u8],
        ) -> wheel_allocation::WheelAllocationReply {
            self.wheel_allocation_wire(admitted, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn removal_permitted(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> bool {
    let in_protection_zone = owner
        .logout_zones(actor)
        .await
        .and_then(|zones| zones.protection_zone);
    let fact = owner.combat_lock_fact(actor, session).await;
    super::task_board::host::in_fight_logout_retry(
        fact.pvp == super::task_board::host::PvpLockSource::LiveBlocked,
        fact.pve_in_fight_until.map(|until| until.get()),
        fact.sampled_at().get(),
        in_protection_zone,
    )
    .is_none()
}
