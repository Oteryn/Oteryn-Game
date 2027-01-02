//! Source-specific two-pulse scheduler on the existing physical-owner timer lane.
//! This does not implement a generic Encounter engine, target lookup, damage or presentation.
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/bosses/smelly-pulses.json",
    damage_us: u64,
    presentation_us: u64,
}

use crate::bosses::smelly_cheese::native_owner::SmellyCheeseCarrierExt;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use oteryn_gameplay_entities::ChannelRuntimeV1;
use oteryn_gameplay_foundation::foundation::ExactActorRef;
use oteryn_gameplay_foundation::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_foundation::foundation::RuntimeWorkStamp;
use oteryn_gameplay_foundation::foundation::ScopeOwnershipGeneration;
use oteryn_gameplay_foundation::foundation::ScopeRuntimeFence;
use oteryn_gameplay_foundation::foundation::owner_timer::{
    CatchUpPolicy, FamilyPolicy, FiredTimer, OwnerClock, OwnerTimerError, OwnerTimerLane,
    SemanticTimeMicros, TimerFamily,
};

pub use oteryn_gameplay_encounter_rules::timers::saturating_deadline;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmellyPulse {
    Damage500,
    Presentation700,
}
impl TimerFamily for SmellyPulse {
    // Proposed resource row: one pending pulse of each kind per live caster, two total.
    // Source attack interval2000ms exceeds both deadlines; root must register the row.
    fn registered_maximum(self) -> usize {
        1
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmellyCastOccurrence {
    pub caster: ExactActorRef,
    pub sequence: u64,
}

#[derive(Debug)]
pub enum SmellyScheduleError {
    Owner(CarrierError),
    Timer(OwnerTimerError),
    InvalidSequence,
    Superseded,
    Capacity,
}
/// One drained native timer input. Deliberately neither Clone nor Copy; only drain
/// constructs it. A consumer takes ownership, so source A cannot be replayed after B.
#[derive(Debug)]
pub struct SmellyDuePulse {
    pulse: FiredTimer<SmellyPulse, SmellyCastOccurrence>,
}
impl SmellyDuePulse {
    pub fn kind(&self) -> SmellyPulse {
        self.pulse.family
    }
    pub fn caster(&self) -> ExactActorRef {
        self.pulse.occurrence.caster
    }
    pub fn sequence(&self) -> u64 {
        self.pulse.occurrence.sequence
    }
}
pub struct SmellyCheeseTimers {
    lane: OwnerTimerLane<SmellyPulse, SmellyCastOccurrence>,
    accepted: Vec<SmellyCastOccurrence>,
}
impl SmellyCheeseTimers {
    pub fn new(
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
    ) -> Result<Self, OwnerTimerError> {
        Ok(Self {
            accepted: Vec::new(),
            lane: OwnerTimerLane::for_generation(
                scope,
                generation,
                [SmellyPulse::Damage500, SmellyPulse::Presentation700].map(|family| {
                    (
                        family,
                        FamilyPolicy {
                            max_pending: 1,
                            catch_up: CatchUpPolicy::DeadlineState,
                        },
                    )
                }),
            )?,
        })
    }
    /// Source-bound ordered cast admission. This is the production scheduling entry point.
    /// Completed cast retries cannot schedule another HP pulse; old sequences fail closed.
    pub fn schedule_once(
        &mut self,
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        occurrence: SmellyCastOccurrence,
        now: SemanticTimeMicros,
    ) -> Result<bool, SmellyScheduleError> {
        if !fence.is_current_for_scope(self.lane.scope(), self.lane.generation())
            || !fence.accepts_stamp(stamp)
        {
            return Err(SmellyScheduleError::Timer(
                OwnerTimerError::StaleOwnerGeneration,
            ));
        }
        // Accepted AI Think occurrence begins at zero; this source adapter keeps its namespace.
        // Exact live source identity and position are read from physical carrier, not metadata.
        runtime
            .smelly_unambiguous_targets(occurrence.caster)
            .map_err(SmellyScheduleError::Owner)?;
        self.schedule_checked(runtime, fence, stamp, occurrence, now)
    }
    pub fn schedule_native_once(
        &mut self,
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        occurrence: SmellyCastOccurrence,
        source:&oteryn_gameplay_content::content::native_monster_callbacks::QualifiedNativeCallback,
        now: SemanticTimeMicros,
    ) -> Result<bool, SmellyScheduleError> {
        let entry = source.entry();
        if source.content() != runtime.content_pin().server_artifact_digest()
            || entry.creature.key != super::smelly_encounter_dispatch::CREATURE
            || entry.ability.key != super::smelly_encounter_dispatch::PARENT
            || !runtime
                .matches_live_creature_identity(occurrence.caster, entry.creature.key.as_bytes())
            || !fence.is_current_for_scope(self.lane.scope(), self.lane.generation())
            || !fence.accepts_stamp(stamp)
        {
            return Err(SmellyScheduleError::Owner(
                CarrierError::InvalidCreatureTarget,
            ));
        }
        self.schedule_checked(runtime, fence, stamp, occurrence, now)
    }
    fn schedule_checked(
        &mut self,
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        occurrence: SmellyCastOccurrence,
        now: SemanticTimeMicros,
    ) -> Result<bool, SmellyScheduleError> {
        self.accepted
            .retain(|old| runtime.contains_live_creature(old.caster));
        if let Some(old) = self
            .accepted
            .iter()
            .find(|old| old.caster == occurrence.caster)
        {
            if occurrence.sequence < old.sequence {
                return Err(SmellyScheduleError::Superseded);
            }
            if occurrence.sequence == old.sequence {
                return Ok(false);
            }
        }
        if !self
            .accepted
            .iter()
            .any(|old| old.caster == occurrence.caster)
        {
            use oteryn_gameplay_entities::{
                AI01_SPAWN_POPULATION_MAX, AI01_SPAWN_SOURCES_PER_SCOPE_MAX,
            };
            if self.accepted.len() >= AI01_SPAWN_SOURCES_PER_SCOPE_MAX * AI01_SPAWN_POPULATION_MAX {
                return Err(SmellyScheduleError::Capacity);
            }
            self.accepted
                .try_reserve(1)
                .map_err(|_| SmellyScheduleError::Capacity)?;
        }
        self.schedule(fence, stamp, occurrence, now)
            .map_err(SmellyScheduleError::Timer)?;
        if let Some(old) = self
            .accepted
            .iter_mut()
            .find(|old| old.caster == occurrence.caster)
        {
            *old = occurrence;
        } else {
            self.accepted.push(occurrence);
        }
        Ok(true)
    }
    /// Caller has already resolved the exact source-specific cast under the Channel owner.
    /// No successful cast is reported if either deadline fails to schedule.
    fn schedule(
        &mut self,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        occurrence: SmellyCastOccurrence,
        now: SemanticTimeMicros,
    ) -> Result<(), OwnerTimerError> {
        self.lane.schedule(
            fence,
            stamp,
            SmellyPulse::Damage500,
            occurrence,
            Some(occurrence.caster),
            SemanticTimeMicros::from_micros(saturating_deadline(now.get(), FACTS.damage_us)),
        )?;
        if let Err(error) = self.lane.schedule(
            fence,
            stamp,
            SmellyPulse::Presentation700,
            occurrence,
            Some(occurrence.caster),
            SemanticTimeMicros::from_micros(saturating_deadline(now.get(), FACTS.presentation_us)),
        ) {
            self.lane.cancel(SmellyPulse::Damage500, occurrence);
            return Err(error);
        }
        Ok(())
    }
    pub fn next_due(&self) -> Option<SemanticTimeMicros> {
        self.lane.earliest_due()
    }
    /// Eligibility is an original source deadline, not an owner-clock rewrite.
    pub fn drain_through(
        &mut self,
        clock: &impl OwnerClock,
        fence: &ScopeRuntimeFence,
        caster_is_current: impl FnMut(ExactActorRef) -> bool,
        occurrence: SmellyCastOccurrence,
        eligible_through_us: u64,
    ) -> Vec<SmellyDuePulse> {
        let damage = self
            .lane
            .occurrence_due(SmellyPulse::Damage500, occurrence)
            .is_some_and(|due| due.get() <= eligible_through_us);
        let presentation = self
            .lane
            .occurrence_due(SmellyPulse::Presentation700, occurrence)
            .is_some_and(|due| due.get() <= eligible_through_us);
        self.lane
            .drain_due_matching(clock, fence, caster_is_current, |family, current| {
                current == occurrence
                    && match family {
                        SmellyPulse::Damage500 => damage,
                        SmellyPulse::Presentation700 => presentation,
                    }
            })
            .into_iter()
            .map(|pulse| SmellyDuePulse { pulse })
            .collect()
    }
    /// Stale owner and retired actor purging are the existing timer owner's checks.
    /// Each drained pulse is consumed exactly once; target/presentation consumers resolve
    /// current native world state in the same owner work item before they mutate anything.
    pub fn drain(
        &mut self,
        clock: &impl OwnerClock,
        fence: &ScopeRuntimeFence,
        caster_is_current: impl FnMut(ExactActorRef) -> bool,
    ) -> Vec<SmellyDuePulse> {
        self.lane
            .drain_due(clock, fence, caster_is_current)
            .into_iter()
            .map(|pulse| SmellyDuePulse { pulse })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use oteryn_gameplay_encounters::bosses::smelly_cheese::timers::{
        SmellyCastOccurrence, SmellyCheeseTimers, SmellyPulse,
    };
    use oteryn_gameplay_foundation::foundation::owner_timer::{
        OwnerClock, SemanticTimeMicros, VirtualOwnerClock,
    };
    use oteryn_gameplay_foundation::foundation::{ChannelId, WorldId};
    use oteryn_gameplay_foundation::foundation::{
        ExactActorRef, RuntimeScopeRefV1, RuntimeWorkStamp, ScopeOwnershipGeneration,
        ScopeRuntimeFence,
    };
    fn uuid(seed: u8) -> [u8; 16] {
        let mut v = [0; 16];
        v[0] = 1;
        v[6] = 0x70;
        v[8] = 0x80;
        v[15] = seed;
        v
    }
    fn setup() -> (
        SmellyCheeseTimers,
        ScopeRuntimeFence,
        RuntimeWorkStamp,
        SmellyCastOccurrence,
    ) {
        let world = WorldId::decode(&uuid(1))
            .expect("smelly_cheese.rs:tests:213: qualified fixture operation must succeed");
        let channel = ChannelId::decode(&uuid(2))
            .expect("smelly_cheese.rs:tests:214: qualified fixture operation must succeed");
        let generation = ScopeOwnershipGeneration::new(1)
            .expect("smelly_cheese.rs:tests:215: qualified fixture operation must succeed");
        let scope = RuntimeScopeRefV1::channel(world, channel);
        let (fence, stamp) =
            oteryn_gameplay_foundation::foundation::crystal_timer_fixture(scope, generation)
                .expect("smelly_cheese.rs:tests:217: qualified fixture operation must succeed");
        // Existing Foundation test constructor; timer tests do not claim real actor admission.
        let caster = ExactActorRef::transport_fixture(world, channel);
        (
            SmellyCheeseTimers::new(scope, generation)
                .expect("smelly_cheese.rs:tests:221: qualified fixture operation must succeed"),
            fence,
            stamp,
            SmellyCastOccurrence {
                caster,
                sequence: 1,
            },
        )
    }
    #[test]
    fn separate_exact_deadlines_have_no_early_or_duplicate_pulses() {
        let (mut lane, fence, stamp, occ) = setup();
        let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
        lane.schedule(&fence, stamp, occ, clock.now())
            .expect("smelly_cheese.rs:tests:234: qualified fixture operation must succeed");
        clock.advance(499_999);
        assert!(lane.drain(&clock, &fence, |_| true).is_empty());
        clock.advance(1);
        let first = lane.drain(&clock, &fence, |_| true);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].kind(), SmellyPulse::Damage500);
        clock.advance(199_999);
        assert!(lane.drain(&clock, &fence, |_| true).is_empty());
        clock.advance(1);
        let second = lane.drain(&clock, &fence, |_| true);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].kind(), SmellyPulse::Presentation700);
        assert!(lane.drain(&clock, &fence, |_| true).is_empty());
    }
    #[test]
    fn source_cutoff_keeps_later_original_pulse_without_rewriting_owner_clock() {
        let (mut lane, fence, stamp, occurrence) = setup();
        let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
        lane.schedule(&fence, stamp, occurrence, clock.now())
            .expect("source two-pulse cast");
        clock.advance(1_000_000);
        let first = lane.drain_through(&clock, &fence, |_| true, occurrence, 600_000);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].kind(), SmellyPulse::Damage500);
        assert_eq!(clock.now().get(), 1_000_000);
        assert_eq!(lane.next_due().map(|due| due.get()), Some(700_000));
        assert!(
            lane.drain_through(&clock, &fence, |_| true, occurrence, 600_000)
                .is_empty()
        );
        let later = lane.drain_through(&clock, &fence, |_| true, occurrence, 1_000_000);
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].kind(), SmellyPulse::Presentation700);
        assert_eq!(lane.next_due(), None);
    }
    #[test]
    fn retired_caster_cancels_both_even_before_deadline() {
        let (mut lane, fence, stamp, occ) = setup();
        let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
        lane.schedule(&fence, stamp, occ, clock.now())
            .expect("smelly_cheese.rs:tests:253: qualified fixture operation must succeed");
        assert!(lane.drain(&clock, &fence, |_| false).is_empty());
        clock.advance(1_000_000);
        assert!(lane.drain(&clock, &fence, |_| true).is_empty());
    }
}
