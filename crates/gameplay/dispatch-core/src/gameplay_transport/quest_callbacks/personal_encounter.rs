//! Core part of `gameplay_transport::quest_callbacks::personal_encounter`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use std::sync::Mutex;

pub type Scope = (RuntimeScopeRefV1, ScopeOwnershipGeneration);

pub fn scope(runtime: &ChannelRuntimeV1) -> Scope {
    (
        runtime.binding().runtime_scope(),
        runtime.binding().scope_generation(),
    )
}

/// Volatile Channel-owned encounter credit. A window is shared by everyone
/// using the exit and never consumed by the first player through.
#[derive(Debug, Default)]
pub struct CombatGates(pub Mutex<CombatGateState>);

#[derive(Debug, Default)]
pub struct CombatGateState {
    pub scope: Option<Scope>,
    gates: std::collections::BTreeMap<&'static str, Defeats>,
}

#[derive(Debug, Default)]
pub struct Defeats {
    members: u8,
    opened_until_ms: u64,
}

impl Defeats {
    pub fn credit(&mut self, member: usize, count: usize, now_ms: u64, window_ms: u32) {
        if self.is_open(now_ms) {
            return;
        }
        self.members |= 1 << member;
        if self.members.count_ones() as usize == count {
            self.opened_until_ms = now_ms.saturating_add(u64::from(window_ms));
            self.members = 0;
        }
    }

    pub fn is_open(&self, now_ms: u64) -> bool {
        now_ms < self.opened_until_ms
    }
}

impl CombatGates {
    pub fn record(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        creature: &str,
        now_ms: u64,
    ) {
        if runtime.owner_fence().is_err() {
            return;
        }
        let Some(spawn) = runtime.creature_death_spawn_cell(actor).and_then(native) else {
            return;
        };
        let Ok(mut state) = self.0.lock() else {
            return;
        };
        let current = scope(runtime);
        if state.scope != Some(current) {
            state.scope = Some(current);
            state.gates.clear();
        }
        for (key, gate) in world_callbacks::combat_gates() {
            if let Some(member) = gate
                .members
                .iter()
                .position(|member| member.creature == creature && tile(member.spawn) == spawn)
            {
                state.gates.entry(key).or_default().credit(
                    member,
                    gate.members.len(),
                    now_ms,
                    gate.window_ms,
                );
            }
        }
    }

    pub fn allows(&self, runtime: &ChannelRuntimeV1, callback: &Callback, now_ms: u64) -> bool {
        if callback.effects.combat_gate.is_none() {
            return true;
        }
        runtime.owner_fence().is_ok()
            && self.0.lock().is_ok_and(|state| {
                state.scope == Some(scope(runtime))
                    && state
                        .gates
                        .get(callback.key.as_str())
                        .is_some_and(|gate| gate.is_open(now_ms))
            })
    }
}
