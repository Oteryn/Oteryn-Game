//! Keep the claim through the interval between lethal damage and the end
//! of the fresh corpse. The normal live-defender list can be swept earlier.
use super::*;

pub(super) struct NativeVisit {
    pub(super) owner: Arc<KosheiVisitClaim>,
    pub(super) defender: ExactActorRef,
    pub(super) room: world_callbacks::Encounter,
}

impl EncounterVisits {
    pub fn remember_native(&mut self, visit: &EncounterVisit) {
        if let Some(owner) = &visit.native_claim
            && let [defender] = visit.creatures.as_slice()
        {
            self.native = Some(NativeVisit {
                owner: Arc::clone(owner),
                defender: *defender,
                room: visit.room.clone(),
            });
        }
    }
}

impl PendingCallbacks {
    pub fn leave_native_visit(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) {
        let mut visits = self
            .encounters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(visit) = &visits.native
            && visit.owner.actor == actor
            && visit.owner.session == session
            && !room_contains(&visit.room, at)
            && visit.owner.holds(runtime)
            && runtime.dismiss_visit_defender(visit.defender).is_ok()
        {
            visit.owner.retire(runtime, actor, session);
            visits.native = None;
        }
    }
}
