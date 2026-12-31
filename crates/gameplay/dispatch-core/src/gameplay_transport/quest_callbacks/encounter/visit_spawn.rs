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
    /// A dead defender still belongs to the visitor during the sealing window.
    pub fn native_visit_occupied(&self, runtime: &ChannelRuntimeV1) -> bool {
        let visits = self
            .encounters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        visits.native.as_ref().is_some_and(|visit| {
            visit.owner.holds(runtime)
                && runtime
                    .read_actor_position(visit.owner.actor)
                    .is_ok_and(|at| room_contains(&visit.room, at.position()))
        })
    }

    /// The visit owns its defender until the claim ends, also while the visitor
    /// stands outside the room without having walked out of it.
    pub fn native_defender_claimed(
        &self,
        runtime: &ChannelRuntimeV1,
        defender: ExactActorRef,
    ) -> bool {
        self.encounters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .native
            .as_ref()
            .is_some_and(|visit| visit.defender == defender && visit.owner.holds(runtime))
    }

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

impl PendingCallbacks {
    /// A retired visit, a sealed corpse or a repeated deadline cannot replace a
    /// live incarnation. The native cell verifies the corpse's exact dead actor.
    pub(crate) fn wake_visit(
        &self,
        runtime: &mut ChannelRuntimeV1,
        item: [u8; 16],
    ) -> Option<(ExactActorRef, GameSessionId, MovementLocalPosition)> {
        let mut visits = self.encounters.lock().ok()?;
        let visit = visits.native.as_mut()?;
        let actor = visit.owner.actor;
        if !visit.owner.holds(runtime)
            || !room_contains(
                &visit.room,
                runtime.read_actor_position(actor).ok()?.position(),
            )
            || runtime.contains_live_creature(visit.defender)
            || !runtime.wake_koshei_from_corpse(item).ok()?
        {
            return None;
        }
        let [monster] = visit.room.monsters.as_slice() else {
            return None;
        };
        let at = local(monster.position);
        visit.defender = runtime.creature_spawn_actor(&monster.creature, at)?;
        let session = visit.owner.session;
        let claim = Arc::clone(&visit.owner);
        let defender = visit.defender;
        if let Some(live) = visits.live.iter_mut().find(|live| {
            live.native_claim
                .as_ref()
                .is_some_and(|c| Arc::ptr_eq(c, &claim))
        }) {
            live.creatures = vec![defender];
        }
        Some((actor, session, at))
    }
}
