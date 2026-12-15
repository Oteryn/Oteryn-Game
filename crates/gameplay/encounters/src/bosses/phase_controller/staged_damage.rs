//! Shared phase commands for exact-actor damage gates.
use super::{NativePhaseOwner, Plan};
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_entities::{CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId};

#[derive(Debug)]
pub struct StagedDamage {
    owner: NativePhaseOwner,
    gate: ExactActorRef,
    terminal: ExactActorRef,
    quorum: u64,
    threshold: u8,
}

impl StagedDamage {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        plan: Plan,
        participants: &[(ExactActorRef, GameSessionId)],
        roles: &[ExactActorRef],
        gate: ExactActorRef,
        threshold: u8,
    ) -> Result<Self, CarrierError> {
        if plan.terminal.count_ones() != 1
            || !(1..100).contains(&threshold)
            || roles.len() != plan.roles.len()
            || roles.contains(&gate)
        {
            return Err(CarrierError::PlanConflict);
        }
        let mut owner = NativePhaseOwner::bind(runtime, plan, participants)?;
        for (role, actor) in roles.iter().copied().enumerate() {
            owner.attach(runtime, role, actor)?;
        }
        let terminal = roles[plan.terminal.trailing_zeros() as usize];
        runtime.set_encounter_damage_rule(gate, EncounterDamageRule::Immune)?;
        runtime.set_encounter_damage_rule(terminal, EncounterDamageRule::Immune)?;
        Ok(Self {
            owner,
            gate,
            terminal,
            quorum: (u64::MAX >> (64 - roles.len())) & !plan.terminal,
            threshold,
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.owner.current(runtime).is_ok()
    }

    pub fn terminal(&self) -> ExactActorRef {
        self.terminal
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.owner.actors.contains(&Some(actor))
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.owner.projected_death(runtime, actor)
    }

    pub fn arm(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        self.owner.current(runtime)?;
        if self.owner.progress.dead() & self.quorum == self.quorum
            && runtime.encounter_damage_rule(self.gate) == Some(EncounterDamageRule::Immune)
        {
            runtime.set_encounter_damage_rule(
                self.gate,
                EncounterDamageRule::Threshold {
                    percent: self.threshold,
                    reached: false,
                },
            )?;
        }
        Ok(())
    }

    pub fn gate_reached(&self, runtime: &ChannelRuntimeV1) -> bool {
        matches!(
            runtime.encounter_damage_rule(self.gate),
            Some(EncounterDamageRule::Threshold { reached: true, .. })
        )
    }

    pub fn open(&self, runtime: &mut ChannelRuntimeV1, reduction: u8) -> Result<(), CarrierError> {
        self.owner.current(runtime)?;
        runtime.assert_actor_spell_unreserved(self.gate)?;
        runtime.set_encounter_damage_rule(
            self.terminal,
            EncounterDamageRule::Reduction { percent: reduction },
        )?;
        if runtime.contains_live_creature(self.gate) {
            runtime.remove_encounter_actor(self.gate)?;
        }
        Ok(())
    }

    pub fn victors<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&'a [(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.owner.victors(runtime)
    }

    pub fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        for actor in self
            .owner
            .actors
            .iter()
            .flatten()
            .copied()
            .chain([self.gate])
        {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }
}
