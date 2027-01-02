//! Core part of `gameplay_transport::soul_war_callbacks::taint_one`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::foundation::GameSessionId;
use oteryn_gameplay_encounters::soul_war_taint_teleport::TaintTeleportOwner;

pub type Binding = (
    [u8; 32],
    [u8; 32],
    [u8; 32],
    [u8; 32],
    u64,
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);

#[derive(Debug, Default)]
pub struct TaintOne {
    pub binding: Option<Binding>,
    pub owner: TaintTeleportOwner,
    pub actors: Vec<(u64, ExactActorRef, Option<GameSessionId>)>,
    pub next_check: Option<u64>,
    sequence: u32,
}

impl TaintOne {
    pub fn at_birth(now: u64) -> Self {
        Self {
            next_check: now.checked_add(SOUL_ROOMS.taint_check_us),
            ..Default::default()
        }
    }
    pub fn next_due(&self) -> Option<u64> {
        self.next_check
            .into_iter()
            .chain(
                self.owner
                    .next_pending_due_ms()
                    .and_then(|due| due.checked_mul(1000)),
            )
            .min()
    }
    pub fn current_metadata_actor(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
    ) -> bool {
        runtime.read_actor_position(actor).is_ok()
            && session.is_none_or(|session| runtime.player_control_facts(actor, session).is_ok())
    }
    pub fn id(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
    ) -> Option<u64> {
        if !Self::current_metadata_actor(runtime, actor, session) {
            return None;
        }
        if let Some((id, _, _)) = self
            .actors
            .iter()
            .find(|(_, a, s)| *a == actor && *s == session)
        {
            return Some(*id);
        }
        // Metadata follows actual physical ownership. Original timer/cooldown IDs
        // remain in their owner; removing a retired reference cannot rebind them.
        let capacity = runtime.actor_slot_capacity();
        if self.actors.len() >= capacity {
            self.actors.retain(|(_, actor, session)| {
                Self::current_metadata_actor(runtime, *actor, *session)
            });
        }
        if self.actors.len() >= capacity {
            return None;
        }
        self.actors.try_reserve(1).ok()?;
        self.sequence = self.sequence.checked_add(1)?;
        let id = (u64::from(actor.actor_local_id()) << 32) | u64::from(self.sequence);
        self.actors.push((id, actor, session));
        Some(id)
    }
}
