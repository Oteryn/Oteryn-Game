//! Committed outgoing damage only. The hit survives corpse settlement and is
//! coalesced per live attacker until the fenced world owner acknowledges it.
use super::*;
use crate::foundation::CharacterLease;
use oteryn_gameplay_world_change::counter::{CounterKind, Credit, PERSONAL_PHASE_GATES};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseHit {
    pub session: GameSessionId,
    pub actor: ExactActorRef,
    pub lease: CharacterLease,
    pub kind: CounterKind,
}

impl KillSettlementQueue {
    pub(super) fn capture_phase_hit(
        &self,
        runtime: &ChannelRuntimeV1,
        boss: ExactActorRef,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        let Ok(target) = runtime.companion_snapshot_including_dead(boss) else {
            return;
        };
        let at = target.position;
        let point = (at.x, at.y, at.floor);
        if target.state.master.is_some()
            || target.state.policy.is_familiar
            || !PERSONAL_PHASE_GATES.iter().any(|g| g.contains(point))
        {
            return;
        }
        let Ok(bindings) = crate::durability::world_event::changes::counters::bindings() else {
            return;
        };
        let credits = bindings.credits(&target.state.policy.definition_key, point);
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            return;
        };
        for gate in PERSONAL_PHASE_GATES {
            if credits.contains(&(
                gate.kind,
                Credit::Kill(oteryn_gameplay_world_change::counter::feedback::HIT_LANE),
            )) {
                let hit = PhaseHit {
                    session,
                    actor,
                    lease,
                    kind: gate.kind,
                };
                let mut state = self.state();
                let hits = &mut state.boss_contributions.phase_hits;
                hits.retain(|h| runtime.bound_attacker_lease(h.actor, h.session) == Ok(h.lease));
                if !hits.contains(&hit) {
                    hits.push(hit);
                }
            }
        }
    }

    pub fn phase_hits(&self) -> Vec<PhaseHit> {
        self.state().boss_contributions.phase_hits.clone()
    }

    pub fn acknowledge_phase_hit(&self, hit: PhaseHit) {
        self.state()
            .boss_contributions
            .phase_hits
            .retain(|h| *h != hit);
    }
}
