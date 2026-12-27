//! Source waves and physical rewards below #2769's ActivityHandoffOwner. This adapter
//! receives an already allocated, accepted Instance; it cannot create a scope or session.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::soulpit::{
    SoulpitAction, SoulpitStepOutcome, SoulpitStepRequest, SoulpitStoredEncounter,
    SoulpitWriteError,
};
use crate::foundation::{
    ChannelContentPin, ExactActorRef, GameSessionId, MovementLocalPosition, RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_domain::domain::soulpit::{
    ARENA_X, ARENA_Y, BOSS_POSITION, BossAbility, EncounterPhase, MONSTERS_PER_WAVE,
    SPAWN_DELAY_MICROS, SoulpitStack, TIME_LIMIT_MICROS, wave_stacks,
};
use oteryn_gameplay_entities::carrier::soulpit::SoulpitWaveRequest;
use oteryn_gameplay_entities::carrier::{
    CarrierError, ChannelActorCarrier, NamespaceContinuityGuard,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::pin::Pin;

pub type ActivityFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, SoulpitRuntimeError>> + Send + 'a>>;

#[derive(Debug)]
pub enum SoulpitRuntimeError {
    Carrier(CarrierError),
    Durable(SoulpitWriteError),
    InvalidScope,
    MissingContent,
    InvalidState,
    AdapterUnavailable,
    RegistryPoisoned,
    FenceNotVisible,
    OwnerMismatch { actual_generation: u64 },
    At(&'static str, Box<SoulpitRuntimeError>),
}

impl SoulpitRuntimeError {
    pub fn at(self, step: &'static str) -> Self {
        if matches!(self, Self::At(..)) {
            self
        } else {
            Self::At(step, Box::new(self))
        }
    }
}

impl From<CarrierError> for SoulpitRuntimeError {
    fn from(value: CarrierError) -> Self {
        Self::Carrier(value)
    }
}

impl From<SoulpitWriteError> for SoulpitRuntimeError {
    fn from(value: SoulpitWriteError) -> Self {
        Self::Durable(value)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SoulpitActivityBinding {
    pub handoff_id: [u8; 16],
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
}

/// Current native map and AI observations from the shared runtime, not client coordinates.
pub trait ActivityHandoffScene {
    fn emit_spawn_effect(&self, _: MovementLocalPosition, _: u16) -> bool {
        false
    }
    fn permits_spawn(&self, at: MovementLocalPosition) -> bool;
    fn attack_target(&self, source: ExactActorRef) -> Option<ExactActorRef>;
    fn permits_condition(
        &self,
        source: ExactActorRef,
        target: ExactActorRef,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
    ) -> bool;
    /// Existing PlayerSpellState's current saved Attributes delta, read under the same
    /// kernel lock. Do not include canonical Hex: refresh removes its old change first.
    fn player_attribute_damage_delta(
        &self,
        target: ExactActorRef,
        session: GameSessionId,
        now_micros: u64,
    ) -> Option<i32>;
}

/// A borrow of the existing shared physical owner. Its continuity and artifact pins remain
/// authoritative; callers must release this borrow before any durable await.
pub struct SoulpitKernel<'a> {
    pub carrier: &'a mut ChannelActorCarrier,
    pub continuity: &'a NamespaceContinuityGuard,
    pub content: &'a ChannelContentPin,
    pub native: &'a NativeGameplayState,
    pub scene: &'a dyn ActivityHandoffScene,
}

pub fn occurrence(binding: SoulpitActivityBinding, purpose: &[u8], ordinal: u64) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(b"oteryn.soulpit.runtime.v1")
        .chain_update(binding.handoff_id)
        .chain_update(binding.generation.get().to_be_bytes())
        .chain_update(purpose)
        .chain_update(ordinal.to_be_bytes())
        .finalize();
    let mut value = [0; 16];
    value.copy_from_slice(&digest[..16]);
    value[6] = (value[6] & 15) | 0x70;
    value[8] = (value[8] & 63) | 0x80;
    value
}

pub fn draw(
    root: [u8; 32],
    id: [u8; 16],
    purpose: &str,
    ordinal: u64,
    min: i64,
    max: i64,
) -> Result<i64, SoulpitRuntimeError> {
    let value = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(root),
        DecisionOccurrenceId::from_bytes(id),
        purpose,
        ordinal,
    )
    .map_err(|_| SoulpitRuntimeError::InvalidState)?;
    Ok(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(
        value, min, max,
    ))
}

pub fn retain_wave_plan(
    kernel: &mut SoulpitKernel<'_>,
    binding: SoulpitActivityBinding,
    stored: &SoulpitStoredEncounter,
) -> Result<SoulpitWaveRequest, SoulpitRuntimeError> {
    let wave = stored.encounter.snapshot().wave;
    if let Some(plan) =
        kernel
            .carrier
            .soulpit_wave_plan(kernel.continuity, binding.handoff_id, wave)?
    {
        return Ok(plan);
    }
    let stacks = wave_stacks(wave).map_err(|_| SoulpitRuntimeError::InvalidState)?;
    let floor = kernel.content.entry_start().floor;
    // Crystal zones.lua:12–35 filters ground before drawing preferred tiles.
    // Creation checks live occupancy and can place a monster on an adjacent tile.
    let mut eligible = Vec::new();
    for y in ARENA_Y {
        for x in ARENA_X {
            let at = MovementLocalPosition { x, y, floor };
            if kernel.scene.permits_spawn(at) {
                eligible.push(at);
            }
        }
    }
    let root = kernel.content.server_artifact_digest();
    let id = occurrence(binding, b"wave", u64::from(wave));
    let mut positions = [None; MONSTERS_PER_WAVE];
    for (ordinal, stack) in stacks.into_iter().enumerate() {
        positions[ordinal] = if stack == SoulpitStack::Boss {
            Some(MovementLocalPosition {
                x: i32::from(BOSS_POSITION.x),
                y: i32::from(BOSS_POSITION.y),
                floor,
            })
        } else if eligible.len() == ARENA_X.count() * ARENA_Y.count() {
            // Preserve existing deterministic decisions when the full rectangle
            // is source-qualified; this is the same uniform distribution.
            Some(MovementLocalPosition {
                x: draw(
                    root,
                    id,
                    "soulpit_x",
                    ordinal as u64,
                    i64::from(*ARENA_X.start()),
                    i64::from(*ARENA_X.end()),
                )? as i32,
                y: draw(
                    root,
                    id,
                    "soulpit_y",
                    ordinal as u64,
                    i64::from(*ARENA_Y.start()),
                    i64::from(*ARENA_Y.end()),
                )? as i32,
                floor,
            })
        } else if eligible.is_empty() {
            None
        } else {
            let max =
                i64::try_from(eligible.len() - 1).map_err(|_| SoulpitRuntimeError::InvalidState)?;
            let at = draw(root, id, "soulpit_position", ordinal as u64, 0, max)?;
            Some(
                *eligible
                    .get(usize::try_from(at).map_err(|_| SoulpitRuntimeError::InvalidState)?)
                    .ok_or(SoulpitRuntimeError::InvalidState)?,
            )
        };
    }
    #[cfg(any(test, feature = "test-support"))]
    if wave == 4 && SOULPIT_TEST_COLLIDE_WAVE_SPAWNS.try_with(|()| ()).is_ok() {
        positions[0] = positions[6];
    }
    let boss_ability =
        BossAbility::from_roll(draw(root, id, "soulpit_boss_ability", 6, 1, 3)? as u8)
            .map_err(|_| SoulpitRuntimeError::InvalidState)?;
    kernel
        .carrier
        .retain_soulpit_wave_plan(
            kernel.continuity,
            SoulpitWaveRequest {
                handoff_id: binding.handoff_id,
                wave,
                species: stored.species.clone(),
                positions,
                boss_ability,
                now_micros: 0,
            },
        )
        .map_err(Into::into)
}

pub fn request(
    binding: SoulpitActivityBinding,
    stored: &SoulpitStoredEncounter,
    now: u64,
    action: SoulpitAction,
    survivors: Vec<CurrentCharacterGameplayFence>,
) -> Result<SoulpitStepRequest, SoulpitRuntimeError> {
    let semantic = serde_json::to_vec(&action).map_err(|_| SoulpitRuntimeError::InvalidState)?;
    Ok(SoulpitStepRequest {
        handoff_id: binding.handoff_id,
        occurrence: occurrence(binding, &semantic, stored.revision),
        runtime_scope: binding.scope,
        scope_ownership_generation: binding.generation,
        expected_revision: stored.revision,
        now_micros: now,
        action,
        survivors,
    })
}

pub fn update(stored: &mut SoulpitStoredEncounter, outcome: &SoulpitStepOutcome) {
    stored.revision = outcome.revision;
    stored.encounter = outcome.encounter.clone();
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    // Select a shared preferred tile in the real planner before retaining the wave.
    pub static SOULPIT_TEST_COLLIDE_WAVE_SPAWNS: ();
}

/// Precise source addEvent deadlines, independently of the source one-second global tick.
/// The shared owner returns their minimum to its existing world cadence after every pass.
pub fn emit_prepared_cues(
    kernel: &mut SoulpitKernel<'_>,
    binding: SoulpitActivityBinding,
    stored: &SoulpitStoredEncounter,
    plan: &SoulpitWaveRequest,
    now: u64,
) -> Result<(), SoulpitRuntimeError> {
    while let Some(cue) =
        kernel
            .carrier
            .next_soulpit_wave_cue(kernel.continuity, binding.handoff_id, plan.wave)?
    {
        let deadline = stored
            .encounter
            .snapshot()
            .wave_started_at_micros
            .checked_add((u64::from(cue) / 7 + 1) * WAVE_EFFECTS.cue_us)
            .ok_or(SoulpitRuntimeError::InvalidState)?;
        if now < deadline {
            break;
        }
        let slot = usize::from(cue % 7);
        if let Some(at) = plan.positions[slot] {
            let stacks = wave_stacks(plan.wave).map_err(|_| SoulpitRuntimeError::InvalidState)?;
            let effect = match stacks[slot].get() {
                1 => WAVE_EFFECTS.stack_1,
                5 => WAVE_EFFECTS.stack_5,
                15 => WAVE_EFFECTS.stack_15,
                40 => WAVE_EFFECTS.stack_40,
                _ => return Err(SoulpitRuntimeError::InvalidState),
            };
            if !kernel.scene.emit_spawn_effect(at, effect) {
                return Err(SoulpitRuntimeError::AdapterUnavailable);
            }
        }
        kernel.carrier.acknowledge_soulpit_wave_cue(
            kernel.continuity,
            binding.handoff_id,
            plan.wave,
            cue,
        )?;
    }
    Ok(())
}

pub fn next_soulpit_deadline(
    binding: SoulpitActivityBinding,
    stored: &SoulpitStoredEncounter,
    kernel: &SoulpitKernel<'_>,
) -> Result<Option<u64>, SoulpitRuntimeError> {
    if kernel.carrier.encounter_scope() != (binding.scope, binding.generation) {
        return Err(SoulpitRuntimeError::InvalidScope);
    }
    let snapshot = stored.encounter.snapshot();
    if snapshot.phase.is_terminal() {
        return Ok(None);
    }
    let timeout = snapshot
        .started_at_micros
        .checked_add(TIME_LIMIT_MICROS)
        .ok_or(SoulpitRuntimeError::InvalidState)?;
    let mut due = timeout;
    if snapshot.phase == EncounterPhase::Preparing {
        if let Some(cue) = kernel.carrier.next_soulpit_wave_cue(
            kernel.continuity,
            binding.handoff_id,
            snapshot.wave,
        )? {
            due = due.min(
                snapshot
                    .wave_started_at_micros
                    .checked_add((u64::from(cue) / 7 + 1) * WAVE_EFFECTS.cue_us)
                    .ok_or(SoulpitRuntimeError::InvalidState)?,
            );
        }
        due = due.min(
            snapshot
                .wave_started_at_micros
                .checked_add(SPAWN_DELAY_MICROS)
                .ok_or(SoulpitRuntimeError::InvalidState)?,
        );
    }
    // A boss without a target has no active attack deadline. The next source global/AI
    // pass observes a newly selected target without creating a busy overdue timer.
    for actor in kernel
        .carrier
        .soulpit_actors(kernel.continuity, binding.handoff_id)?
    {
        let Some(boss) = actor
            .tag
            .boss
            .filter(|boss| boss.ability == BossAbility::Oppressor)
        else {
            continue;
        };
        if actor.health > 0 && kernel.scene.attack_target(actor.actor).is_some() {
            due = due.min(boss.next_oppressor_at_micros);
        }
    }
    Ok(Some(due))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaveEffects {
    pub cue_us: u64,
    pub stack_1: u16,
    pub stack_5: u16,
    pub stack_15: u16,
    pub stack_40: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static WAVE_EFFECTS: std::sync::LazyLock<WaveEffects> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/soulpit-waves.json"
    ))
    .expect("invalid soulpit-waves content")
});

#[test]
pub fn loads_wave_effects() {
    assert!(WAVE_EFFECTS.stack_1 > 0);
}
