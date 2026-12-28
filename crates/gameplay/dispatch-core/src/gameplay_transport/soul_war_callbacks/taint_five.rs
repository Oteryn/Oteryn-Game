//! Core part of `gameplay_transport::soul_war_callbacks::taint_five`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::foundation::GameSessionId;

#[derive(Debug, Default)]
pub struct FifthCadence {
    actors: Vec<(ExactActorRef, GameSessionId, Option<u64>, u8)>,
}

impl FifthCadence {
    pub fn observe(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> bool {
        self.actors.retain(|(actor, session, _, _)| {
            runtime.player_control_facts(*actor, *session).is_ok()
        });
        let index = if let Some(index) = self
            .actors
            .iter()
            .position(|(a, s, _, _)| *a == actor && *s == session)
        {
            index
        } else {
            self.actors.push((actor, session, None, 0));
            self.actors.len() - 1
        };
        let (_, _, previous, count) = &mut self.actors[index];
        if previous.is_some_and(|previous| now.saturating_sub(previous) < 1_000_000) {
            return false;
        }
        // A late actual callback contributes one interval, never invented ticks.
        *previous = Some(now);
        *count += 1;
        if *count < 10 {
            return false;
        }
        *count = 0;
        true
    }
}

/// Constructed only immediately after the canonical scoped Quest reader below;
/// a public DTO or a client-supplied taint count cannot manufacture this value.
pub struct QualifiedFifthTaint {
    pub binding: taints::Binding,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub now: u64,
    pub geometry: taints::Geometry,
    pub count: u8,
    pub revision: u64,
}

impl QualifiedFifthTaint {
    pub fn permits(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
        revision: u64,
    ) -> bool {
        self.revision == revision
            && self.count >= 5
            && self.binding == taints::binding(runtime)
            && self.actor == actor
            && self.session == session
            && self.now == now
            && runtime.owner_fence().is_ok()
            && runtime.player_control_facts(actor, session).is_ok()
            && runtime
                .read_actor_position(actor)
                .is_ok_and(|p| self.geometry.contains(p.position()))
    }
}
