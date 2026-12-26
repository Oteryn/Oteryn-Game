//! Core part of `gameplay_transport::soul_war_callbacks::torment`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use crate::gameplay_transport::raid_notices::ServerMessageHub;
use oteryn_gameplay_encounters::bosses::soul_war_torment::Cadence;
use oteryn_gameplay_encounters::bosses::soul_war_torment::Warning;

pub type Binding = (
    RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
    [u8; 32],
    [u8; 32],
    [u8; 32],
    [u8; 32],
    u64,
);

pub fn binding(runtime: &ChannelRuntimeV1) -> Binding {
    (
        runtime.binding().runtime_scope(),
        runtime.binding().scope_generation(),
        runtime.content_pin().server_artifact_digest(),
        runtime.content_pin().client_artifact_digest(),
        runtime.content_pin().frame_binding_digest(),
        runtime.map_revision_digest(),
        runtime.content_pin().activation_sequence(),
    )
}

/// Authority retained at the actual native callback, not reconstructed from a
/// later source incarnation. Target HP/counters still use their current owner.
#[derive(Debug)]
pub struct PreparedPulse {
    pub binding: Binding,
    source: ExactActorRef,
    maximum: u8,
    boss_present: bool,
    pub now: u64,
    targets: Vec<(ExactActorRef, GameSessionId)>,
}

impl PreparedPulse {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        native: &NativeGameplayState,
        source: ExactActorRef,
        now: u64,
    ) -> Option<Self> {
        runtime.owner_fence().ok()?;
        if !qualifies_source(runtime, native)
            || !matches!(
                runtime.binding().runtime_scope(),
                RuntimeScopeRefV1::Instance { .. }
            )
            || runtime.companion_snapshot(source).ok()?.health == 0
        {
            return None;
        }
        let key = source_actor(runtime, native, source)?;
        let (maximum, center, _) = source_parameters(&key)?;
        // Each source names its own boss (Crystal e4b2ee1f `lib/quests/soul_war.lua:1418`).
        let boss_present = if key == "oteryn:creature.symbol_of_hatred" {
            runtime.soul_war_hatred_name_present()
        } else {
            runtime.soul_war_megalomania_name_present()
        }
        .ok()?;
        let targets = runtime
            .positioned_melee_player_rows()
            .ok()?
            .into_iter()
            .filter_map(|(actor, at, session)| {
                let position = at.position();
                session
                    .filter(|session| runtime.player_control_facts(actor, *session).is_ok())
                    .filter(|_| {
                        position.floor == center.floor
                            && position.x.abs_diff(center.x) <= 15
                            && position.y.abs_diff(center.y) <= 15
                    })
                    .map(|session| (actor, session))
            })
            .collect();
        Some(Self {
            binding: binding(runtime),
            source,
            maximum,
            boss_present,
            now,
            targets,
        })
    }
    pub fn current_target(
        &self,
        runtime: &ChannelRuntimeV1,
        native: &NativeGameplayState,
        target: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.binding == binding(runtime)
            && runtime.owner_fence().is_ok()
            && qualifies_source(runtime, native)
            && self.targets.contains(&(target, session))
            && runtime.player_control_facts(target, session).is_ok()
    }
    pub fn source(&self) -> ExactActorRef {
        self.source
    }
    pub fn maximum(&self) -> u8 {
        self.maximum
    }
    pub fn boss_present(&self) -> bool {
        self.boss_present
    }
    pub fn now(&self) -> u64 {
        self.now
    }
}

pub fn source_parameters(key: &str) -> Option<(u8, MovementLocalPosition, u64)> {
    let (maximum, x, y, interval) = match key {
        "oteryn:creature.symbol_of_hatred" => (30, 33744, 31599, 3_000),
        "oteryn:creature.goshnar_s_megalomania_purple"
        | "oteryn:creature.goshnar_s_megalomania_green"
        | "oteryn:creature.goshnar_s_megalomania_blue" => (36, 33710, 31634, 10_000),
        _ => return None,
    };
    Some((maximum, MovementLocalPosition { x, y, floor: 14 }, interval))
}

#[derive(Debug)]
pub struct PendingPulse {
    pub occurrence: ThinkOccurrence,
    pub pulse: PreparedPulse,
    pub cursor: usize,
}

#[derive(Debug, Default)]
pub struct TormentCallbacks {
    pub binding: Option<Binding>,
    pub clock: Cadence,
    pub last: Vec<(ExactActorRef, u64)>,
    pub pending: Option<PendingPulse>,
}

impl TormentCallbacks {
    pub fn reserve_source(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<(), ()> {
        if self.last.iter().any(|(a, _)| *a == actor) {
            return Ok(());
        }
        self.last
            .retain(|(a, _)| runtime.source_creature_is_registered(*a).unwrap_or(false));
        if self.last.len() >= runtime.actor_slot_capacity() {
            return Err(());
        }
        self.last.try_reserve(1).map_err(|_| ())?;
        self.last.push((actor, 0));
        Ok(())
    }
    pub fn complete(&mut self, occurrence: ThinkOccurrence) -> Result<(), ()> {
        let entry = self
            .last
            .iter_mut()
            .find(|(a, _)| *a == occurrence.actor)
            .ok_or(())?;
        entry.1 = occurrence.sequence;
        Ok(())
    }
    pub fn finish(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        messages: &ServerMessageHub,
        execution_now: u64,
    ) -> Result<(), ()> {
        let Some(pending) = &mut self.pending else {
            return Ok(());
        };
        if pending.pulse.binding != binding(runtime) {
            return Err(());
        }
        while let Some(&(actor, session)) = pending.pulse.targets.get(pending.cursor) {
            if runtime.player_control_facts(actor, session).is_ok() {
                let pulse = states
                    .apply_retained_soul_war_torment_pulse(
                        runtime,
                        native,
                        &pending.pulse,
                        actor,
                        session,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            execution_now,
                        ),
                    )
                    .ok_or(())?;
                if pulse.effect
                    && let Ok(at) = runtime.read_actor_position(actor)
                {
                    // Active client-ids.json: CONST_ME_PINK_ENERGY_SPARK = 179.
                    let _ = super::super::soul_war_scene::emit_effect(room, at.position(), 179);
                }
                if let Some(warning) = pulse.warning {
                    let message = match warning {
                        Warning::Begins => {
                            "The dread starts to torment you! Don't let dread level reach critical value!"
                        }
                        Warning::Unbearable => "The dread's torment becomes unbearable!",
                        Warning::Tearing => "The Dread's torment begins to tear you apart!",
                        Warning::Killing => "The dread's torment is killing you!",
                        Warning::Lethal => "The dread's torment is now lethal!",
                    };
                    messages.send_current(
                        session,
                        oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(
                            message.into(),
                        ),
                    );
                }
            }
            pending.cursor += 1;
        }
        let occurrence = pending.occurrence;
        self.complete(occurrence)?;
        self.pending = None;
        Ok(())
    }
}
