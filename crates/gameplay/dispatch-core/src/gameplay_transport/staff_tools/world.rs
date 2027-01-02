//! Core part of `gameplay_transport::staff_tools::world`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod lookup;

use super::super::*;
use crate::durability::staff::StaffLiveStatus;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
pub struct WorldTools {
    statuses: Mutex<HashMap<GameSessionId, (ExactActorRef, StaffLiveStatus)>>,
    // A live effect whose durable ACK failed must never run a second time on retry.
    pub receipts: Mutex<HashMap<String, bool>>,
}

impl WorldTools {
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut states) = self.statuses.lock() {
            states.remove(&session);
        }
    }
    pub fn set(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        status: StaffLiveStatus,
    ) -> bool {
        let Ok(mut states) = self.statuses.lock() else {
            return false;
        };
        if status.group < 4 {
            // Ordinary players consume no staff cache slot; absence means no privilege.
            states.remove(&session);
            return true;
        }
        if states.len() >= 256 && !states.contains_key(&session) {
            return false;
        }
        states.insert(session, (actor, status));
        true
    }
    pub fn invisible(&self, actor: ExactActorRef) -> bool {
        self.statuses
            .lock()
            .ok()
            .is_some_and(|s| s.values().any(|(a, f)| *a == actor && f.invisible))
    }
    /// Whether the session belongs to a staff group; only those hold an entry here.
    pub(in crate::gameplay_transport) fn is_staff(&self, session: GameSessionId) -> bool {
        self.statuses
            .lock()
            .is_ok_and(|states| states.contains_key(&session))
    }
    pub fn group(&self, actor: ExactActorRef) -> u8 {
        self.statuses
            .lock()
            .ok()
            .and_then(|s| {
                s.values()
                    .find_map(|(a, f)| (*a == actor).then_some(f.group))
            })
            .unwrap_or(0)
    }
    pub fn filter(&self, observer: ExactActorRef, view: &mut world_spatial::ChannelEntities) {
        let Ok(states) = self.statuses.lock() else {
            view.entities
                .retain(|e| e.identity == observer.placement_identity());
            return;
        };
        let observer_group = states
            .values()
            .find_map(|(a, f)| (*a == observer).then_some(f.group))
            .unwrap_or(0);
        let ghosts: HashMap<_, _> = states
            .values()
            .filter(|(_, f)| f.ghost)
            .map(|(actor, flags)| {
                (
                    (actor.placement_identity(), actor.actor_local_generation()),
                    flags.group,
                )
            })
            .collect();
        view.entities.retain(|e| {
            e.identity == observer.placement_identity()
                || ghosts
                    .get(&(e.identity, e.generation))
                    .is_none_or(|_| observer_group >= 4)
        });
    }
}

#[derive(Clone, Copy)]
pub struct StaffActorProof {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub control_revision: u64,
}

impl StaffActorProof {
    pub fn current(self, runtime: &ChannelRuntimeV1) -> bool {
        runtime
            .bound_attacker_lease(self.actor, self.session)
            .is_ok()
            && runtime.player_control_revision(self.actor, self.session)
                == Ok(self.control_revision)
            && runtime
                .player_control_facts(self.actor, self.session)
                .is_ok_and(|f| f.control_loss.is_none())
    }
}
