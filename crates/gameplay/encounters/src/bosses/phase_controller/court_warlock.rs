//! Crystal 201189f court_warlock_fight.lua:22-40,134-147,204-278,363-403.
//! A timed source adapter on NativePhaseOwner, sharing its scope and terminal death proof.
type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/bosses/court-warlock.json",
    raubritters: [Key; 4],
    falcons: [Key; 2],
    warlock: Key,
    offset: u64,
    raubritter_count: usize,
    falcon_count: usize,
    long_interval: u64,
    short_interval: u64,
    kill_percent: i64,
    final_second: u64,
    duration_us: u64,
    exit_us: u64,
}

use super::{NativePhaseOwner, Plan, Role};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

pub const RAUBRITTERS: [&str; 4] = FACTS.raubritters;
pub const FALCONS: [&str; 2] = FACTS.falcons;
pub const WARLOCK: &str = FACTS.warlock;
const ROLES: [Role; 1] = [Role {
    creature: WARLOCK,
    after: 0,
}];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wave {
    pub second: u64,
    pub count: usize,
    pub creatures: &'static [&'static str],
}

/// The donor clock starts three seconds after admission. Its 45-second branch
/// takes precedence over the 22-second branch (floor(45/2)), not a 22.5s interval.
pub fn waves() -> Vec<Wave> {
    let mut waves = vec![Wave {
        second: FACTS.offset,
        count: FACTS.raubritter_count,
        creatures: &RAUBRITTERS,
    }];
    for second in 1..=FACTS.final_second {
        if second == FACTS.final_second {
            waves.push(Wave {
                second: second + FACTS.offset,
                count: FACTS.falcon_count,
                creatures: &FALCONS,
            });
        } else if second % FACTS.long_interval == 0 || second % FACTS.short_interval == 0 {
            waves.push(Wave {
                second: second + FACTS.offset,
                count: FACTS.raubritter_count,
                creatures: &RAUBRITTERS,
            });
        }
    }
    waves
}

#[derive(Debug)]
pub struct CourtWarlock {
    phase: NativePhaseOwner,
    start: u64,
    next: usize,
    pending: usize,
    minions: Vec<(ExactActorRef, bool)>,
    spawned: i64,
    killed: i64,
    terminal: Option<ExactActorRef>,
    victory_at: Option<u64>,
    center: MovementLocalPosition,
    low: MovementLocalPosition,
    high: MovementLocalPosition,
}
impl CourtWarlock {
    pub fn bind(
        runtime: &ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
        now: u64,
        low: MovementLocalPosition,
        high: MovementLocalPosition,
        center: MovementLocalPosition,
    ) -> Result<Self, CarrierError> {
        Ok(Self {
            phase: NativePhaseOwner::bind(
                runtime,
                Plan {
                    roles: &ROLES,
                    terminal: 1,
                },
                players,
            )?,
            start: now,
            next: 0,
            pending: 0,
            minions: Vec::new(),
            spawned: 0,
            killed: 0,
            terminal: None,
            victory_at: None,
            center,
            low,
            high,
        })
    }
    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.phase.current(runtime).is_ok()
    }
    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.terminal == Some(actor) || self.minions.iter().any(|(a, _)| *a == actor)
    }
    pub fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        self.terminal == Some(actor)
    }
    pub fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.phase.victors(runtime)
    }
    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.phase.current(runtime)?;
        if self.terminal == Some(actor) {
            return self.phase.projected_death(runtime, actor);
        }
        runtime.borrow_combat_death().projected_death(actor)?;
        if let Some(index) = self.minions.iter().position(|(a, _)| *a == actor) {
            let (_, raubritter) = self.minions.remove(index);
            if raubritter {
                self.killed += 1;
            }
            return Ok(true);
        }
        Ok(false)
    }
    pub fn in_room(&self, at: MovementLocalPosition) -> bool {
        at.floor == self.low.floor
            && (self.low.x..=self.high.x).contains(&at.x)
            && (self.low.y..=self.high.y).contains(&at.y)
    }
    pub fn exit_due(&self, now: u64) -> bool {
        now.saturating_sub(self.start) >= FACTS.duration_us
            || self
                .victory_at
                .is_some_and(|at| now.saturating_sub(at) >= FACTS.exit_us)
    }
    pub fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        for &(actor, _) in &self.minions {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        if let Some(actor) = self.terminal
            && runtime.contains_live_creature(actor)
        {
            runtime.remove_encounter_actor(actor)?;
        }
        Ok(())
    }
    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.phase.current(runtime)?;
        if self.phase.progress.completed() {
            self.victory_at.get_or_insert(now);
            return Ok(());
        }
        let schedule = waves();
        if let Some(wave) = schedule.get(self.next) {
            if now.saturating_sub(self.start) / 1_000_000 < wave.second {
                return Ok(());
            }
            // The actual spawn owner validates every cell and policy. Retain the
            // partial index on a capacity refusal so retries never duplicate spawns.
            while self.pending < wave.count {
                use oteryn_simulation_determinism::{
                    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
                };
                let mut occurrence = [0; 16];
                occurrence[..8].copy_from_slice(&self.start.to_be_bytes());
                let ordinal = u64::try_from(self.next * 32 + self.pending)
                    .map_err(|_| CarrierError::PlanConflict)?;
                occurrence[8..].copy_from_slice(&ordinal.to_be_bytes());
                let seed = deterministic_decision_u64(
                    &GameplayDecisionRoot::from_bytes(
                        runtime.content_pin().server_artifact_digest(),
                    ),
                    DecisionOccurrenceId::from_bytes(occurrence),
                    "court-warlock-wave",
                    0,
                )
                .map_err(|_| CarrierError::PlanConflict)?;
                let index = usize::try_from(
                    seed % u64::try_from(wave.creatures.len())
                        .map_err(|_| CarrierError::PlanConflict)?,
                )
                .map_err(|_| CarrierError::PlanConflict)?;
                let creature = wave.creatures[index];
                let at = if self.next + 1 < schedule.len() {
                    // Source force=true deliberately creates the Raubritters on
                    // the first staging player's position, even when occupied.
                    self.phase
                        .participants
                        .iter()
                        .filter_map(|(actor, _)| {
                            runtime
                                .read_actor_position(*actor)
                                .ok()
                                .map(|p| p.position())
                        })
                        .find(|at| self.in_room(*at) && admits(runtime, *at))
                        .or_else(|| self.free_tile(runtime, seed, &admits))
                        .ok_or(CarrierError::PlanConflict)?
                } else {
                    self.free_tile(runtime, seed, &admits)
                        .ok_or(CarrierError::PlanConflict)?
                };
                let health = runtime.companion_policy(creature)?.maximum_health;
                let actors = runtime.commit_quest_creature_spawn(&[(creature, health, at)])?;
                self.minions
                    .push((actors[0], self.next + 1 < schedule.len()));
                if self.next + 1 < schedule.len() {
                    self.spawned += 1;
                }
                self.pending += 1;
            }
            self.pending = 0;
            self.next += 1;
        } else if self.terminal.is_none() {
            let census = runtime.positioned_melee_census()?;
            if census.iter().any(|(a, at, s)| {
                s.is_none() && self.in_room(at.position()) && runtime.contains_live_creature(*a)
            }) {
                return Ok(());
            }
            if !admits(runtime, self.center) {
                return Err(CarrierError::PlanConflict);
            }
            let at = self.center;
            let maximum = runtime.companion_policy(WARLOCK)?.maximum_health;
            let health = if self.spawned == 0 {
                maximum
            } else {
                maximum * (self.spawned * 100 - self.killed * FACTS.kill_percent)
                    / (self.spawned * 100)
            };
            let actors = runtime.commit_quest_creature_spawn(&[(WARLOCK, health.max(1), at)])?;
            self.phase.attach(runtime, 0, actors[0])?;
            self.terminal = Some(actors[0]);
        }
        Ok(())
    }
    fn free_tile(
        &self,
        runtime: &ChannelRuntimeV1,
        seed: u64,
        admits: &impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Option<MovementLocalPosition> {
        let width = u64::try_from(self.high.x - self.low.x + 1).ok()?;
        let height = u64::try_from(self.high.y - self.low.y + 1).ok()?;
        let size = width * height;
        for offset in 0..size {
            let n = seed.wrapping_add(offset) % size;
            let at = MovementLocalPosition {
                x: self.low.x + i32::try_from(n % width).ok()?,
                y: self.low.y + i32::try_from(n / width).ok()?,
                floor: self.low.floor,
            };
            if runtime.native_summon_cell_free(at) && admits(runtime, at) {
                return Some(at);
            }
        }
        None
    }
}
