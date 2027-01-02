//! WHEEL-LIVE-1 client allocation boundary.
use super::task_board::host::{AdmittedSession, ComposedFreshAdmission};

pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::wheel_allocation::FencedWheelChange;
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::wheel_allocation::WheelAllocationReply;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

impl ComposedFreshAdmission<'_, '_, '_> {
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
        self.progression()
            .wheel_allocation_wire(admitted, kind, payload)
            .await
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
